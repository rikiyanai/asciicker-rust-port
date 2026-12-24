//! A game that ends because of a fault says why.

use asciicker_engine::crash;
use bevy::app::AppExit;

/// One test, because only the first fault of a program counts.
#[test]
fn the_reason_of_an_end_is_kept() {
    let folder = std::env::temp_dir().join(format!("asciicker_crash_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("crash.txt");

    // A game may end with an error that it has explained itself.
    let explained = crash::run(file.clone(), || Ok(AppExit::error()));
    assert_eq!(explained, Ok(AppExit::error()));
    assert!(!file.exists());

    // Bevy ends like this when the thread that draws has panicked.
    let silent = crash::run(file.clone(), || {
        let drawing = std::thread::spawn(|| panic!("no picture"));
        assert!(drawing.join().is_err());
        Ok(AppExit::error())
    });
    assert!(silent.unwrap_err().contains("no picture"));
    let report = std::fs::read_to_string(&file).unwrap();
    assert!(report.contains("no picture") && report.contains("crash_report.rs"));

    let main_thread = crash::run(file.clone(), || panic!("a later fault"));
    assert!(main_thread.unwrap_err().contains("no picture"), "the first");
    std::fs::remove_dir_all(folder).unwrap();
}
