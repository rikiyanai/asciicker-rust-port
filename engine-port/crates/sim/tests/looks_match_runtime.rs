//! Compares the catalog and the functions of the rapture with the C++ CP437 runtime.
//! `scripts/cp437_reference/record_looks.sh` writes the expected values.

use std::fmt::Display;

use asciicker_sim::rapture::beam::{self, Cell, CellKind};
use asciicker_sim::rapture::{standoff, timeline};
use asciicker_sim::skins::Skins;
use asciicker_sim::{
    appearance::{Appearance, Entry},
    catalog,
};

fn golden(name: &str) -> Vec<Vec<String>> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/cp437_looks/"
    );
    let text = std::fs::read_to_string(format!("{dir}{name}")).expect(name);
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

fn number<T: std::str::FromStr>(field: &str) -> T {
    field.parse().ok().expect("number")
}

/// Compares a line of the table with the fields the port computes for it.
fn check(expected: &[String], tolerance: f32, actual: &[&dyn Display]) {
    let actual: Vec<String> = actual.iter().map(|v| v.to_string()).collect();
    let same = |(e, a): (&String, &String)| {
        e == a
            || matches!((e.parse::<f32>(), a.parse::<f32>()),
                (Ok(e), Ok(a)) if (e - a).abs() <= tolerance)
    };
    let fits = expected.len() == actual.len() && expected.iter().zip(&actual).all(same);
    assert!(fits, "{expected:?}\ninstead of\n{actual:?}");
}

struct Fnv(u32);

impl Fnv {
    fn new() -> Self {
        Self(0x811c_9dc5)
    }

    fn add(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }

    fn hex(&self) -> String {
        format!("{:08x}", self.0)
    }
}

fn flag(value: bool) -> u8 {
    value.into()
}

#[test]
fn catalog() {
    let table = golden("catalog.txt");
    let skins = Skins::built_in();
    let count = |kind| table.iter().filter(|row| row[0] == kind).count();
    let counts = table
        .iter()
        .find(|row| row[0] == "counts")
        .expect("C++ catalog counts");
    assert_eq!(
        ["item", "mount", "profile", "skin"].map(count),
        [1, 2, 3, 4].map(|i| number::<usize>(&counts[i]))
    );
    for row in &table {
        match row[0].as_str() {
            "item" => {
                let item = catalog::item(number(&row[1])).expect("item");
                let block = item.block.as_ref();
                let size = |value: fn(&catalog::Block) -> f32| block.map_or(0.0, value);
                check(
                    row,
                    0.0,
                    &[
                        &"item",
                        &item.id,
                        &item.slot,
                        &item.mount,
                        &item.swing_kind,
                        &(item.usage as u8),
                        &item.swing_ticks,
                        &item.swing_range,
                        &item.projectile_units_per_tick,
                        &flag(block.is_some()),
                        &item.break_power,
                        &block.map_or(0, |b| b.durability),
                        &size(|b| b.place_distance),
                        &size(|b| b.half_width),
                        &size(|b| b.height),
                        &item.slug,
                        &format!("assets/sprites/{}.xp", item.sprite),
                        &block.map_or("-".to_string(), |b| format!("assets/meshes/{}.akm", b.mesh)),
                    ],
                );
            }
            "mount" => {
                let mount = catalog::mount(number(&row[1])).expect("mount");
                check(row, 0.0, &[&"mount", &mount.id, &mount.state, &mount.rig]);
            }
            "profile" => {
                let skin = skins.profile(number(&row[1])).expect("profile");
                // The port adds the adventurer at the end of the circle.
                let next = match skins.after(skin.profile).alias.as_deref() {
                    Some("adventurer") => "wallace",
                    alias => alias.expect("a skin to choose"),
                };
                let mut equipped = Appearance {
                    skin: skin.id,
                    ..Default::default()
                };
                equipped.wear(Entry::worn(
                    catalog::item(catalog::item_id::HELMET).unwrap(),
                ));
                let has_gear = skins.is_complete(&equipped);
                check(
                    row,
                    0.0,
                    &[
                        &"profile",
                        &skin.profile,
                        &skin.id,
                        &skin.slug,
                        &flag(has_gear),
                        &next,
                    ],
                );
            }
            "skin" => {
                // Whoever names no known skin gets the adventurer instead of Wallace.
                let known = !matches!(row[1].as_str(), "-" | "default" | "gromit" | "nobody");
                let profile = skins.requested(&row[1]).profile;
                if known {
                    check(row, 0.0, &[&"skin", &row[1], &profile]);
                } else {
                    assert_eq!(profile, catalog::profile_id::ADVENTURER);
                }
            }
            "counts" => {}
            other => panic!("{other}"),
        }
    }
}

fn beam_hash(rows: i32, seed: u32, tick: u32) -> String {
    let length = timeline::eval(tick).beam_length;
    let mut hash = Fnv::new();
    for row in -1..=20 {
        for dx in -20..=20 {
            let cell = beam::cell_at(dx, row, rows, length, tick, seed);
            hash.add(&cell.map_or([0; 4], |c| [c.kind as u8, c.glyph, c.band, c.shadow]));
        }
    }
    hash.hex()
}

fn shade_hash(cell: Cell, is_sprite: bool) -> String {
    let mut hash = Fnv::new();
    for color in 0..=255_u8 {
        let target = [b'x', color, color.wrapping_mul(7)];
        hash.add(&beam::shade(
            target,
            color.wrapping_mul(13),
            cell,
            is_sprite,
        ));
    }
    hash.hex()
}

#[test]
fn rapture() {
    let table = golden("rapture.txt");
    // 201 ticks, 48 rows of the beam, 73 ticks of 12 beams, 6 kinds of light, 9 fades and
    // 14 places around a body.
    assert_eq!(table.len(), 201 + 48 + 73 * 12 + 15 * 6 + 9 + 1 + 14 * 4);
    let body = [3.0, -2.0];
    // From libm.
    const TOLERANCE: f32 = 2e-5;
    for row in &table {
        let n = |i: usize| number::<f32>(&row[i]);
        match row[0].as_str() {
            "state" => {
                let tick = number(&row[1]);
                let s = timeline::eval(tick);
                check(
                    row,
                    0.0,
                    &[
                        &"state",
                        &tick,
                        &(s.phase as u8),
                        &s.progress,
                        &s.body_offset,
                        &flag(s.body_visible),
                        &s.dissolve,
                        &s.ufo_offset,
                        &flag(s.ufo_visible),
                        &s.beam_length,
                        &timeline::ufo_frame(tick, 4),
                    ],
                );
            }
            "row" => {
                let (rows, at) = (number(&row[1]), number(&row[2]));
                let half = beam::half_width(at, rows);
                check(
                    row,
                    0.0,
                    &[&"row", &rows, &at, &half, &beam::row_reach(at, rows)],
                );
            }
            "beam" => {
                let (rows, seed, tick) = (number(&row[1]), number(&row[2]), number(&row[3]));
                check(
                    row,
                    0.0,
                    &[&"beam", &rows, &seed, &tick, &beam_hash(rows, seed, tick)],
                );
            }
            "shade" => {
                use CellKind::*;
                let kinds = [Core, Edge, Mote, Glow, Ring];
                let kind = kinds[number::<usize>(&row[1]) - 1];
                let [glyph, band, shadow] = [2, 3, 4].map(|i| number(&row[i]));
                let cell = Cell {
                    kind,
                    glyph,
                    band,
                    shadow,
                };
                let hash = shade_hash(cell, row[5] == "1");
                let fields: [&dyn Display; 7] = [
                    &"shade",
                    &(kind as u8),
                    &glyph,
                    &band,
                    &shadow,
                    &row[5],
                    &hash,
                ];
                check(row, 0.0, &fields);
            }
            "dissolve" => {
                let mut hash = Fnv::new();
                for color in 0..=255 {
                    hash.add(&[timeline::dissolve_color(color, n(1) / 255.0)]);
                }
                check(row, 0.0, &[&"dissolve", &row[1], &hash.hex()]);
            }
            "radius" => check(
                row,
                TOLERANCE,
                &[
                    &"radius",
                    &standoff::footprint_radius(),
                    &standoff::companion_radius(),
                    &standoff::retreat_radius(),
                ],
            ),
            "companion" => {
                let radius = standoff::companion_radius();
                let s = standoff::companion_step(body, [n(1), n(2)], radius, row[3] == "1");
                let numbers = [s.goal[0], s.goal[1], s.distance, s.force[0], s.force[1]];
                let mut fields: Vec<&dyn Display> = vec![&row[0], &row[1], &row[2], &row[3]];
                let moving = flag(s.moving);
                fields.push(&moving);
                fields.extend(numbers.iter().map(|v| v as &dyn Display));
                check(row, TOLERANCE, &fields);
            }
            "retreat" => {
                let force = standoff::retreat_force(body, [n(1), n(2)], standoff::retreat_radius());
                let [x, y] = force.unwrap_or_default();
                let retreats = flag(force.is_some());
                check(
                    row,
                    TOLERANCE,
                    &[&"retreat", &row[1], &row[2], &retreats, &x, &y],
                );
            }
            "walk" => {
                let ([x, y], yaw) = standoff::walk_along([n(1), n(2)]);
                check(row, TOLERANCE, &[&"walk", &row[1], &row[2], &x, &y, &yaw]);
            }
            other => panic!("{other}"),
        }
    }
}
