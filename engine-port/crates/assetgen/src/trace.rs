//! With `ASSET_PIPELINE_DEBUG` set, each run leaves a log and its intermediate pictures in
//! `debug`. `ASSET_MAX_TRACES` limits how many runs are kept.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::Result;
use crate::picture::Picture;

const KEPT_RUNS: usize = 50;

pub struct Trace {
    /// The log and the folder of the pictures.
    files: Option<(PathBuf, PathBuf)>,
    request: String,
}

/// Whether the environment variable is set to something like "yes".
pub fn enabled(variable: &str) -> bool {
    let value = std::env::var(variable).unwrap_or_default();
    matches!(
        value.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on" | "y"
    )
}

impl Trace {
    pub fn new(staging: &Path, name: &str) -> Result<Self> {
        let stamp = Utc::now().stamp();
        let request = format!("req_{stamp}");
        if !enabled("ASSET_PIPELINE_DEBUG") {
            let files = None;
            return Ok(Self { files, request });
        }
        let folder = staging.join("debug");
        let kept = std::env::var("ASSET_MAX_TRACES").ok();
        remove_old(
            &folder,
            kept.and_then(|n| n.parse().ok()).unwrap_or(KEPT_RUNS),
        );
        let name = format!("{}_{stamp}", slug(name));
        let pictures = folder.join(format!("{name}_artifacts"));
        fs::create_dir_all(&pictures)?;
        let log = folder.join(format!("{name}_pipeline.jsonl"));
        let files = Some((log, pictures));
        Ok(Self { files, request })
    }

    pub fn log_path(&self) -> Option<&Path> {
        self.files.as_ref().map(|(log, _)| log.as_path())
    }

    /// Adds a line with the fields of the JSON object that `fields` gives.
    pub fn log(&self, event: &str, fields: impl FnOnce() -> Value) -> Result<()> {
        let Some((log, _)) = &self.files else {
            return Ok(());
        };
        let mut line = json!({
            "timestamp": Utc::now().iso(),
            "event": event,
            "request_id": self.request,
            "entry_point": "run",
        });
        if let (Value::Object(line), Value::Object(fields)) = (&mut line, fields()) {
            line.extend(fields);
        }
        let mut file = fs::OpenOptions::new().create(true).append(true).open(log)?;
        Ok(writeln!(file, "{line}")?)
    }

    pub fn picture(&self, label: &str, picture: impl FnOnce() -> Picture) -> Result<()> {
        let Some((_, folder)) = &self.files else {
            return Ok(());
        };
        let path = folder.join(format!("{label}.png"));
        picture().save(&path)?;
        self.log("artifact", || json!({ "label": label, "path": path }))
    }
}

/// `name` with only letters, digits, `-` and `_`.
fn slug(name: &str) -> String {
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let slug: String = (name.chars())
        .map(|c| if allowed(c) { c } else { '_' })
        .collect();
    match slug.trim_matches('_') {
        "" => "asset".into(),
        slug => slug.into(),
    }
}

/// Deletes the oldest runs. What cannot be deleted stays.
fn remove_old(folder: &Path, kept: usize) {
    let mut runs: Vec<_> = (fs::read_dir(folder).into_iter().flatten().flatten())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let name = name.strip_suffix("_artifacts")?.to_owned();
            Some((entry.metadata().ok()?.modified().ok()?, name))
        })
        .collect();
    runs.sort();
    runs.truncate(runs.len().saturating_sub(kept));
    for (_, name) in runs {
        let _ = fs::remove_dir_all(folder.join(format!("{name}_artifacts")));
        let _ = fs::remove_file(folder.join(format!("{name}_pipeline.jsonl")));
    }
}

/// A moment in universal time.
#[derive(Debug, Clone, Copy)]
pub struct Utc(Duration);

impl Utc {
    pub fn now() -> Self {
        Self(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
        )
    }

    /// Year, month and day (after Howard Hinnant's `civil_from_days`).
    fn date(self) -> (u64, u64, u64) {
        let days = self.0.as_secs() / 86_400 + 719_468;
        let (era, day) = (days / 146_097, days % 146_097);
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        (era * 400 + year + u64::from(month <= 2), month, day)
    }

    fn time(self) -> (u64, u64, u64, u32) {
        let seconds = self.0.as_secs() % 86_400;
        let micros = self.0.subsec_micros();
        (seconds / 3600, seconds / 60 % 60, seconds % 60, micros)
    }

    /// For file names: `20260412_170501_000123`.
    pub fn stamp(self) -> String {
        let ((year, month, day), (hour, minute, second, micros)) = (self.date(), self.time());
        format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}_{micros:06}")
    }

    /// `2026-04-12T17:05:01.000123+00:00`.
    pub fn iso(self) -> String {
        let ((year, month, day), (hour, minute, second, micros)) = (self.date(), self.time());
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{micros:06}+00:00")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        let iso = |seconds| Utc(Duration::from_secs(seconds)).iso();
        assert_eq!(iso(0), "1970-01-01T00:00:00.000000+00:00");
        assert_eq!(iso(951_782_399), "2000-02-28T23:59:59.000000+00:00");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00.000000+00:00");
        assert_eq!(iso(1_735_689_599), "2024-12-31T23:59:59.000000+00:00");
    }

    #[test]
    fn names_become_file_names() {
        assert_eq!(slug("my orc/1"), "my_orc_1");
        assert_eq!(slug("//"), "asset");
    }
}
