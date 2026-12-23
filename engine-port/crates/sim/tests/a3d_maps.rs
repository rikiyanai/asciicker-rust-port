//! Compares the maps read by the port with what the C++ loaders read, and writes them back.
//!
//! `golden/a3d_maps.txt.gz` was recorded by `scripts/cp437_reference/record_maps.sh`: for
//! every map a hash of its terrain and materials, and all records of its world.

use std::io::Read;
use std::path::{Path, PathBuf};

use asciicker_sim::a3d::{Instance, ItemId, MAX_VERSION, Map};
use asciicker_sim::terrain_diagonals::settle_diagonals;

struct Golden {
    /// In the C++ repository.
    path: String,
    terrain: String,
    materials: String,
    /// Version, and whether C++ refused to load the world.
    world: String,
    records: Vec<String>,
}

fn read_golden() -> Vec<Golden> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/a3d_maps.txt.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).expect("golden file"))
        .read_to_string(&mut text)
        .expect("golden file");
    let sections = text.split("map ").skip(1);
    sections
        .map(|section| {
            let mut lines = section.lines().map(str::to_string);
            let mut next = || lines.next().expect("line");
            Golden {
                path: next(),
                terrain: next(),
                materials: next(),
                world: next(),
                records: lines.collect(),
            }
        })
        .collect()
}

/// Where `scripts/fetch_assets.sh` puts a map of the C++ repository.
fn local_path(path: &str) -> PathBuf {
    let local = match path.strip_prefix("numabe/assets/a3d/") {
        Some(name) => format!("assets/a3d/numabe/{name}"),
        None => path.to_string(),
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(local)
}

fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let step = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    bytes.into_iter().fold(2_166_136_261, step)
}

fn bits<const N: usize>(values: [f32; N]) -> String {
    values.map(|v| format!("{:08x}", v.to_bits())).join(" ")
}

fn describe(instance: &Instance) -> String {
    match instance {
        Instance::Mesh {
            mesh_id,
            inst_name,
            tm,
            flags,
            story_id,
            material_key,
            uid,
        } => {
            let tm = tm.map(|v| format!("{:016x}", v.to_bits())).join(" ");
            let (key, is_override) = *material_key;
            let key = if is_override { i32::from(key) } else { -1 };
            format!("mesh [{mesh_id}] [{inst_name}] {tm} {flags} {story_id} {key} {uid}")
        }
        Instance::Sprite {
            sprite_name,
            pos,
            yaw,
            anim,
            frame,
            reps,
            flags,
            story_id,
        } => {
            let reps = reps.map(|v| v.to_string()).join(" ");
            let place = format!("{} {}", bits(*pos), bits([*yaw]));
            format!("sprite [{sprite_name}] {place} {anim} {frame} {reps} {flags} {story_id}")
        }
        Instance::Item {
            item,
            count,
            pos,
            yaw,
            flags,
            story_id,
        } => {
            let item = match item {
                ItemId::Old(number) => number.to_string(),
                ItemId::Definition { id, style, kind } => format!("{id} {style} {kind}"),
            };
            format!(
                "item {item} {count} {} {} {flags} {story_id}",
                bits(*pos),
                bits([*yaw])
            )
        }
    }
}

fn describe_world(map: &Map) -> Vec<String> {
    let mut records: Vec<String> = map.instances.iter().map(describe).collect();
    records.extend(
        map.start
            .iter()
            .map(|start| format!("start {} {}", bits(start.pos), bits([start.yaw, start.dir]))),
    );
    records.extend(map.generators.iter().flatten().map(|g| {
        let numbers = [g.alive_max, g.revive_min, g.revive_max];
        let gear = [g.armor, g.helmet, g.shield, g.sword, g.crossbow];
        let numbers: Vec<_> = numbers.iter().chain(&gear).map(i32::to_string).collect();
        format!("generator {} {}", bits(g.pos), numbers.join(" "))
    }));
    records.extend(map.markers.iter().flatten().map(|m| {
        let [name, label] = [&m.name, &m.label];
        format!(
            "marker [{name}] [{label}] {} {} {} {}",
            bits(m.pos),
            m.fg,
            m.glyph,
            m.kind
        )
    }));
    records.sort();
    records
}

fn check(golden: &Golden, bytes: &[u8]) {
    let name = &golden.path;
    let map = Map::read(bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(
        map.write().as_deref() == Ok(bytes),
        "{name} is written differently"
    );

    let mut patches = map.patches.clone();
    settle_diagonals(&mut patches);
    let patches = patches.iter().flat_map(|patch| {
        let at = [patch.x, patch.y].into_iter().flat_map(i32::to_le_bytes);
        let cells = patch
            .visual
            .as_flattened()
            .iter()
            .chain(patch.height.as_flattened());
        at.chain(cells.chain([&patch.diag]).flat_map(|v| v.to_le_bytes()))
    });
    let terrain = format!("terrain {} {:08x}", map.patches.len(), fnv1a(patches));
    assert_eq!(terrain, golden.terrain, "{name}");
    let cells = map.materials.iter().flatten().flatten().flat_map(|cell| {
        let ([r0, g0, b0], [r1, g1, b1]) = (cell.fg, cell.bg);
        [r0, g0, b0, cell.gl, r1, g1, b1, cell.flags]
    });
    assert_eq!(
        format!("materials {:08x}", fnv1a(cells)),
        golden.materials,
        "{name}"
    );

    let records = describe_world(&map);
    if golden.world == format!("world {} refused", map.version) {
        // C++ does not know the items of old maps.
        assert!(
            map.version < 3 && records.iter().any(|r| r.starts_with("item ")),
            "{name}"
        );
        return;
    }
    assert_eq!(golden.world, format!("world {}", map.version), "{name}");
    let mut expected = golden.records.clone();
    if !map.unread.is_empty() {
        // The engine that recorded this makes generators of anything, the other of nothing.
        assert!(
            name.ends_with("fl4131_original_kana_math_demo.a3d"),
            "{name} is damaged"
        );
        expected.retain(|record| !record.starts_with("generator "));
    }
    assert_eq!(records, expected, "{name}");
}

#[test]
fn maps_are_read_like_cpp_and_written_unchanged() {
    let mut versions = [0; MAX_VERSION as usize + 1];
    let mut missing = Vec::new();
    for golden in read_golden() {
        match std::fs::read(local_path(&golden.path)) {
            Ok(bytes) => {
                check(&golden, &bytes);
                let version = golden.world.split(' ').nth(1).expect("version");
                versions[version.parse::<usize>().expect("version")] += 1;
            }
            Err(_) => missing.push(golden.path),
        }
    }
    println!("maps compared of versions 0 to {MAX_VERSION}: {versions:?}");
    if !missing.is_empty() {
        eprintln!("NOT COMPARED, see scripts/fetch_assets.sh: {missing:?}");
    }
}
