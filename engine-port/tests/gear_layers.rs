//! Takes the gear out of the sheets of the adventurer, and proves that these layers over his bare
//! body give his sheets again, cell by cell.
//!
//! The layers are in `assets/sprites/gear`. After a change of the sheets, the bodies or `gear.json`
//! run this with `WRITE_GEAR=1` to write them.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::PathBuf;

use asciicker_engine::actors::compose::{Canvas, KEY, Piece, THROUGH, filled, lay_over, quarters};
use asciicker_engine::asset_loader::xp_sprite::{XpCell, XpLayer, XpSprite, parse_xp};
use asciicker_engine::render::sprite_atlas::{MAGENTA, SheetLayout, SpriteAtlas, merge_layers};
use asciicker_sim::creatures::mounted;
use asciicker_sim::skins::{Layers, Part, Picture, Role, Skins};

/// Skin, shirt and trousers of the adventurer. Gear has none of these colors.
const BODY_COLORS: [Rgb; 4] = [[255, 85, 85], [170, 0, 170], [0, 0, 170], [85, 85, 255]];

type Rgb = [u8; 3];

const NOTHING: XpCell = XpCell {
    glyph: 32,
    fg: THROUGH,
    bg: THROUGH,
};

fn sprites() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "assets", "sprites"]
        .iter()
        .collect()
}

fn read(name: &str) -> XpSprite {
    let path = sprites().join(format!("{name}.xp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    parse_xp(&bytes).expect(name)
}

fn write(name: &str, xp: &XpSprite) {
    let mut bytes = Vec::new();
    let header = [xp.version, xp.layers.len() as i32];
    bytes.extend(header.iter().flat_map(|v| v.to_le_bytes()));
    for layer in &xp.layers {
        bytes.extend(
            [layer.width, layer.height]
                .iter()
                .flat_map(|v| v.to_le_bytes()),
        );
        for cell in &layer.cells {
            bytes.extend(cell.glyph.to_le_bytes());
            bytes.extend(cell.fg);
            bytes.extend(cell.bg);
        }
    }
    let path = sprites().join(format!("{name}.xp"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    file.write_all(&bytes).unwrap();
    file.finish().unwrap();
}

/// The adventurer alone, with all layers that `gear.json` wants, whether they are there or not.
fn adventurer() -> Skins {
    let read = |name: &str| std::fs::read_to_string(sprites().join(name)).expect(name);
    let gear = read("gear/gear.json");
    let profile = read("skins/adventurer/profile.json");
    let words = gear.split('"').chain(profile.split('"'));
    let mut sheets: Vec<String> = words.map(str::to_string).collect();
    for entry in std::fs::read_dir(sprites()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        sheets.extend(name.strip_suffix(".xp").map(str::to_string));
    }
    let own = ["attack", "wolf-rider", "wolf-attack-rider", "bee-rider"];
    sheets.extend(own.map(|family| format!("skins/adventurer/{family}")));
    // Words that only look like the names of layers do no harm.
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    Skins::read(&gear, &[("adventurer", &profile)], &sheets).unwrap()
}

/// The merged picture with one color for all that is transparent.
fn picture(xp: &XpSprite) -> Vec<XpCell> {
    let cells = merge_layers(xp).into_iter().zip(&xp.layers[0].cells);
    let clean = |(mut cell, key): (XpCell, &XpCell)| {
        let is_hidden = cell.bg == MAGENTA;
        for color in [&mut cell.fg, &mut cell.bg] {
            if is_hidden || *color == key.bg {
                *color = KEY;
            }
        }
        cell
    };
    cells.map(clean).collect()
}

/// The glyphs of the face of the adventurer. They move with some items.
const FACE: [u32; 7] = [19, 39, 46, 94, 96, 118, 240];
const EMBLEM: u32 = 64;

/// What can be seen of a cell: its quarters, and the glyph and its color if it is no block.
fn seen(cell: &XpCell) -> ([Rgb; 4], Option<(u32, Rgb)>) {
    let is_block = matches!(cell.glyph, 0 | 32 | 219..=223 | 255) || cell.fg == cell.bg;
    (quarters(cell), (!is_block).then_some((cell.glyph, cell.fg)))
}

/// The part of `whole` that is gear and not there yet, with the rest transparent.
fn gear_in(whole: &XpCell, below: &XpCell, mount: &XpCell) -> XpCell {
    // Items also show more of the mount, whose fur has its own pattern.
    if seen(whole) == seen(mount) && seen(whole).1.is_some() {
        return NOTHING;
    }
    let below = quarters(below);
    let is_new = |color: Rgb, places: &[usize]| {
        let is_all = |cell: &[Rgb; 4]| places.iter().all(|i| cell[*i] == color);
        color != KEY && !BODY_COLORS.contains(&color) && !is_all(&below)
    };
    let mut cell = *whole;
    match seen(whole).1 {
        Some((_, color)) => {
            // A glyph needs its own ground, unless that is a part of the body.
            if color == KEY || BODY_COLORS.contains(&color) {
                cell.glyph = 32;
            }
            // The emblem never stands alone.
            if whole.glyph != EMBLEM && !is_new(whole.bg, &[0, 1, 2, 3]) {
                cell.bg = THROUGH;
                if FACE.contains(&whole.glyph) {
                    return NOTHING;
                }
            }
        }
        None => {
            let filled = filled(whole.glyph);
            let rest: Vec<usize> = (0..4).filter(|i| !filled.contains(i)).collect();
            if filled.is_empty() || !is_new(whole.fg, filled) {
                cell.fg = THROUGH;
            }
            if rest.is_empty() || !is_new(whole.bg, &rest) {
                cell.bg = THROUGH;
            }
        }
    }
    if cell.bg == THROUGH && (cell.fg == THROUGH || cell.glyph == 32) {
        NOTHING
    } else {
        cell
    }
}

fn layer(xp: &XpSprite, cells: Vec<XpCell>) -> XpLayer {
    XpLayer {
        width: xp.width,
        height: xp.height,
        cells,
    }
}

fn sheet_with(like: &XpSprite, picture: Vec<XpCell>, on_model: Vec<XpCell>) -> XpSprite {
    let mut layers = like.layers[..2].to_vec();
    layers.push(layer(like, picture));
    if on_model.iter().any(|cell| *cell != NOTHING) {
        layers.push(layer(like, on_model));
    }
    XpSprite {
        layers,
        ..like.clone()
    }
}

/// A composed picture as a sheet, in frames like those of `body`.
fn finished(canvas: &Canvas, body: &XpSprite) -> XpSprite {
    assert_eq!(canvas.layout, SheetLayout::read(body).unwrap());
    let cells = canvas.cells.iter().map(|cell| match cell {
        cell if seen(cell) == ([KEY; 4], None) => XpCell {
            glyph: 32,
            fg: [0; 3],
            bg: MAGENTA,
        },
        cell => *cell,
    });
    let mut layers = body.layers[..2].to_vec();
    layers.push(layer(body, cells.collect()));
    XpSprite {
        layers,
        ..body.clone()
    }
}

const EARS: &str = "gear/wolf-ears";

/// The ears of the wolf are glyphs without ground. When it comes toward the viewer they stand
/// before the adventurer in his sheets, with his color as ground.
fn ears(wolf: &XpSprite) -> XpSprite {
    let layout = SheetLayout::read(wolf).unwrap();
    let cells = picture(wolf).into_iter().enumerate().map(|(i, cell)| {
        let is_at_front = i % wolf.height as usize / layout.frame_size[1] == 0;
        let is_ear = is_at_front && matches!(cell.glyph, 30 | 31) && cell.bg == KEY;
        if is_ear { cell } else { NOTHING }
    });
    sheet_with(wolf, cells.collect(), Vec::new())
}

#[derive(Default)]
struct Extraction {
    sheets: BTreeMap<String, XpSprite>,
    pieces: HashMap<String, Piece>,
}

impl Extraction {
    fn add(&mut self, part: &Part, xp: XpSprite) {
        let piece = Piece::read(&xp, part.role).expect(part.sheet);
        self.pieces.insert(part.sheet.into(), piece);
        self.sheets.insert(part.sheet.into(), xp);
    }

    fn compose(&self, layers: &Layers, takes: impl Fn(&Part) -> bool) -> Canvas {
        let parts = layers.parts.iter().filter(|part| takes(part)).cloned();
        let layers = Layers {
            parts: parts.collect(),
            ..*layers
        };
        Canvas::compose(&layers, &self.pieces).unwrap()
    }

    /// Finds the layers that `layers` has and nobody has found yet.
    fn extract(&mut self, layers: &Layers, original: &XpSprite) {
        for part in &layers.parts {
            if self.pieces.contains_key(part.sheet) {
                continue;
            }
            let Role::Gear { is_single } = part.role else {
                let xp = match part.role {
                    Role::Swoosh => {
                        let last = original.layers.last().unwrap().cells.iter();
                        let is_hidden = |cell: &XpCell| cell.bg == MAGENTA;
                        let own = last.map(|c| if is_hidden(c) { NOTHING } else { *c });
                        let own: Vec<XpCell> = own.collect();
                        // Beside it the sheets show the colors of the adventurer.
                        let is_body = |cell: &XpCell| BODY_COLORS.contains(&cell.bg);
                        let key = |i: usize| original.layers[0].cells[i].bg;
                        let common = own.iter().enumerate().map(|(i, cell)| match is_body(cell) {
                            true => XpCell {
                                bg: key(i),
                                ..*cell
                            },
                            false => *cell,
                        });
                        let common = common.collect();
                        let own = own.iter().map(|c| if is_body(c) { *c } else { NOTHING });
                        sheet_with(original, common, own.collect())
                    }
                    Role::Mount { .. } if part.sheet == EARS => ears(&read("wolfie")),
                    _ => read(part.sheet),
                };
                self.add(part, xp);
                continue;
            };
            let has_swoosh = layers.parts.iter().any(|part| part.role == Role::Swoosh);
            let mut whole = original.clone();
            if has_swoosh && is_single {
                whole.layers.pop();
            }
            // It has to be there, because it may have larger frames than the body.
            let empty = vec![NOTHING; whole.layers[2].cells.len()];
            self.add(part, sheet_with(original, empty.clone(), Vec::new()));
            let is_known = |other: &Part| {
                let is_later = is_single
                    && !matches!(
                        other.role,
                        Role::Gear { is_single: true } | Role::Body | Role::Mount { .. }
                    );
                self.pieces.contains_key(other.sheet) && !is_later
            };
            let below = self.compose(layers, is_known);
            assert_eq!(
                below.layout,
                SheetLayout::read(original).unwrap(),
                "{}",
                part.sheet
            );
            // The mount in frames of the same size.
            let nobody = XpSprite {
                layers: vec![
                    original.layers[0].clone(),
                    original.layers[1].clone(),
                    layer(original, vec![NOTHING; empty.len()]),
                ],
                ..original.clone()
            };
            let body = Piece::read(&nobody, Role::Body).unwrap();
            let name = layers.parts.iter().find(|part| part.role == Role::Body);
            let name = name.unwrap().sheet;
            let body = self.pieces.insert(name.into(), body).unwrap();
            let mount = self.compose(layers, |p| {
                matches!(p.role, Role::Mount { .. } | Role::Body)
            });
            self.pieces.insert(name.into(), body);

            let (mut found, mut on_model) = (empty.clone(), empty);
            for (i, whole) in picture(&whole).iter().enumerate() {
                if seen(whole) == seen(&below.cells[i]) {
                    continue;
                }
                found[i] = gear_in(whole, &below.cells[i], &mount.cells[i]);
                let sum = lay_over(below.cells[i], found[i]);
                if seen(&sum) != seen(whole) {
                    on_model[i] = *whole;
                }
            }
            self.add(part, sheet_with(original, found, on_model));
        }
    }
}

fn is_same(a: &XpSprite, b: &XpSprite) -> bool {
    let cells = |xp: &XpSprite| {
        let layers = xp.layers.iter().map(|layer| layer.cells.clone());
        layers.collect::<Vec<_>>()
    };
    cells(a) == cells(b)
}

#[test]
fn gear_over_the_bare_adventurer_gives_his_sheets() {
    let skins = adventurer();
    let mut looks: Vec<_> = skins
        .all_looks()
        .filter(|(appearance, ..)| mounted(appearance.mount).is_none())
        .filter(|(appearance, ..)| {
            appearance.mount != asciicker_sim::catalog::mount_id::BROOM
                && appearance
                    .entries
                    .iter()
                    .all(|entry| !matches!(entry.item, 440..=442))
        })
        .filter_map(|(appearance, _, look)| {
            let recipe = look.sheet.recipe();
            let Picture::File(file) = recipe.picture else {
                panic!("the adventurer is drawn, except on creatures");
            };
            let is_whole = recipe.swoosh.is_none();
            is_whole.then_some((appearance.entries.len(), file, look.sheet.layers()))
        })
        .collect();
    looks.sort_by_key(|(items, file, _)| (*items, file.clone()));
    looks.dedup_by_key(|(_, file, _)| file.clone());
    assert_eq!(looks.len(), 144);

    let mut extraction = Extraction::default();
    let mut table: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    let must_write = std::env::var_os("WRITE_GEAR").is_some();
    for (_, file, layers) in &looks {
        // Nobody drew him on skis with gear: these sheets are written here, for the CP437 game.
        let body = layers.parts.iter().find(|part| part.role == Role::Body);
        let body = body.unwrap().sheet;
        if must_write && file.starts_with("ski-") && file != body {
            let body = read(body);
            extraction.extract(layers, &body);
            write(
                file,
                &finished(&extraction.compose(layers, |_| true), &body),
            );
        }
        let original = read(file);
        extraction.extract(layers, &original);
        let made = extraction.compose(layers, |_| true);
        assert_eq!(made.layout, SheetLayout::read(&original).unwrap(), "{file}");
        // Such cells would be hidden, whatever else they say.
        assert!(made.cells.iter().all(|cell| cell.bg != THROUGH), "{file}");
        let heights = |atlas: SpriteAtlas| -> Vec<u8> {
            let cells = atlas.frames.into_iter().flatten();
            cells.map(|cell| cell.spare).collect()
        };
        assert_eq!(
            heights(made.atlas()),
            heights(SpriteAtlas::from_xp(&original).unwrap()),
            "{file}"
        );
        let family = file.split('-').next().unwrap();
        let counts = table.entry(family.into()).or_default();
        for (i, (made, original)) in made.cells.iter().zip(&picture(&original)).enumerate() {
            let is_empty = |cell: &XpCell| {
                seen(cell)
                    == seen(&XpCell {
                        fg: KEY,
                        bg: KEY,
                        glyph: 32,
                    })
            };
            if is_empty(made) && is_empty(original) {
                counts[0] += 1;
            } else if made == original {
                counts[1] += 1;
            } else if seen(made) == seen(original) {
                counts[2] += 1;
            } else {
                counts[3] += 1;
                // Beside the bare rider the sheets have holes in the mount. A body cannot have them.
                let is_hole = |(made, original): (&Rgb, &Rgb)| made == original || *original == KEY;
                let quarters = [quarters(made), quarters(original)];
                let is_known = matches!(file.as_str(), "wolfie-0000" | "bigbee-0000");
                assert!(
                    is_known && quarters[0].iter().zip(&quarters[1]).all(is_hole),
                    "{file}, cell {i}: {made:?} instead of {original:?}"
                );
            }
        }
    }
    println!("cells of all sheets: empty, equal, equal in another glyph, hole in the mount closed");
    for (family, counts) in &table {
        println!("{family}: {counts:?}");
    }

    println!("cells of the layers: gear, changes of the adventurer himself");
    let count = |xp: &XpSprite, layer: usize| {
        let cells = xp.layers.get(layer).map(|layer| layer.cells.iter());
        cells.map_or(0, |cells| cells.filter(|cell| **cell != NOTHING).count())
    };
    let mut wrong = Vec::new();
    for (name, xp) in &extraction.sheets {
        if !name.starts_with("gear/") {
            continue;
        }
        println!("{name}: {} {}", count(xp, 2), count(xp, 3));
        if must_write {
            write(name, xp);
        } else if !is_same(&read(name), xp) {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "run this with WRITE_GEAR=1: {wrong:?}");
}
