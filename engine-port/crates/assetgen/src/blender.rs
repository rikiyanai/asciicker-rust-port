//! Renders a Blender scene from several angles: with the add-on of a running Blender that shows
//! the scene, otherwise with an installed Blender.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::background::by_alpha;
use crate::picture::Picture;
use crate::{Error, Result, at, fail};

/// Width and height of a frame in cells of [`Scene::resolution`] pixels. The camera of the
/// render script shows a figure of two metres in it.
const CELLS: usize = 8;

const PORT: u16 = 9876;
const REPLY_LIMIT: Duration = Duration::from_secs(30);

const RENDER_SPRITE: &str = include_str!("../blender/render_sprite.py");
const RENDER_UNIFIED: &str = include_str!("../blender/render_unified.py");
const FRAMING: &str = include_str!("../blender/framing.py");
const RENDER_PAYLOAD: &str = include_str!("../blender/render_payload.py");

#[derive(Debug, Clone)]
pub struct Scene {
    /// The .blend file.
    pub file: PathBuf,
    /// Name of the object to look at.
    pub object: String,
    /// Pixels per cell.
    pub resolution: usize,
    /// One for each animation, or none: then the frames follow from the start of the scene.
    pub ranges: Vec<Range>,
    /// Shows the whole object, wherever it stands. Otherwise the view is that of the C++ version
    /// and may cut it off.
    pub fit: bool,
}

/// The keyframes of one animation; its frames are spread evenly over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub count: usize,
}

impl Scene {
    /// Width and height of a rendered frame in pixels.
    pub fn frame_size(&self) -> usize {
        CELLS * self.resolution
    }
}

/// The sheet of all frames, one row per angle, on a magenta background.
pub fn render(
    scene: &Scene,
    name: &str,
    angles: usize,
    frames: usize,
    staging: &Path,
    out: &mut dyn Write,
) -> Result<Picture> {
    let port = std::env::var("BLENDER_MCP_PORT").ok();
    let port = port.and_then(|port| port.parse().ok()).unwrap_or(PORT);
    let request = Request {
        scene,
        name,
        angles,
        frames,
    };
    request.file()?;
    let sheet = match request.ask_add_on((Ipv4Addr::LOCALHOST, port).into(), staging) {
        Ok(sheet) => sheet,
        Err(error) => {
            writeln!(out, "   Blender add-on: {error}")?;
            writeln!(out, "   Starting an installed Blender...")?;
            request.run_blender(&find_blender()?)?
        }
    };
    let is_empty = |alpha: &Vec<u8>| alpha.iter().all(|&alpha| alpha == 0);
    let cut = request.frames_with_ink_at_the_edge(&sheet);
    if sheet.alpha.as_ref().is_some_and(is_empty) {
        writeln!(
            out,
            "   All frames are empty: the option --fit finds an object that stands elsewhere"
        )?;
    } else if cut > 0 {
        let hint = if scene.fit {
            "something besides the object is in the view"
        } else {
            "the object may be cut off, the option --fit shows all of it"
        };
        let all = angles * frames;
        writeln!(
            out,
            "   {cut} of {all} frames are drawn up to their edge: {hint}"
        )?;
    }
    Ok(by_alpha(sheet))
}

struct Request<'a> {
    scene: &'a Scene,
    name: &'a str,
    angles: usize,
    frames: usize,
}

impl Request<'_> {
    /// The absolute path of the scene, after a look at the file.
    fn file(&self) -> Result<PathBuf> {
        let path = asciicker_viewer::resolve(&self.scene.file);
        if !path.is_file() {
            fail!("Blend file not found: {}", path.display());
        }
        if path
            .extension()
            .is_none_or(|extension| extension != "blend")
        {
            fail!("File is not a .blend file: {}", path.display());
        }
        Ok(path)
    }

    /// Fails unless the picture holds every frame.
    fn checked(&self, sheet: Picture) -> Result<Picture> {
        let size = self.scene.frame_size();
        let expected = (self.frames * size, self.angles * size);
        if (sheet.width, sheet.height) != expected {
            fail!(
                "Blender rendered {}x{} px instead of {}x{}",
                sheet.width,
                sheet.height,
                expected.0,
                expected.1
            );
        }
        Ok(sheet)
    }

    fn frames_with_ink_at_the_edge(&self, sheet: &Picture) -> usize {
        let Some(alpha) = &sheet.alpha else { return 0 };
        let size = self.scene.frame_size();
        let is_cut = |angle: usize, frame: usize| {
            let ink = |x, y| alpha[(angle * size + y) * sheet.width + frame * size + x] > 0;
            let last = size - 1;
            (0..size).any(|i| ink(i, 0) || ink(i, last) || ink(0, i) || ink(last, i))
        };
        let frames = (0..self.angles).flat_map(|angle| (0..self.frames).map(move |i| (angle, i)));
        frames
            .filter(|&(angle, frame)| is_cut(angle, frame))
            .count()
    }

    /// Lets the running Blender render, if it has the scene open.
    fn ask_add_on(&self, address: SocketAddr, staging: &Path) -> Result<Picture> {
        let file = self.file()?;
        let open = execute(address, "import bpy\nprint(bpy.data.filepath)")?;
        if asciicker_viewer::resolve(Path::new(open.trim())) != file {
            fail!("the running Blender shows another scene: '{}'", open.trim());
        }
        // The command of the add-on knows neither keyframe ranges nor this view.
        if self.scene.ranges.is_empty() && !self.scene.fit {
            let size = self.scene.frame_size();
            let request = json!({
                "asset_name": self.name,
                "resolution": [size, size],
                "frames": self.frames,
                "object_name": self.scene.object,
                "animation_name": "idle",
                "background_color": "#FF00FF",
                "transparent_bg": true,
                "convert_to_magenta": true,
                "output_dir": std::path::absolute(staging.join("renders"))?,
                "return_bytes": false,
                "angles": self.angles,
                "order": "angle-major",
                "seed": 0,
            });
            let reply = send(
                address,
                &json!({ "type": "render_asset", "params": request }),
            )?;
            if reply["status"] != "error" {
                return self.checked(rendered(&reply["result"])?);
            }
            let message = reply["message"].as_str().unwrap_or_default();
            if !message.contains("Unknown command type") {
                fail!("Render failed: {message}");
            }
        }
        let printed = execute(address, &self.payload())?;
        let line = printed
            .lines()
            .rev()
            .find(|line| line.trim_start().starts_with('{'));
        let result: Option<Value> = line.and_then(|line| serde_json::from_str(line).ok());
        match result.as_ref().and_then(|result| result["image"].as_str()) {
            Some(image) => self.checked(decode(image)?),
            None => fail!("No image returned from render"),
        }
    }

    /// The keyframes to render for each angle.
    fn keyframes(&self) -> Vec<usize> {
        if self.scene.ranges.is_empty() {
            return (1..=self.frames).collect();
        }
        let spread = |range: &Range| {
            let (start, length, last) = (range.start, range.end - range.start, range.count - 1);
            (0..range.count).map(move |i| start + i * length / last.max(1))
        };
        self.scene.ranges.iter().flat_map(spread).collect()
    }

    /// The program for a Blender whose add-on only knows `execute_code`.
    fn payload(&self) -> String {
        let parameters = json!({
            "object": self.scene.object,
            "angles": self.angles,
            "keyframes": self.keyframes(),
            "size": self.scene.frame_size(),
            "fit": self.scene.fit,
        });
        // A JSON text is also a Python text.
        let text = Value::from(parameters.to_string());
        format!("import json\nPARAMETERS = json.loads({text})\n{FRAMING}\n{RENDER_PAYLOAD}")
    }

    fn run_blender(&self, blender: &Path) -> Result<Picture> {
        let file = self.file()?;
        let folder = tempfile::tempdir()?;
        let scripts = folder.path().join("scripts");
        let frames = folder.path().join("frames");
        std::fs::create_dir(&scripts)?;
        std::fs::create_dir(&frames)?;
        std::fs::write(scripts.join("render_sprite.py"), RENDER_SPRITE)?;
        std::fs::write(scripts.join("render_unified.py"), RENDER_UNIFIED)?;
        std::fs::write(scripts.join("framing.py"), FRAMING)?;

        let command = || {
            let mut command = Command::new(blender);
            command.args(["-b", "--factory-startup"]).arg(&file);
            command
        };
        let log = folder.path().join("blender.log");
        let probe = "import bpy, json; \
                     print('OBJECTS:' + json.dumps([o.name for o in bpy.data.objects]))";
        let printed = run(command().args(["--python-expr", probe]), &log, 60)?;
        let objects: Vec<String> = (printed.lines())
            .find_map(|line| serde_json::from_str(line.strip_prefix("OBJECTS:")?).ok())
            .unwrap_or_default();
        if !objects.contains(&self.scene.object) {
            fail!(
                "Object '{}' not found in {}. Available: {objects:?}",
                self.scene.object,
                file.display()
            );
        }

        let mut render = command();
        render
            .arg("-P")
            .arg(scripts.join("render_sprite.py"))
            .arg("--");
        render.arg("--output").arg(&frames);
        render.args(["--object", &self.scene.object]);
        let numbers = [
            ("--resolution", self.scene.resolution),
            ("--grid-w", CELLS),
            ("--grid-h", CELLS),
            ("--angles", self.angles),
            ("--frames", self.frames),
        ];
        for (option, number) in numbers {
            render.args([option, &number.to_string()]);
        }
        if self.scene.fit {
            render.arg("--fit");
        }
        if !self.scene.ranges.is_empty() {
            let ranges = (self.scene.ranges.iter()).map(|range| {
                let Range {
                    name,
                    start,
                    end,
                    count,
                } = range;
                json!({ "start": start, "end": end, "count": count, "name": name })
            });
            let ranges = Value::from_iter(ranges).to_string();
            render.args(["--keyframe-ranges", &ranges]);
        }
        let limit = 60 * self.angles * (self.scene.resolution / 24).max(1);
        run(&mut render, &log, limit.max(300) as u64)?;
        self.stitch(&frames)
    }

    fn stitch(&self, folder: &Path) -> Result<Picture> {
        let size = self.scene.frame_size();
        let (width, height) = (self.frames * size, self.angles * size);
        let mut sheet = Picture::new(width, height, [0; 3]);
        sheet.alpha = Some(vec![0; width * height]);
        for angle in 0..self.angles {
            for frame in 0..self.frames {
                let name = format!("angle_{angle}_frame_{frame:04}.png");
                let picture = Picture::open(&folder.join(name))?;
                sheet.paste(&picture, frame * size, angle * size);
            }
        }
        Ok(sheet)
    }
}

/// The picture that the add-on names or sends.
fn rendered(result: &Value) -> Result<Picture> {
    if result["success"] == false {
        fail!(
            "Render failed: {}",
            result["error"].as_str().unwrap_or("Unknown error")
        );
    }
    let path = Path::new(result["filepath"].as_str().unwrap_or_default());
    match result["base64_data"].as_str() {
        Some(data) if !path.is_file() => decode(data),
        _ => Picture::open(path),
    }
}

fn decode(data: &str) -> Result<Picture> {
    let bytes = (BASE64_STANDARD.decode(data))
        .map_err(|error| Error(format!("the picture of Blender is damaged: {error}")))?;
    Picture::decode(&bytes)
}

/// Runs Python code in Blender and gives what it printed.
fn execute(address: SocketAddr, code: &str) -> Result<String> {
    let request = json!({ "type": "execute_code", "params": { "code": code } });
    let reply = send(address, &request)?;
    if reply["status"] == "error" {
        fail!(
            "Execution error: {}",
            reply["message"].as_str().unwrap_or_default()
        );
    }
    Ok(reply["result"]["result"]
        .as_str()
        .unwrap_or_default()
        .into())
}

/// Sends one command and waits for the answer.
fn send(address: SocketAddr, command: &Value) -> Result<Value> {
    let lost = |error: std::io::Error| Error(format!("no answer from {address}: {error}"));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .map_err(|_| Error(format!("no running Blender with the add-on at {address}")))?;
    stream.set_read_timeout(Some(REPLY_LIMIT)).map_err(lost)?;
    stream
        .write_all(command.to_string().as_bytes())
        .map_err(lost)?;
    let mut reply = Vec::new();
    let mut part = [0; 64 * 1024];
    loop {
        let length = stream.read(&mut part).map_err(lost)?;
        if length == 0 {
            return Err(lost(ErrorKind::UnexpectedEof.into()));
        }
        reply.extend_from_slice(&part[..length]);
        // The answer has no length and no end mark; some add-ons put HTTP headers before it.
        let body = if reply.starts_with(b"{") {
            &reply[..]
        } else {
            let headers = reply.windows(4).position(|end| end == b"\r\n\r\n");
            headers.map_or(&[][..], |end| &reply[end + 4..])
        };
        if body.trim_ascii_end().ends_with(b"}")
            && let Ok(value) = serde_json::from_slice(body)
        {
            return Ok(value);
        }
    }
}

/// Runs a program for at most `limit` seconds and gives what it printed.
fn run(command: &mut Command, log: &Path, limit: u64) -> Result<String> {
    let file = File::create(log)?;
    let program = Path::new(command.get_program()).to_path_buf();
    let mut child = (command.stdin(Stdio::null()))
        .stdout(file.try_clone()?)
        .stderr(file)
        .spawn()
        .map_err(at(&program))?;
    let end = Instant::now() + Duration::from_secs(limit);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > end {
            child.kill()?;
            child.wait()?;
            fail!("Blender did not finish in {limit} seconds");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let printed = String::from_utf8_lossy(&std::fs::read(log)?).into_owned();
    if !status.success() {
        fail!("Blender failed ({status}):\n{}", printed.trim_end());
    }
    Ok(printed)
}

/// The installed Blender: `BLENDER_BIN`, the usual places, the search path.
fn find_blender() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("BLENDER_BIN").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
        fail!("BLENDER_BIN names no file: {}", path.display());
    }
    let known = [
        "/Applications/Blender.app/Contents/MacOS/Blender",
        "/usr/bin/blender",
        "/usr/local/bin/blender",
    ];
    let on_path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&on_path).map(|folder| {
        folder
            .join("blender")
            .with_extension(std::env::consts::EXE_EXTENSION)
    });
    let mut candidates = known.map(PathBuf::from).into_iter().chain(on_path);
    candidates
        .find(|path| path.is_file())
        .or_else(newest_for_windows)
        .ok_or_else(|| {
            Error(
                "Blender not found. Install Blender (https://www.blender.org), or set the \
             environment variable BLENDER_BIN to its program file."
                    .into(),
            )
        })
}

/// `Program Files\Blender Foundation\Blender 4.5\blender.exe`, the highest version.
fn newest_for_windows() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Blender Foundation");
    let version = |path: &PathBuf| -> Vec<u32> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let numbers = name.split(|c: char| !c.is_ascii_digit());
        numbers.filter_map(|number| number.parse().ok()).collect()
    };
    (std::fs::read_dir(folder).ok()?.flatten())
        .map(|entry| entry.path())
        .filter(|path| path.join("blender.exe").is_file())
        .max_by_key(version)
        .map(|path| path.join("blender.exe"))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    use super::*;

    fn scene(file: &Path) -> Scene {
        Scene {
            file: file.into(),
            object: "Cube \"1\"".into(),
            resolution: 12,
            ranges: Vec::new(),
            fit: false,
        }
    }

    fn png(width: usize, height: usize) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.png");
        Picture::new(width, height, [1, 2, 3]).save(&path).unwrap();
        std::fs::read(path).unwrap()
    }

    /// Plays the add-on: one answer per connection. Gives the commands it got.
    fn stub(answers: Vec<String>) -> (SocketAddr, JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let answer = move |answer: String| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = Vec::new();
            let command = loop {
                let mut part = [0; 1000];
                let length = stream.read(&mut part).unwrap();
                assert_ne!(length, 0, "the client left");
                command.extend_from_slice(&part[..length]);
                if let Ok(command) = serde_json::from_slice(&command) {
                    break command;
                }
            };
            for part in answer.as_bytes().chunks(700) {
                stream.write_all(part).unwrap();
            }
            command
        };
        let thread = std::thread::spawn(move || answers.into_iter().map(answer).collect());
        (address, thread)
    }

    fn printed(text: &str) -> String {
        json!({ "status": "success", "result": { "result": text } }).to_string()
    }

    fn ask(scene: &Scene, frames: usize, answers: Vec<String>) -> (Result<Picture>, Vec<Value>) {
        let (address, add_on) = stub(answers);
        let request = Request {
            scene,
            name: "cube",
            angles: 2,
            frames,
        };
        let sheet = request.ask_add_on(address, Path::new("staging"));
        (sheet, add_on.join().unwrap())
    }

    #[test]
    fn the_add_on_renders_its_open_scene() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.blend");
        std::fs::write(&file, "").unwrap();
        let scene = scene(&file);
        let open = printed(&format!("{}\n", file.display()));
        let data = BASE64_STANDARD.encode(png(96, 192));

        let picture =
            json!({ "status": "success", "result": { "success": true, "base64_data": data } });
        let (sheet, commands) = ask(&scene, 1, vec![open.clone(), picture.to_string()]);
        let sheet = sheet.unwrap();
        assert_eq!(
            (sheet.width, sheet.height, sheet.at(5, 5)),
            (96, 192, [1, 2, 3])
        );
        assert_eq!(commands[1]["type"], "render_asset");
        assert_eq!(commands[1]["params"]["resolution"], json!([96, 96]));
        assert_eq!(commands[1]["params"]["object_name"], "Cube \"1\"");

        // An add-on without the command gets the program; here behind HTTP headers.
        let unknown = json!({ "status": "error", "message": "Unknown command type: render_asset" });
        let result = printed(&format!("noise\n{}\n", json!({ "image": data })));
        let result = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{result}",
            result.len()
        );
        let answers = vec![open.clone(), unknown.to_string(), result];
        let (sheet, commands) = ask(&scene, 1, answers);
        assert_eq!(sheet.unwrap().height, 192);
        let code = commands[2]["params"]["code"].as_str().unwrap();
        assert!(
            code.contains(r#"json.loads("{\"object\":\"Cube \\\"1\\\"\"#),
            "{code}"
        );

        let failed = json!({ "status": "error", "message": "no camera" }).to_string();
        let (sheet, _) = ask(&scene, 1, vec![open.clone(), failed]);
        assert_eq!(sheet.unwrap_err().0, "Render failed: no camera");

        // A sheet of the wrong size is not cut into wrong frames.
        let (sheet, _) = ask(&scene, 2, vec![open.clone(), picture.to_string()]);
        assert_eq!(
            sheet.unwrap_err().0,
            "Blender rendered 96x192 px instead of 192x192"
        );

        // The command of the add-on cannot fit its view, so the program goes at once.
        let result = printed(&json!({ "image": data }).to_string());
        let fitted = Scene {
            fit: true,
            ..scene.clone()
        };
        let (sheet, commands) = ask(&fitted, 1, vec![open, result]);
        assert_eq!(sheet.unwrap().height, 192);
        let code = commands[1]["params"]["code"].as_str().unwrap();
        assert!(code.contains(r#"\"fit\":true"#), "{code}");

        let (sheet, _) = ask(&scene, 1, vec![printed("/other.blend\n")]);
        let error = sheet.unwrap_err().0;
        assert_eq!(
            error,
            "the running Blender shows another scene: '/other.blend'"
        );
    }

    #[test]
    fn a_frame_drawn_up_to_its_edge_is_noticed() {
        let scene = scene(Path::new("a.blend"));
        let request = Request {
            scene: &scene,
            name: "cube",
            angles: 2,
            frames: 3,
        };
        let mut sheet = Picture::new(288, 192, [0; 3]);
        assert_eq!(request.frames_with_ink_at_the_edge(&sheet), 0);
        let mut alpha = vec![0; 288 * 192];
        // Beside the edge of the first frame, at the left and the bottom of the second, and at
        // the bottom of the last.
        for (x, y) in [(1, 1), (96, 50), (97, 95), (200, 191)] {
            alpha[y * 288 + x] = 1;
        }
        sheet.alpha = Some(alpha);
        assert_eq!(request.frames_with_ink_at_the_edge(&sheet), 2);
    }

    #[test]
    fn keyframes_spread_over_their_range() {
        let range = |start, end, count| Range {
            name: String::new(),
            start,
            end,
            count,
        };
        let scene = Scene {
            ranges: vec![
                range(0, 0, 1),
                range(10, 30, 3),
                range(5, 7, 1),
                range(0, 1, 3),
            ],
            ..scene(Path::new("a.blend"))
        };
        let request = Request {
            scene: &scene,
            name: "cube",
            angles: 1,
            frames: 8,
        };
        assert_eq!(request.keyframes(), [0, 10, 20, 30, 5, 0, 0, 1]);
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let mut command = if cfg!(windows) {
            let mut ping = Command::new("ping");
            ping.args(["-n", "30", "127.0.0.1"]);
            ping
        } else {
            let mut sleep = Command::new("sleep");
            sleep.arg("30");
            sleep
        };
        let error = run(&mut command, log.path(), 0).unwrap_err();
        assert_eq!(error.0, "Blender did not finish in 0 seconds");
    }
}
