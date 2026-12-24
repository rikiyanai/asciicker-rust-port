//! Compares whole runs with sheets that the Python pipeline made from the same pictures; see
//! `scripts/record_reference.py`.

use std::path::{Path, PathBuf};

use asciicker_assetgen::background::Background;
use asciicker_assetgen::pipeline::{Job, Source, run};
use asciicker_assetgen::template;
use asciicker_viewer::sheet::Sheet;
use serde_json::Value;

fn tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

struct Case {
    job: Job,
    /// Error of the run, or empty.
    error: String,
    /// Quality score of the run.
    score: f64,
}

/// Reads `name picture angles frames cell background [template]` and `name | error | score`.
fn cases() -> Vec<Case> {
    let read = |name: &str| std::fs::read_to_string(tests().join(name)).unwrap();
    let templates = template::load(&template::folder()).unwrap();
    let (cases, results) = (read("cases.txt"), read("golden/results.txt"));
    assert_eq!(cases.lines().count(), results.lines().count());
    (cases.lines().zip(results.lines()))
        .map(|(case, result)| {
            let words: Vec<&str> = case.split_whitespace().collect();
            let result: Vec<&str> = result.split('|').map(str::trim).collect();
            assert_eq!(words[0], result[0]);
            let template = words.get(6).map(|name| {
                let found = templates.iter().find(|template| template.name == *name);
                found.unwrap().clone()
            });
            let job = Job {
                name: words[0].into(),
                source: Source::Picture(tests().join("pictures").join(words[1])),
                angles: words[2].parse().unwrap(),
                frames: words[3].split(',').map(|n| n.parse().unwrap()).collect(),
                cell: words[4].parse().unwrap(),
                transparency: false,
                background: match words[5] {
                    "key_color" => Background::KeyColor,
                    "auto" => Background::Auto,
                    _ => Background::None,
                },
                template,
            };
            Case {
                job,
                error: result[1].into(),
                score: result[2].parse().unwrap_or(0.0),
            }
        })
        .collect()
}

/// How many cells differ, per layer.
fn differences(ours: &Path, reference: &Path) -> Vec<usize> {
    let (ours, reference) = (Sheet::read(ours).unwrap(), Sheet::read(reference).unwrap());
    assert_eq!(ours.layers.len(), reference.layers.len());
    (ours.layers.iter().zip(&reference.layers))
        .map(|(ours, reference)| {
            let size = |layer: &asciicker_viewer::sheet::Layer| (layer.width, layer.height);
            assert_eq!(size(ours), size(reference));
            let cells = ours.cells().iter().zip(reference.cells());
            cells.filter(|(ours, reference)| ours != reference).count()
        })
        .collect()
}

#[test]
fn sheets_equal_those_of_the_python_pipeline() {
    let staging = tempfile::tempdir().unwrap();
    let mut wrong = Vec::new();
    for case in cases() {
        let name = &case.job.name;
        let mut log = Vec::new();
        let result = run(&case.job, staging.path(), &mut log);
        let log = String::from_utf8(log).unwrap();
        let path = match result {
            Ok(path) => path,
            Err(error) => {
                let error = error.to_string();
                if case.error.is_empty() || !error.starts_with(&case.error) {
                    wrong.push(format!("{name}: {error}\n{log}"));
                }
                continue;
            }
        };
        if !case.error.is_empty() {
            wrong.push(format!("{name}: no error, expected {}", case.error));
            continue;
        }
        let cells = differences(&path, &tests().join(format!("golden/{name}.xp")));
        if cells.iter().any(|&count| count > 0) {
            wrong.push(format!(
                "{name}: cells that differ per layer: {cells:?}\n{log}"
            ));
        }
        let score = score(staging.path(), &log);
        if (score - case.score).abs() > 1e-4 {
            wrong.push(format!("{name}: score {score}, expected {}", case.score));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// The score in the record of the job, whose path is in the log.
fn score(staging: &Path, log: &str) -> f64 {
    let line = log.lines().find_map(|line| line.split_once("manifest: "));
    let path = Path::new(line.unwrap().1);
    assert!(path.starts_with(staging));
    let record: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    record["branch_tree"]["nodes"][0]["quality_score"]
        .as_f64()
        .unwrap()
}
