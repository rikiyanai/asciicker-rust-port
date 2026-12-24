//! A game that ends because of a fault says why.

use asciicker_engine::crash;
use bevy::app::AppExit;

/// One test, because the panic hook belongs to the whole program.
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

    // The game goes on after a fault in a map. It must not hide what ends the game later.
    let later = crash::run(file.clone(), || {
        let loading = std::thread::spawn(|| panic!("a bad map"));
        assert!(loading.join().is_err());
        panic!("the end")
    });
    assert!(later.unwrap_err().contains("the end"));
    let report = std::fs::read_to_string(&file).unwrap();
    assert!(report.contains("a bad map") && report.contains("the end"));
    assert!(!report.contains("no picture"), "of the game before");

    // Whoever plays on and leaves in peace is told nothing.
    let peaceful = crash::run(file.clone(), || {
        let loading = std::thread::spawn(|| panic!("a bad map"));
        assert!(loading.join().is_err());
        Ok(AppExit::Success)
    });
    assert_eq!(peaceful, Ok(AppExit::Success));

    // Without the file the user still sees the reason.
    let unwritten = crash::run(folder.clone(), || panic!("no file"));
    let unwritten = unwritten.unwrap_err();
    assert!(unwritten.contains("no file") && !unwritten.contains("More is in"));
    std::fs::remove_dir_all(folder).unwrap();
}
