//! What stays of a game that ends because of a fault. Its console closes with it, and if the
//! thread that draws panics, Bevy ends the game without a word.

use std::backtrace::Backtrace;
use std::panic::{AssertUnwindSafe, catch_unwind, set_hook, take_hook};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use bevy::app::AppExit;

/// The first panic. Others follow from it.
static FAULT: OnceLock<String> = OnceLock::new();

/// Where the last fault is written: beside the settings of the user.
pub fn report_file() -> PathBuf {
    crate::settings::user_dir().join("asciicker_crash.txt")
}

/// Runs a game in a window. Returns what to tell the user if it ended because of a fault, which
/// is then in `file` as well.
pub fn run(
    file: PathBuf,
    game: impl FnOnce() -> Result<AppExit, String>,
) -> Result<AppExit, String> {
    let print = take_hook();
    let written = file.clone();
    set_hook(Box::new(move |panic| {
        print(panic);
        let fault = panic.to_string();
        if FAULT.set(fault.clone()).is_ok()
            && let Err(error) = write(&written, &fault)
        {
            eprintln!("{}: {error}", written.display());
        }
    }));
    let exit = catch_unwind(AssertUnwindSafe(game));
    match (exit, FAULT.get()) {
        (Ok(Ok(AppExit::Error(_))) | Err(_), Some(fault)) => Err(format!(
            "ended because of a fault: {fault}\nMore is in {}",
            file.display()
        )),
        (Ok(result), _) => result,
        (Err(_), None) => Err("ended because of an unknown fault".into()),
    }
}

fn write(file: &Path, fault: &str) -> std::io::Result<()> {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let report = format!(
        "asciicker {} ({}), {} seconds after 1970\n{fault}\n\n{}\n",
        env!("CARGO_PKG_VERSION"),
        env!("ASCIICKER_GIT_HASH"),
        time.unwrap_or_default().as_secs(),
        Backtrace::force_capture()
    );
    std::fs::write(file, report)
}

/// Shows why a program that was started from the desktop ended.
#[cfg(windows)]
pub fn show(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows_sys::w;

    let text: Vec<u16> = error.encode_utf16().chain([0]).collect();
    // SAFETY: both texts end with zero and live until the function returns.
    unsafe { MessageBoxW(0, text.as_ptr(), w!("Asciicker"), MB_OK | MB_ICONERROR) };
}

#[cfg(not(windows))]
pub fn show(_: &str) {}
