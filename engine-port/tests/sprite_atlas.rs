//! Compares the character sprites with those loaded by the C++ CP437 runtime.

use std::path::Path;

use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::render::sprite_atlas::SpriteAtlas;

const EXPECTED: &str = include_str!("golden/sprite_atlases.txt");

fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> u32 {
    bytes.into_iter().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ byte as u32).wrapping_mul(0x0100_0193)
    })
}

fn describe(name: &str, atlas: &SpriteAtlas) -> String {
    let frame_hashes = atlas
        .frames
        .iter()
        .map(|cells| fnv1a(cells.iter().flat_map(|c| [c.fg, c.bk, c.gl, c.spare])));
    let hash = fnv1a(frame_hashes.flat_map(u32::to_le_bytes));
    let join = |values: &[i32]| {
        values
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    let lengths: Vec<i32> = atlas.anims.iter().map(|&len| len as i32).collect();
    let [width, height] = atlas.frame_size;
    let [anchor, reflected] = atlas.anchors;
    format!(
        "{name} {} {} {} {width}x{height} {} {} {hash:08x}",
        1 + atlas.has_reflection as u32,
        atlas.angles,
        join(&lengths),
        join(&anchor),
        join(&reflected),
    )
}

#[test]
fn character_sprites_match_the_cp437_runtime() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sprites");
    let mut count = 0;
    for expected in EXPECTED.lines().filter(|line| !line.starts_with('#')) {
        let name = expected.split(' ').next().unwrap();
        // The loader spoils cells beside a swoosh. Actors in C++ show other cells, which
        // `looks_parity.rs` checks.
        if name.starts_with("attack") || name.starts_with("wolack") {
            continue;
        }
        let bytes = std::fs::read(dir.join(format!("{name}.xp"))).expect(name);
        let atlas = SpriteAtlas::from_xp(&parse_xp(&bytes).expect(name)).expect(name);
        assert_eq!(describe(name, &atlas), expected);
        count += 1;
    }
    assert_eq!(count, 96);
}
