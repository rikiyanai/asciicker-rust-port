//! The scenes on level ground of `scripts/cp437_reference/record_server.cpp`.

use std::fs::File;
use std::io::Read;

fn replay(name: &str) {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/server");
    let file = File::open(format!("{folder}/{name}.scene.gz")).unwrap();
    let mut scene = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut scene)
        .unwrap();
    super::testing::replay(name, &scene, None);
}

#[test]
fn session() {
    replay("session");
}

#[test]
fn fight() {
    replay("fight");
}

#[test]
fn crossbow() {
    replay("crossbow");
}

#[test]
fn mounts() {
    replay("mounts");
}

#[test]
fn blocks() {
    replay("blocks");
}

#[test]
fn breaking_blocks() {
    replay("breaking");
}

#[test]
fn limits() {
    replay("limits");
}

#[test]
fn anything() {
    replay("anything_1");
    replay("anything_2");
}

#[test]
fn duels() {
    for tactics in ["automatic", "contact", "recipe", "recipe_automatic"] {
        for direction in [0, 3, 6] {
            replay(&format!("duel_{tactics}_{direction}_{}", direction + 1));
        }
    }
}
