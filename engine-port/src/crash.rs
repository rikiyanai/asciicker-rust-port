//! What stays of a game that ends because of a fault. Its console closes with it, and if the
//! thread that draws panics, Bevy ends the game without a word.

use std::backtrace::Backtrace;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind, set_hook, take_hook};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use bevy::app::AppExit;

type Hook = dyn Fn(&PanicHookInfo) + Send + Sync;

/// Where the last fault is written: beside the settings of the user.
pub fn report_file() -> PathBuf {
    crate::settings::user_dir().join("asciicker_crash.txt")
}

/// Runs a game in a window. Returns what to tell the user if it ended because of a fault. All
/// faults are then in `file`, also those that the game has survived, such as in a map.
pub fn run(
    file: PathBuf,
    game: impl FnOnce() -> Result<AppExit, String>,
) -> Result<AppExit, String> {
    let faults = Arc::new(Mutex::new(Faults::default()));
    let print: Arc<Hook> = take_hook().into();
    set_hook(Box::new({
        let (faults, file, print) = (faults.clone(), file.clone(), print.clone());
        move |panic| {
            print(panic);
            lock(&faults).add(&file, panic.to_string());
        }
    }));
    let exit = catch_unwind(AssertUnwindSafe(game));
    set_hook(Box::new(move |panic| print(panic)));
    let faults = lock(&faults);
    match exit {
        Ok(Ok(AppExit::Error(_))) if !faults.texts.is_empty() => Err(faults.reason(&file)),
        Ok(result) => result,
        Err(_) => Err(faults.reason(&file)),
    }
}

fn lock(faults: &Mutex<Faults>) -> MutexGuard<'_, Faults> {
    faults.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Faults {
    texts: Vec<String>,
    /// Why the file is not complete.
    unwritten: Option<io::Error>,
}

impl Faults {
    /// More are of no use to anybody.
    const MOST: usize = 20;
    /// A fault often leads to others, and the message has to fit on the screen.
    const SHOWN: usize = 3;

    fn add(&mut self, file: &Path, text: String) {
        if self.texts.len() == Self::MOST {
            return;
        }
        if let Err(error) = write(file, self.texts.is_empty(), &text) {
            self.unwritten = Some(error);
        }
        self.texts.push(text);
    }

    fn reason(&self, file: &Path) -> String {
        let shown = &self.texts[self.texts.len().saturating_sub(Self::SHOWN)..];
        let (texts, file) = (shown.join("\n"), file.display());
        match &self.unwritten {
            None => format!("ended because of a fault: {texts}\nMore is in {file}"),
            Some(error) => format!("ended because of a fault: {texts}\n{file}: {error}"),
        }
    }
}

fn write(file: &Path, is_first: bool, fault: &str) -> io::Result<()> {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let program = std::env::current_exe().unwrap_or_default();
    let report = format!(
        "{} {} ({}), {} seconds after 1970\n{fault}\n\n{}\n\n",
        program.file_stem().unwrap_or_default().display(),
        env!("CARGO_PKG_VERSION"),
        env!("ASCIICKER_GIT_HASH"),
        time.unwrap_or_default().as_secs(),
        Backtrace::force_capture()
    );
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    match is_first {
        true => options.truncate(true),
        false => options.append(true),
    };
    options.open(file)?.write_all(report.as_bytes())
}

/// Shows why a program that was started from the desktop ended.
#[cfg(windows)]
pub fn show(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
    };
    use windows_sys::w;

    let text: Vec<u16> = error.encode_utf16().chain([0]).collect();
    let style = MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST;
    // The window of the game may still be there. Windows does not show a message in its thread as
    // long as it wants to be painted, and it could cover the message.
    let shown = std::thread::spawn(move || {
        // SAFETY: both texts end with zero and live until the function returns.
        unsafe { MessageBoxW(0, text.as_ptr(), w!("Asciicker"), style) }
    });
    let _ = shown.join();
}

#[cfg(not(windows))]
pub fn show(_: &str) {}
