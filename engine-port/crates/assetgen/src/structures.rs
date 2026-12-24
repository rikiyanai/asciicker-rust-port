//! Draws the sheets and meshes of the structures of `crates/sim/structures.json` from their boxes,
//! which are also what is in the way, so that the three always agree.

use std::fmt::Write as _;
use std::path::Path;

use asciicker_sim::catalog::{Part, STRUCTURES, Side, Structure};
use asciicker_viewer::sheet::{Cell, Layer, Rgb, Sheet};

use crate::{Error, Result, at, fail};

/// The sheet of C++ from which the others have their size, names and anchors.
const MODEL: &str = "legacy-yy-block-angles";
const ANGLES: usize = 24;
/// Size of a frame.
const COLUMNS: usize = 13;
const ROWS: usize = 10;

const KEY: Rgb = [255, 255, 85];
const BLACK: Rgb = [0; 3];
const DARK: Rgb = [85; 3];
const GRAY: Rgb = [170; 3];
const WHITE: Rgb = [255; 3];

const LOWER_HALF: u32 = 220;
const LEFT_HALF: u32 = 221;
const RIGHT_HALF: u32 = 222;
const UPPER_HALF: u32 = 223;

/// Compares the files of all structures in the folder `assets` with their boxes, and writes those
/// that show something else if `is_writing`. Returns the names of these.
pub fn update(assets: &Path, is_writing: bool) -> Result<Vec<String>> {
    let sheet_path = |name: &str| assets.join("sprites").join(format!("{name}.xp"));
    let model = Sheet::read(&sheet_path(MODEL)).map_err(|error| Error(error.to_string()))?;
    let mut outdated = Vec::new();
    for structure in STRUCTURES.iter() {
        if structure.drawing.is_none() {
            continue;
        }
        let path = sheet_path(structure.item.sprite);
        let sheet = sheet(structure, &model)?;
        // Another program may have packed the same cells into other bytes.
        if !Sheet::read(&path).is_ok_and(|old| old == sheet) {
            outdated.push(path.display().to_string());
            if is_writing {
                std::fs::write(&path, sheet.to_bytes()).map_err(at(&path))?;
            }
        }

        let name = format!("{}.akm", structure.block().mesh);
        let path = assets.join("meshes").join(name);
        let faces = faces(structure);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        if !shows(&old, &faces) {
            outdated.push(path.display().to_string());
            if is_writing {
                std::fs::write(&path, mesh(&merged(faces))).map_err(at(&path))?;
            }
        }
    }
    Ok(outdated)
}

/// A rectangle on the surface of a structure.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Face {
    /// The axis that it looks along, and whether towards higher numbers.
    axis: usize,
    is_up: bool,
    level: f32,
    /// Lowest and highest corner along the two axes after `axis`.
    low: [f32; 2],
    high: [f32; 2],
    shade: u8,
}

impl Face {
    /// Counterclockwise from outside.
    fn corners(&self) -> [[f32; 3]; 4] {
        let ([u0, v0], [u1, v1]) = (self.low, self.high);
        let mut corners = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        if !self.is_up {
            corners.reverse();
        }
        corners.map(|[u, v]| {
            let mut corner = [0.0; 3];
            corner[self.axis] = self.level;
            corner[(self.axis + 1) % 3] = u;
            corner[(self.axis + 2) % 3] = v;
            corner
        })
    }

    /// The whole of this and a face right after it along one of its axes.
    fn joined(&self, next: &Face, along: usize) -> Option<Face> {
        let across = 1 - along;
        let is_beside = (self.axis, self.is_up, self.level, self.shade)
            == (next.axis, next.is_up, next.level, next.shade)
            && self.high[along] == next.low[along]
            && self.low[across] == next.low[across]
            && self.high[across] == next.high[across];
        is_beside.then_some(Face {
            high: next.high,
            ..*self
        })
    }
}

/// The surface of all boxes together, cut wherever a box begins or ends.
fn faces(structure: &Structure) -> Vec<Face> {
    let parts = structure.block().parts;
    let dark_sides = structure.drawing.iter().flat_map(|d| &d.dark_sides);
    let dark_sides: Vec<_> = dark_sides.map(|&side| looks(side)).collect();
    let cuts = [0, 1, 2].map(|axis| {
        let mut cuts: Vec<f32> = parts.iter().flatten().map(|corner| corner[axis]).collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        cuts
    });
    let is_solid = |point: [f32; 3]| {
        let is_inside =
            |[low, high]: &Part| (0..3).all(|i| low[i] < point[i] && point[i] < high[i]);
        parts.iter().any(is_inside)
    };
    let middle = |pair: &[f32]| (pair[0] + pair[1]) / 2.0;
    let mut faces = Vec::new();
    for axis in 0..3 {
        let [along, across] = [&cuts[(axis + 1) % 3], &cuts[(axis + 2) % 3]];
        for (index, &level) in cuts[axis].iter().enumerate() {
            for v in across.windows(2) {
                for u in along.windows(2) {
                    let is_solid_at = |first: usize| {
                        let pair = cuts[axis].get(first..first + 2);
                        pair.is_some_and(|pair| {
                            let mut point = [0.0; 3];
                            point[axis] = middle(pair);
                            point[(axis + 1) % 3] = middle(u);
                            point[(axis + 2) % 3] = middle(v);
                            is_solid(point)
                        })
                    };
                    let is_solid_below = index > 0 && is_solid_at(index - 1);
                    if is_solid_below == is_solid_at(index) {
                        continue;
                    }
                    let is_dark = dark_sides.contains(&(axis, is_solid_below));
                    faces.push(Face {
                        axis,
                        is_up: is_solid_below,
                        level,
                        low: [u[0], v[0]],
                        high: [u[1], v[1]],
                        shade: if is_dark { DARK[0] } else { GRAY[0] },
                    });
                }
            }
        }
    }
    faces
}

/// The axis along which a side looks, and whether towards higher numbers.
fn looks(side: Side) -> (usize, bool) {
    match side {
        Side::East => (0, true),
        Side::West => (0, false),
        Side::North => (1, true),
        Side::South => (1, false),
    }
}

/// Fewer and larger rectangles with the same surface.
fn merged(mut faces: Vec<Face>) -> Vec<Face> {
    for along in [0, 1] {
        let mut whole: Vec<Face> = Vec::new();
        for face in faces {
            let joined = whole.iter_mut().find_map(|other| {
                let joined = other.joined(&face, along)?;
                Some((other, joined))
            });
            match joined {
                Some((other, joined)) => *other = joined,
                None => whole.push(face),
            }
        }
        faces = whole;
    }
    faces
}

/// The text of an `.akm` file.
fn mesh(faces: &[Face]) -> String {
    let mut vertices: Vec<([f32; 3], u8)> = Vec::new();
    let mut triangles = String::new();
    for face in faces {
        let [a, b, c, d] = face.corners().map(|corner| {
            let vertex = (corner, face.shade);
            let known = vertices.iter().position(|other| *other == vertex);
            known.unwrap_or_else(|| {
                vertices.push(vertex);
                vertices.len() - 1
            })
        });
        let _ = write!(triangles, "3 {a} {b} {c}\n3 {a} {c} {d}\n");
    }
    let mut text = format!("ply\nformat ascii 1.0\nelement vertex {}\n", vertices.len());
    for name in ["x", "y", "z"] {
        let _ = writeln!(text, "property float {name}");
    }
    for name in ["red", "green", "blue", "alpha"] {
        let _ = writeln!(text, "property uchar {name}");
    }
    let count = 2 * faces.len();
    let _ = write!(
        text,
        "element face {count}\nproperty list uchar uint vertex_indices\nend_header\n"
    );
    for ([x, y, z], shade) in vertices {
        let _ = writeln!(text, "{x} {y} {z} {shade} {shade} {shade} 0");
    }
    text + &triangles
}

type Triangle = [([f32; 3], u8); 3];

/// The triangles of a mesh as [`mesh`] writes them.
fn triangles(text: &str) -> Option<Vec<Triangle>> {
    let (head, body) = text.split_once("end_header")?;
    let count = |name: &str| {
        let line = head.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().parse::<usize>().ok()
    };
    let rows: Option<Vec<Vec<f32>>> = body
        .lines()
        .skip(1)
        .map(|line| line.split_whitespace().map(|n| n.parse().ok()).collect())
        .collect();
    let rows = rows?;
    let (vertices, faces) = rows.split_at_checked(count("element vertex ")?)?;
    if faces.len() != count("element face ")? {
        return None;
    }
    let vertex = |index: f32| match vertices.get(index as usize)?[..] {
        [x, y, z, red, green, blue, 0.0] if red == green && red == blue => {
            Some(([x, y, z], red as u8))
        }
        _ => None,
    };
    let triangle = |row: &Vec<f32>| match row[..] {
        [3.0, a, b, c] => Some([vertex(a)?, vertex(b)?, vertex(c)?]),
        _ => None,
    };
    faces.iter().map(triangle).collect()
}

/// Whether a mesh has the surface that `faces` make, with the same shades, and nothing else. How it
/// is cut into triangles does not matter.
fn shows(mesh: &str, faces: &[Face]) -> bool {
    let Some(triangles) = triangles(mesh) else {
        return false;
    };
    // Twice the area of a triangle that looks along an axis, less than 0 if it looks down.
    let area = |triangle: &Triangle, axis: usize| {
        let [a, b, c] =
            triangle.map(|(corner, _)| [corner[(axis + 1) % 3], corner[(axis + 2) % 3]]);
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let covers = |triangle: &Triangle, face: &Face| {
        let fits = |(corner, shade): &([f32; 3], u8)| {
            corner[face.axis] == face.level && *shade == face.shade
        };
        let whole = area(triangle, face.axis);
        if !triangle.iter().all(fits) || (whole > 0.0) != face.is_up {
            return false;
        }
        // Beside the diagonals.
        let mut inside = [0.0; 3];
        inside[face.axis] = face.level;
        for (i, part) in [0.41, 0.37].into_iter().enumerate() {
            inside[(face.axis + 1 + i) % 3] = face.low[i] + part * (face.high[i] - face.low[i]);
        }
        (0..3).all(|i| {
            let mut other = *triangle;
            other[i].0 = inside;
            area(&other, face.axis) * whole > 0.0
        })
    };
    let is_covered_once = |face: &Face| triangles.iter().filter(|t| covers(t, face)).count() == 1;
    let drawn: f32 = triangles
        .iter()
        .map(|t| (0..3).map(|axis| area(t, axis).abs()).sum::<f32>() / 2.0)
        .sum();
    let size = |face: &Face| (face.high[0] - face.low[0]) * (face.high[1] - face.low[1]);
    let expected: f32 = faces.iter().map(size).sum();
    faces.iter().all(is_covered_once) && (drawn - expected).abs() < 1e-3 * expected
}

/// A box in cells and rows.
type Shape = [[f64; 3]; 2];

/// The surface in the middle of a cell: its axis, whether it looks towards higher numbers, and
/// where it is, in thousandths.
type Surface = (usize, bool, i64);

/// How many rows something moves up that is one cell further away.
const DEPTH: f64 = 0.42;

/// The sheet of a structure: all angles from top to bottom, with the reflection on the right.
fn sheet(structure: &Structure, model: &Sheet) -> Result<Sheet> {
    let slug = structure.item.slug;
    let Some(drawing) = &structure.drawing else {
        fail!("{slug} has no drawing");
    };
    let [names, heights, ..] = &model.layers[..] else {
        fail!("{MODEL} has too few layers");
    };
    let (width, height) = (2 * COLUMNS, ANGLES * ROWS);
    if (names.width, names.height) != (width, height) {
        fail!("{MODEL} has another size");
    }
    let block = structure.block();
    let up = |part: f32| {
        let raw = f64::from(part) * f64::from(block.height);
        let drawn = drawing.drawn_heights.iter().find(|[from, _]| *from == raw);
        drawn.map_or(raw, |[_, to]| *to) / f64::from(block.height) * drawing.rows
    };
    let shapes: Vec<Shape> = block
        .parts
        .iter()
        .map(|corners| {
            corners.map(|[x, y, z]| {
                let [x, y] = [x, y].map(|v| f64::from(v) * drawing.half_width);
                [x, y, up(z)]
            })
        })
        .collect();
    let reflections: Vec<Shape> = shapes
        .iter()
        .map(|&[low, high]| [[low[0], low[1], -high[2]], [high[0], high[1], -low[2]]])
        .collect();

    let mut picture = Layer::new(width, height, Cell::EMPTY);
    for angle in 0..ANGLES {
        let turn =
            drawing.first_angle.to_radians() + angle as f64 * std::f64::consts::TAU / ANGLES as f64;
        for (shapes, is_reflection) in [(&shapes, false), (&reflections, true)] {
            let Some(cells) = frame(shapes, turn, is_reflection) else {
                fail!("{slug} does not fit into its frame at angle {angle}");
            };
            for (index, cell) in cells.into_iter().enumerate() {
                let x = index % COLUMNS + usize::from(is_reflection) * COLUMNS;
                picture.set(x, angle * ROWS + index / COLUMNS, cell);
            }
        }
    }
    Ok(Sheet {
        version: model.version,
        layers: vec![names.clone(), heights.clone(), picture],
    })
}

/// One frame, row by row. `None` if something reaches beyond it.
fn frame(shapes: &[Shape], turn: f64, is_reflection: bool) -> Option<Vec<Cell>> {
    let (sin, cos) = turn.sin_cos();
    let mut rows = [f64::INFINITY, f64::NEG_INFINITY];
    let mut half_width = 0.0f64;
    for [low, high] in shapes {
        for x in [low[0], high[0]] {
            for y in [low[1], high[1]] {
                half_width = half_width.max((cos * x - sin * y).abs());
                for z in [low[2], high[2]] {
                    let row = (sin * x + cos * y) * DEPTH + z;
                    rows = [rows[0].min(row), rows[1].max(row)];
                }
            }
        }
    }
    let (columns, count) = (COLUMNS as f64, ROWS as f64);
    if 2.0 * half_width > columns || rows[1] - rows[0] > count {
        return None;
    }
    let lowest = rows[0] - (count - (rows[1] - rows[0])) / 2.0;

    let mut surfaces = [[None; COLUMNS]; ROWS];
    for (row, line) in surfaces.iter_mut().enumerate() {
        for (column, surface) in line.iter_mut().enumerate() {
            // What most of nine points show; the first one if there are several.
            let mut seen: Vec<(Option<Surface>, u32)> = Vec::new();
            for right in [0.15, 0.5, 0.85] {
                for up in [0.15, 0.5, 0.85] {
                    let x = column as f64 + right - columns / 2.0;
                    let y = lowest + (ROWS - 1 - row) as f64 + up;
                    let hit = trace(shapes, [sin, cos], x, y);
                    match seen.iter_mut().find(|(other, _)| *other == hit) {
                        Some((_, count)) => *count += 1,
                        None => seen.push((hit, 1)),
                    }
                }
            }
            let most = seen.iter().map(|(_, count)| *count).max()?;
            *surface = seen.iter().find(|(_, count)| *count == most)?.0;
        }
    }
    let at = |x: usize, y: usize| surfaces.get(y)?.get(x).copied().flatten();
    let cells = (0..ROWS).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
    Some(
        cells
            .map(|(x, y)| {
                let above = at(x, y.wrapping_sub(1));
                let left = at(x.wrapping_sub(1), y);
                match at(x, y) {
                    Some(surface) => draw(surface, [x, y], above, left, is_reflection),
                    None => outline([above, at(x, y + 1), left, at(x + 1, y)]),
                }
            })
            .collect(),
    )
}

/// The surface at a place on the picture. The camera looks north from above.
fn trace(shapes: &[Shape], [sin, cos]: [f64; 2], x: f64, y: f64) -> Option<Surface> {
    // In the axes of the structure: a point far below the view and where the view goes from there.
    let from = [cos * x, -sin * x, y];
    let towards = [sin, cos, -DEPTH];
    let mut nearest: Option<(f64, Surface)> = None;
    'shapes: for [low, high] in shapes {
        let (mut enter, mut leave) = (-1e9_f64, 1e9_f64);
        let mut axis = 0;
        for i in 0..3 {
            if towards[i].abs() < 1e-9 {
                if from[i] < low[i] || from[i] > high[i] {
                    continue 'shapes;
                }
                continue;
            }
            let ends = [low[i], high[i]].map(|v| (v - from[i]) / towards[i]);
            let [first, last] = [ends[0].min(ends[1]), ends[0].max(ends[1])];
            if first > enter {
                (enter, axis) = (first, i);
            }
            leave = leave.min(last);
        }
        if enter <= leave && nearest.is_none_or(|(distance, _)| enter < distance) {
            let is_up = towards[axis] <= 0.0;
            let level = if is_up { high[axis] } else { low[axis] };
            let surface = (axis, is_up, (level * 1000.0).round() as i64);
            nearest = Some((enter, surface));
        }
    }
    nearest.map(|(_, surface)| surface)
}

fn draw(
    (axis, is_up, level): Surface,
    [x, y]: [usize; 2],
    above: Option<Surface>,
    left: Option<Surface>,
    is_reflection: bool,
) -> Cell {
    let is_top = |surface: Option<Surface>| surface.is_some_and(|(axis, ..)| axis == 2);
    let cell = |glyph: char, fg, bg| Cell {
        glyph: glyph as u32,
        fg,
        bg,
    };
    if axis == 2 {
        return match (is_reflection, (x + 2 * y) % 5) {
            (true, _) => cell(' ', BLACK, BLACK),
            (false, 0) => cell('\'', DARK, GRAY),
            (false, _) => cell('`', WHITE, GRAY),
        };
    }
    let is_light = axis == 0 && is_up;
    let bg = if is_light { GRAY } else { DARK };
    if is_top(above) && !is_reflection {
        let fg = if is_light { WHITE } else { GRAY };
        return Cell {
            glyph: UPPER_HALF,
            fg,
            bg,
        };
    }
    if left.is_some_and(|other| other != (axis, is_up, level)) && !is_top(left) {
        return Cell {
            glyph: LEFT_HALF,
            fg: BLACK,
            bg,
        };
    }
    if axis == 0 && !is_light {
        cell('%', BLACK, bg)
    } else if (x + 2 * y).is_multiple_of(6) {
        cell(':', BLACK, bg)
    } else {
        cell(' ', BLACK, bg)
    }
}

/// What is drawn beside a structure, whose surfaces are above, below, left and right of the cell.
fn outline(beside: [Option<Surface>; 4]) -> Cell {
    let [above, below, left, right] = beside.map(|surface| surface.is_some());
    let glyph = match () {
        () if below => LOWER_HALF,
        () if above => UPPER_HALF,
        () if right => RIGHT_HALF,
        () if left => LEFT_HALF,
        () => 0,
    };
    Cell {
        glyph,
        fg: if glyph == 0 { WHITE } else { BLACK },
        bg: KEY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    /// Run the program `structures` if this fails.
    #[test]
    fn the_files_of_all_structures_show_their_boxes() {
        let outdated = update(&assets(), false).unwrap();
        assert!(outdated.is_empty(), "{outdated:#?}");
    }

    #[test]
    fn written_meshes_show_their_boxes_and_other_meshes_do_not() {
        for structure in STRUCTURES.iter() {
            let slug = structure.item.slug;
            let surface = faces(structure);
            let text = mesh(&merged(surface.clone()));
            assert!(shows(&text, &surface), "{slug}");
            for other in STRUCTURES.iter() {
                // C++ has two of the same shape.
                let is_same = other.block().parts == structure.block().parts;
                assert!(is_same || !shows(&text, &faces(other)), "{slug}");
            }
            let last = text.trim_end().rfind('\n').unwrap();
            assert!(!shows(&text[..last], &surface), "{slug} with a hole");
        }
    }
}
