//! The questions in the console, and what follows from the answers.

use std::io::{BufRead, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

use crate::background::Background;
use crate::blender::{Range, Scene};
use crate::pipeline::{self, Job, Source};
use crate::template::{self, Template};
use crate::{Error, glyphs};

/// The program that opens a finished sheet; it lies beside this one.
const EDITOR: &str = "xp_sprite_editor";

/// The layout of a sheet names a number by one digit up to Z.
const MAX_ANGLES: usize = 35;

/// Why the wizard ends before its last question.
#[derive(Debug, thiserror::Error)]
pub enum Stop {
    #[error("Input closed.")]
    Closed,
    #[error(transparent)]
    Console(#[from] std::io::Error),
}

type Answer<T> = std::result::Result<T, Stop>;

/// The outside world of the wizard.
pub struct Wizard<'a> {
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    /// Whether the console shows colours.
    pub color: bool,
    /// Folder for everything that is written.
    pub staging: PathBuf,
    /// Whether a rendered scene shows the whole object ([`Scene::fit`]).
    pub fit: bool,
    /// Lets the user pick a file, if there is a dialog for that; `None` means none was picked.
    pub browse: Option<fn(&Files) -> Option<PathBuf>>,
    /// Opens a file in a program that lies beside this one.
    pub open: fn(&str, &Path) -> std::io::Result<()>,
}

/// What a file dialog offers.
#[derive(Debug)]
pub struct Files {
    pub name: &'static str,
    pub patterns: &'static [&'static str],
}

const PICTURES: Files = Files {
    name: "Images",
    patterns: &["*.png", "*.jpg", "*.bmp"],
};
const SCENES: Files = Files {
    name: "Blender",
    patterns: &["*.blend"],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Intent {
    Convert,
    Render,
    Template,
    Custom,
}

impl Intent {
    fn name(self) -> &'static str {
        match self {
            Self::Convert => "convert_sheet",
            Self::Render => "render_3d",
            Self::Template => "from_template",
            Self::Custom => "custom",
        }
    }
}

/// The answers so far. They stay when the user goes back, and are the next defaults.
struct Answers {
    intent: Intent,
    template: Option<Template>,
    name: String,
    picture: String,
    scene: String,
    object: String,
    resolution: usize,
    ranges: Vec<Range>,
    angles: usize,
    frames: String,
    cell: usize,
    transparency: bool,
    background: Background,
}

impl Answers {
    /// Frames of each animation; one frame if the text is no list of numbers.
    fn frames(&self) -> Vec<usize> {
        let parts = self
            .frames
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let frames = parts.map(usize::from_str).collect::<Result<Vec<_>, _>>();
        (frames.ok().filter(|frames| !frames.is_empty())).unwrap_or_else(|| vec![1])
    }

    fn job(&self, fit: bool) -> Job {
        let source = match self.intent {
            Intent::Render => Source::Blender(Scene {
                file: PathBuf::from(&self.scene),
                object: self.object.clone(),
                resolution: self.resolution,
                ranges: self.ranges.clone(),
                fit,
            }),
            _ => Source::Picture(PathBuf::from(&self.picture)),
        };
        Job {
            name: self.name.clone(),
            source,
            angles: self.angles,
            frames: self.frames(),
            cell: self.cell,
            transparency: self.transparency,
            background: self.background,
            template: self.template.clone(),
        }
    }
}

/// Where the user goes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Back,
}

impl Wizard<'_> {
    /// Asks, runs the job and shows the result.
    pub fn run(&mut self) -> Answer<()> {
        let mut answers = Answers {
            intent: Intent::Convert,
            template: None,
            name: "unnamed".into(),
            picture: String::new(),
            scene: String::new(),
            object: "Cube".into(),
            resolution: 24,
            ranges: Vec::new(),
            angles: 1,
            frames: "1".into(),
            cell: 24,
            transparency: false,
            background: Background::KeyColor,
        };
        let steps = [Self::ask_intent, Self::ask_details, Self::ask_confirmation];
        let mut step = 0;
        while step < steps.len() {
            match steps[step](self, &mut answers)? {
                Step::Next => step += 1,
                Step::Back => step -= 1,
            }
        }

        self.title("RUNNING PIPELINE...")?;
        match pipeline::run(&answers.job(self.fit), &self.staging, self.out) {
            Ok(path) => self.show_result(&path),
            Err(Error(text)) => {
                let text = self.red(&format!("Pipeline error: {text}"));
                self.line(&format!("  {text}"))
            }
        }
    }

    fn ask_intent(&mut self, answers: &mut Answers) -> Answer<Step> {
        let rule = "=".repeat(50);
        let title = self.bold("  ASCIICKER ASSET GENERATOR");
        self.line(&format!("\n{rule}\n{title}\n{rule}"))?;
        let hint = self.dim("  Plain console wizard\n");
        self.line(&hint)?;
        let options = [
            ("Convert a PNG/image to XP sprite", Intent::Convert),
            ("Render a 3D model (Blender)", Intent::Render),
            ("Create from template", Intent::Template),
            ("Custom pipeline run", Intent::Custom),
        ];
        answers.intent = self.ask_choice("What would you like to do?", &options, 1)?;
        answers.template = None;
        if answers.intent == Intent::Template {
            let template = match template::load(&template::folder()) {
                Ok(templates) => self.ask_template(templates)?,
                Err(Error(text)) => {
                    self.complain(&text)?;
                    return self.ask_intent(answers);
                }
            };
            // The layout of the template is what the picture must have.
            answers.angles = template.angles;
            let frames: Vec<String> = template.frames.iter().map(usize::to_string).collect();
            answers.frames = frames.join(",");
            answers.template = Some(template);
        }
        Ok(Step::Next)
    }

    fn ask_template(&mut self, mut templates: Vec<Template>) -> Answer<Template> {
        loop {
            let name = self.ask("Template name", "player_idle_walk")?;
            if let Some(i) = templates.iter().position(|template| template.name == name) {
                return Ok(templates.swap_remove(i));
            }
            let names: Vec<&str> = templates.iter().map(|known| known.name.as_str()).collect();
            let text = format!("No template '{name}'. There are: {}.", names.join(", "));
            self.complain(&text)?;
        }
    }

    fn ask_details(&mut self, answers: &mut Answers) -> Answer<Step> {
        self.title("CONFIGURATION")?;
        answers.name = self.ask("Asset name", &answers.name)?;
        let rendered = answers.intent == Intent::Render;
        if rendered {
            answers.scene = self.ask_path("Blender .blend file", &answers.scene, &SCENES)?;
            if answers.scene.is_empty() {
                self.complain("A .blend file is required.")?;
                return Ok(Step::Back);
            }
            answers.object = self.ask("Object name in scene", &answers.object)?;
            let options = [
                ("12px/cell (1x) — fast, low detail", 12),
                ("24px/cell (2x) — recommended", 24),
                ("48px/cell (4x) — high detail", 48),
                ("96px/cell (8x) — very high detail, slow", 96),
            ];
            answers.resolution =
                self.ask_choice("Render resolution (pixels per cell)", &options, 2)?;
        } else {
            answers.picture = self.ask_picture(&answers.picture)?;
        }

        answers.angles = self.ask_number("Number of angles", answers.angles, 1, MAX_ANGLES)?;
        answers.frames = self.ask("Animation frames (comma-separated)", &answers.frames)?;
        answers.ranges.clear();
        if rendered {
            answers.ranges = self.ask_ranges(&answers.frames())?;
        } else {
            let options = [
                ("1x (12px cells)", 1),
                ("2x (24px cells) — recommended", 2),
                ("3x (36px cells)", 3),
                ("4x (48px cells)", 4),
                ("6x (72px cells)", 6),
                ("8x (96px cells)", 8),
            ];
            // Templates are drawn with one cell per frame.
            let default = if answers.template.is_some() { 1 } else { 2 };
            answers.cell = glyphs::SIZE * self.ask_choice("Cell resolution", &options, default)?;
        }
        answers.transparency = self.ask_yes("Enable transparency?", false)?;
        let options = [
            ("Key color (magenta)", Background::KeyColor),
            ("Auto-detect", Background::Auto),
            ("None (keep as-is)", Background::None),
        ];
        answers.background = self.ask_choice("Background mode", &options, 1)?;
        Ok(Step::Next)
    }

    fn ask_picture(&mut self, default: &str) -> Answer<String> {
        let mut default = default.to_owned();
        loop {
            let path = self.ask_path("Input file path", &default, &PICTURES)?;
            default.clear();
            if path.is_empty() {
                self.complain("Error: Source file path is required.")?;
            } else if Path::new(&path).exists() {
                return Ok(path);
            } else {
                let warning = self.yellow(&format!("Warning: '{path}' not found."));
                self.line(&format!("    {warning}"))?;
                if self
                    .ask("Continue anyway? (y/n)", "n")?
                    .eq_ignore_ascii_case("y")
                {
                    return Ok(path);
                }
            }
        }
    }

    fn ask_ranges(&mut self, frames: &[usize]) -> Answer<Vec<Range>> {
        const LAST: usize = 99_999;
        let mut ranges = Vec::new();
        if frames.len() < 2
            || !self.ask_yes("Define Blender keyframe ranges per animation?", false)?
        {
            return Ok(ranges);
        }
        for (i, &count) in frames.iter().enumerate() {
            let label = format!("  Animation {} ({count} frames)", i + 1);
            let name = self.ask(&format!("{label} — name (optional)"), "")?;
            let start = self.ask_number(&format!("{label} — start keyframe"), 0, 0, LAST)?;
            let end = self.ask_number(&format!("{label} — end keyframe"), start, start, LAST)?;
            ranges.push(Range {
                name,
                start,
                end,
                count,
            });
        }
        let text = self.dim(&format!("    {} keyframe ranges configured", ranges.len()));
        self.line(&text)?;
        Ok(ranges)
    }

    fn ask_confirmation(&mut self, answers: &mut Answers) -> Answer<Step> {
        self.title("ANALYSIS SUMMARY")?;
        let job = answers.job(self.fit);
        let frames: Vec<String> = job.frames.iter().map(usize::to_string).collect();
        let mut rows = vec![("Intent", answers.intent.name().to_owned())];
        if let Some(template) = &job.template {
            rows.push(("Template", template.name.clone()));
        }
        rows.push(("Name", job.name.clone()));
        rows.push(("Source", job.source.path().display().to_string()));
        let mut cell = job.cell;
        if let Source::Blender(scene) = &job.source {
            rows.push(("Blender object", scene.object.clone()));
            rows.push(("Render resolution", format!("{}px", scene.resolution)));
            if scene.fit {
                rows.push(("View", "whole object".into()));
            }
            cell = scene.frame_size();
        }
        rows.extend([
            ("Angles", job.angles.to_string()),
            ("Frames", frames.join(" + ")),
            ("Cell size", format!("{cell}x{cell} px")),
            (
                "Transparency",
                if job.transparency { "Yes" } else { "No" }.into(),
            ),
            ("BG mode", job.background.name().into()),
        ]);
        let width = rows.iter().map(|(label, _)| label.len()).max().unwrap_or(0) + 2;
        for (label, value) in rows {
            let value = self.green(&value);
            self.line(&format!("    {label:<width$} {value}"))?;
        }
        let options = [
            ("Proceed to run", Step::Next),
            ("Go back and edit", Step::Back),
        ];
        self.ask_choice("Continue?", &options, 1)
    }

    fn show_result(&mut self, path: &Path) -> Answer<()> {
        self.title("RESULT")?;
        let text = self.green(&format!("Output: {}", path.display()));
        self.line(&format!("  {text}"))?;
        let bytes = path.metadata()?.len();
        self.line(&format!("  Size:   {:.1} KB", bytes as f64 / 1024.0))?;
        if self.ask_yes("\n  Open in XP Tool?", true)? {
            let text = match (self.open)(EDITOR, path) {
                Ok(()) => self.green("Launched XP Tool."),
                Err(error) => self.yellow(&format!("Could not launch XP Tool: {error}")),
            };
            self.line(&format!("  {text}"))?;
        }
        let rule = "=".repeat(50);
        let done = self.bold("  Done!");
        self.line(&format!("\n{rule}\n{done}\n{rule}\n"))
    }

    fn ask(&mut self, label: &str, default: &str) -> Answer<String> {
        if default.is_empty() {
            write!(self.out, "  {label}: ")?;
        } else {
            let default = self.green(default);
            write!(self.out, "  {label} [{default}]\n  > ")?;
        }
        let answer = self.read()?;
        Ok(if answer.is_empty() {
            default.into()
        } else {
            answer
        })
    }

    fn ask_number(
        &mut self,
        label: &str,
        default: usize,
        low: usize,
        high: usize,
    ) -> Answer<usize> {
        loop {
            match self.ask(label, &default.to_string())?.parse::<i64>() {
                Ok(number) => match usize::try_from(number) {
                    Ok(number) if (low..=high).contains(&number) => return Ok(number),
                    _ => self.complain(&format!("Must be between {low} and {high}."))?,
                },
                Err(_) => self.complain("Enter a valid integer.")?,
            }
        }
    }

    /// `default` counts from 1, as the user sees it.
    fn ask_choice<T>(&mut self, label: &str, options: &[(&str, T)], default: usize) -> Answer<T>
    where
        T: Copy,
    {
        let label = self.bold(label);
        self.line(&format!("\n  {label}"))?;
        for (number, (name, _)) in (1..).zip(options) {
            let mark = if number == default {
                self.cyan("*")
            } else {
                " ".into()
            };
            self.line(&format!("    {mark} [{number}] {name}"))?;
        }
        loop {
            write!(self.out, "  Choice [{default}]: ")?;
            let answer = self.read()?;
            if answer.is_empty() {
                return Ok(options[default - 1].1);
            }
            match answer.parse::<i64>() {
                Ok(number) => {
                    let index = usize::try_from(number - 1).ok();
                    match index.and_then(|index| options.get(index)) {
                        Some((_, value)) => return Ok(*value),
                        None => self.complain(&format!("Choose 1-{}.", options.len()))?,
                    }
                }
                Err(_) => self.complain("Enter a number.")?,
            }
        }
    }

    fn ask_yes(&mut self, label: &str, default: bool) -> Answer<bool> {
        let hint = self.green(if default { "Y/n" } else { "y/N" });
        write!(self.out, "  {label} [{hint}]\n  > ")?;
        Ok(match self.read()?.to_lowercase().as_str() {
            "" => default,
            answer => matches!(answer, "y" | "yes"),
        })
    }

    fn ask_path(&mut self, label: &str, default: &str, files: &Files) -> Answer<String> {
        let Some(browse) = self.browse else {
            return self.ask(label, default);
        };
        let title = self.bold(label);
        self.line(&format!(
            "\n  {title}\n    [1] Type path manually\n    [2] Browse..."
        ))?;
        if !default.is_empty() {
            let default = self.dim(&format!("Default: {default}"));
            self.line(&format!("    {default}"))?;
        }
        loop {
            write!(self.out, "  Choice [1]: ")?;
            match self.read()?.as_str() {
                "" | "1" => return self.ask(label, default),
                "2" => {
                    self.out.flush()?;
                    if let Some(path) = browse(files) {
                        let path = path.display().to_string();
                        let shown = self.green(&path);
                        self.line(&format!("    Selected: {shown}"))?;
                        return Ok(path);
                    }
                    let text = self.yellow("No file selected.");
                    self.line(&format!("    {text}"))?;
                    return self.ask(label, default);
                }
                _ => self.complain("Choose 1 or 2.")?,
            }
        }
    }

    /// One line of the user without the space around it.
    fn read(&mut self) -> Answer<String> {
        self.out.flush()?;
        let mut line = String::new();
        match self.input.read_line(&mut line) {
            Ok(0) => Err(Stop::Closed),
            Ok(_) => Ok(line.trim().into()),
            Err(error) if error.kind() == ErrorKind::Interrupted => Err(Stop::Closed),
            Err(error) => Err(error.into()),
        }
    }

    fn line(&mut self, text: &str) -> Answer<()> {
        Ok(writeln!(self.out, "{text}")?)
    }

    fn title(&mut self, text: &str) -> Answer<()> {
        let text = self.bold(&format!("  {text}"));
        self.line(&format!("\n{text}\n  {}", "-".repeat(40)))
    }

    fn complain(&mut self, text: &str) -> Answer<()> {
        let text = self.red(text);
        self.line(&format!("    {text}"))
    }

    fn paint(&self, text: &str, code: u8) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.into()
        }
    }

    fn bold(&self, text: &str) -> String {
        self.paint(text, 1)
    }

    fn dim(&self, text: &str) -> String {
        self.paint(text, 2)
    }

    fn red(&self, text: &str) -> String {
        self.paint(text, 31)
    }

    fn green(&self, text: &str) -> String {
        self.paint(text, 32)
    }

    fn yellow(&self, text: &str) -> String {
        self.paint(text, 33)
    }

    fn cyan(&self, text: &str) -> String {
        self.paint(text, 36)
    }
}

/// The file dialog of the system, if there is one.
pub fn file_dialog() -> Option<fn(&Files) -> Option<PathBuf>> {
    let available = cfg!(any(windows, target_os = "macos"))
        || Command::new("zenity").arg("--version").output().is_ok();
    available.then_some(pick_file)
}

fn pick_file(files: &Files) -> Option<PathBuf> {
    let output = dialog(files).output().ok()?;
    let path = String::from_utf8(output.stdout).ok()?;
    let path = path.trim_end_matches(['\r', '\n']);
    (!path.is_empty()).then(|| path.into())
}

#[cfg(windows)]
fn dialog(files: &Files) -> Command {
    let patterns = files.patterns.join(";");
    let script = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Windows.Forms; \
         $dialog = New-Object System.Windows.Forms.OpenFileDialog; \
         $dialog.Filter = '{} ({patterns})|{patterns}|All files (*.*)|*.*'; \
         $owner = New-Object System.Windows.Forms.Form -Property @{{ TopMost = $true }}; \
         if ($dialog.ShowDialog($owner) -eq 'OK') {{ [Console]::Out.Write($dialog.FileName) }}",
        files.name
    );
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-STA", "-Command", &script]);
    command
}

#[cfg(target_os = "macos")]
fn dialog(files: &Files) -> Command {
    let types: Vec<String> = (files.patterns.iter())
        .map(|pattern| format!("\"{}\"", pattern.trim_start_matches("*.")))
        .collect();
    let script = format!(
        "POSIX path of (choose file of type {{{}}})",
        types.join(", ")
    );
    let mut command = Command::new("osascript");
    command.args(["-e", &script]);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn dialog(files: &Files) -> Command {
    let mut command = Command::new("zenity");
    command
        .arg("--file-selection")
        .arg(format!(
            "--file-filter={} | {}",
            files.name,
            files.patterns.join(" ")
        ))
        .arg("--file-filter=All files | *");
    command
}
