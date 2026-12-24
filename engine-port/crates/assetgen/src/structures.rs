//! Draws the sheets and meshes of the structures of `crates/sim/structures.json` from their boxes,
//! which are also what is in the way, so that the three always agree.

use std::fmt::Write as _;
use std::path::Path;

use asciicker_sim::catalog::{Drawing, Material, Part, STRUCTURES, Side, Structure};
use asciicker_viewer::sheet::{Cell, Layer, Rgb, Sheet};

use crate::{Result, at, fail};

const ANGLES: usize = 24;
/// Width of a frame, as that of the block of C++.
const COLUMNS: usize = 13;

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
    let mut outdated = Vec::new();
    let mut update_sheet = |name: &str, structure: &Structure, drawing: &Drawing| -> Result<()> {
        let path = assets.join("sprites").join(format!("{name}.xp"));
        let sheet = sheet(structure, drawing)?;
        // Another program may have packed the same cells into other bytes.
        if !Sheet::read(&path).is_ok_and(|old| old == sheet) {
            outdated.push(path.display().to_string());
            if is_writing {
                std::fs::write(&path, sheet.to_bytes()).map_err(at(&path))?;
            }
        }
        Ok(())
    };
    for structure in STRUCTURES.iter() {
        if let Some(name) = &structure.proposed_sheet {
            update_sheet(name, structure, &Drawing::default())?;
        }
        if let Some(drawing) = &structure.drawing {
            update_sheet(structure.item.sprite, structure, drawing)?;
        }
    }
    for structure in STRUCTURES.iter().filter(|s| s.drawing.is_some()) {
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
    color: Rgb,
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
        let is_beside = (self.axis, self.is_up, self.level, self.color)
            == (next.axis, next.is_up, next.level, next.color)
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
    let drawing = structure.drawing.clone().unwrap_or_default();
    let dark_sides: Vec<_> = drawing.dark_sides.into_iter().map(looks).collect();
    let light = paint(drawing.material, GRAY);
    let dark = light.map(|v| (f32::from(v) * drawing.dark_shade.unwrap_or(0.5)).round() as u8);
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
                        color: if is_dark { dark } else { light },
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
    let mut vertices: Vec<([f32; 3], Rgb)> = Vec::new();
    let mut triangles = String::new();
    for face in faces {
        let [a, b, c, d] = face.corners().map(|corner| {
            let vertex = (corner, face.color);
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
    for ([x, y, z], [red, green, blue]) in vertices {
        let _ = writeln!(text, "{x} {y} {z} {red} {green} {blue} 0");
    }
    text + &triangles
}

type Triangle = [([f32; 3], Rgb); 3];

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
        [x, y, z, red, green, blue, 0.0] => Some(([x, y, z], [red, green, blue].map(|v| v as u8))),
        _ => None,
    };
    let triangle = |row: &Vec<f32>| match row[..] {
        [3.0, a, b, c] => Some([vertex(a)?, vertex(b)?, vertex(c)?]),
        _ => None,
    };
    faces.iter().map(triangle).collect()
}

/// Whether a mesh has the surface that `faces` make, with the same colors, and nothing else. How it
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
        let fits = |(corner, color): &([f32; 3], Rgb)| {
            corner[face.axis] == face.level && *color == face.color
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

/// A part of the surface: its axis, whether it looks towards higher numbers, and
/// where it is, in thousandths.
type Surface = (usize, bool, i64);

/// What the upper and the lower half of a cell show.
type Halves = [Surface; 2];

/// Cells of a sheet for a world unit, the same for all structures. The largest that lets eight
/// units turned by 45 degrees fit into the columns. In the world a unit has 1.5 cells.
const SCALE: f64 = 1.05;
/// How many rows something moves up that is one cell further away. The game looks down by 30
/// degrees.
const DEPTH: f64 = 0.5;
/// Raw heights of a world unit.
const RAW: f64 = 16.0;
/// Degrees by which the first angle of a sheet is turned. The item strip and the inventory show
/// this one: a corner, as with the block of C++, and the low end of steps. The other angles are 15
/// degrees apart, so that straight views are among them.
const FIRST_ANGLE: f64 = 135.0;

/// The sheet of a structure: all angles from top to bottom, with the reflection on the right. The
/// frames are as high as the structure needs.
fn sheet(structure: &Structure, drawing: &Drawing) -> Result<Sheet> {
    let slug = structure.item.slug;
    let block = structure.block();
    let half_width = f64::from(block.half_width) * SCALE;
    let height = f64::from(block.height) / RAW * SCALE * 30f64.to_radians().cos();
    let scale = [half_width, half_width, height];
    let shapes: Vec<Shape> = block
        .parts
        .iter()
        .map(|corners| corners.map(|corner| [0, 1, 2].map(|i| f64::from(corner[i]) * scale[i])))
        .collect();
    let reflections: Vec<Shape> = shapes
        .iter()
        .map(|&[low, high]| [[low[0], low[1], -high[2]], [high[0], high[1], -low[2]]])
        .collect();

    let turn = |angle: usize| (FIRST_ANGLE + angle as f64 * 360.0 / ANGLES as f64).to_radians();
    let mut rows = 0;
    for angle in 0..ANGLES {
        let ([left, right], [low, high]) = extent(&shapes, turn(angle));
        if right - left > COLUMNS as f64 {
            fail!("{slug} is too wide for its sheet");
        }
        // With the line around it.
        rows = rows.max((high - low).ceil() as usize + 2);
    }

    let mut picture = Layer::new(2 * COLUMNS, ANGLES * rows, EMPTY);
    for angle in 0..ANGLES {
        for (shapes, is_reflection) in [(&shapes, false), (&reflections, true)] {
            let cells = frame(shapes, turn(angle), rows, is_reflection);
            for (index, cell) in cells.into_iter().enumerate() {
                let x = index % COLUMNS + usize::from(is_reflection) * COLUMNS;
                let cell = Cell {
                    fg: paint(drawing.material, cell.fg),
                    bg: paint(drawing.material, cell.bg),
                    ..cell
                };
                picture.set(x, angle * rows + index / COLUMNS, cell);
            }
        }
    }
    let [names, heights] = layout(rows);
    Ok(Sheet {
        version: -1,
        layers: vec![names, heights, picture],
    })
}

/// What a cell without anything looks like. The game would draw one with another glyph.
const EMPTY: Cell = Cell {
    glyph: ' ' as u32,
    fg: KEY,
    bg: KEY,
};

/// The two layers that say how a sheet is cut and how far each row is above the ground.
fn layout(rows: usize) -> [Layer; 2] {
    let digit =
        |n: usize| char::from_digit(n as u32, 36).map_or(0, |c| c.to_ascii_uppercase() as u32);
    let cell = |glyph, bg| Cell {
        glyph,
        fg: WHITE,
        bg,
    };
    let (width, height) = (2 * COLUMNS, ANGLES * rows);
    let mut names = Layer::new(width, height, Cell { glyph: 0, ..EMPTY });
    names.set(0, 0, cell(digit(ANGLES), KEY));
    names.set(1, 0, cell(digit(1), KEY));
    let mut heights = Layer::new(width, height, Cell::EMPTY);
    for y in 0..height {
        for x in 0..width {
            heights.set(x, y, cell(digit(rows - 1 - y % rows), BLACK));
        }
    }
    [names, heights]
}

/// The color of a material for a shade of gray.
fn paint(material: Material, gray: Rgb) -> Rgb {
    match (material, gray) {
        (Material::Wood, DARK) => [102, 51, 0],
        (Material::Wood, GRAY) => [153, 119, 51],
        (Material::Wood, WHITE) => [255, 204, 153],
        _ => gray,
    }
}

/// How far some boxes reach to both sides, and down and up.
fn extent(shapes: &[Shape], turn: f64) -> ([f64; 2], [f64; 2]) {
    let (sin, cos) = turn.sin_cos();
    let mut columns = [f64::INFINITY, f64::NEG_INFINITY];
    let mut rows = columns;
    for [low, high] in shapes {
        for x in [low[0], high[0]] {
            for y in [low[1], high[1]] {
                let column = cos * x - sin * y;
                columns = [columns[0].min(column), columns[1].max(column)];
                for z in [low[2], high[2]] {
                    let row = (sin * x + cos * y) * DEPTH + z;
                    rows = [rows[0].min(row), rows[1].max(row)];
                }
            }
        }
    }
    (columns, rows)
}

/// One frame, row by row.
fn frame(shapes: &[Shape], turn: f64, count: usize, is_reflection: bool) -> Vec<Cell> {
    let (sin, cos) = turn.sin_cos();
    let (_, [low, high]) = extent(shapes, turn);
    let lowest = low - (count as f64 - (high - low)) / 2.0;

    let mut cells = vec![[None; COLUMNS]; count];
    for (row, line) in cells.iter_mut().enumerate() {
        for (column, cell) in line.iter_mut().enumerate() {
            let look = |up: f64| {
                [0.15, 0.5, 0.85].map(|right| {
                    let x = column as f64 + right - COLUMNS as f64 / 2.0;
                    let y = lowest + (count - 1 - row) as f64 + up;
                    trace(shapes, [sin, cos], x, y)
                })
            };
            let upper = [look(0.875), look(0.625)].concat();
            let lower = [look(0.375), look(0.125)].concat();
            let seen = upper.iter().chain(&lower).flatten().count();
            if 2 * seen > upper.len() + lower.len() {
                let halves = [most(&upper), most(&lower)];
                // One of them may be empty, but not both.
                let any = halves[0].or(halves[1]);
                *cell = any.map(|any| halves.map(|half| half.unwrap_or(any)));
            }
        }
    }
    let places = (0..count).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
    // Without corners that end in a single cell.
    let whole = cells.clone();
    let is_empty = |x: usize, y: usize| {
        let line = whole.get(y);
        line.is_none_or(|line| line.get(x).is_none_or(Option::is_none))
    };
    for (x, y) in places.clone() {
        let is_alone = is_empty(x.wrapping_sub(1), y) && is_empty(x + 1, y);
        if is_alone && (is_empty(x, y.wrapping_sub(1)) || is_empty(x, y + 1)) {
            cells[y][x] = None;
        }
    }
    let at = |x: usize, y: usize| cells.get(y)?.get(x).copied().flatten();
    places
        .map(|(x, y)| {
            let above = at(x, y.wrapping_sub(1));
            let left = at(x.wrapping_sub(1), y);
            match at(x, y) {
                Some(halves) => draw(halves, [x, y], above, left, is_reflection),
                None => outline([above, at(x, y + 1), left, at(x + 1, y)]),
            }
        })
        .collect()
}

/// What most points show, without those that show nothing. The first one if there are several.
fn most(seen: &[Option<Surface>]) -> Option<Surface> {
    let count = |surface: &Surface| seen.iter().flatten().filter(|s| *s == surface).count();
    let surfaces = seen.iter().flatten().rev().copied();
    surfaces.max_by_key(|surface| count(surface))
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

fn shade((axis, is_up, _): Surface) -> Rgb {
    let is_light = axis == 2 || axis == 0 && is_up;
    if is_light { GRAY } else { DARK }
}

/// A cell of a structure from what its upper and its lower half show.
fn draw(
    [upper, lower]: Halves,
    [x, y]: [usize; 2],
    above: Option<Halves>,
    left: Option<Halves>,
    is_reflection: bool,
) -> Cell {
    let cell = |glyph: char, fg, bg| Cell {
        glyph: glyph as u32,
        fg,
        bg,
    };
    let is_top = |(axis, ..): Surface| axis == 2;
    let half = |fg| Cell {
        glyph: UPPER_HALF,
        fg,
        bg: shade(lower),
    };
    if is_reflection && is_top(lower) {
        return cell(' ', BLACK, BLACK);
    }
    if shade(upper) != shade(lower) {
        return half(shade(upper));
    }
    if is_top(lower) {
        return match (x + 2 * y) % 5 {
            0 => cell('\'', DARK, GRAY),
            _ => cell('`', WHITE, GRAY),
        };
    }
    let bg = shade(lower);
    let is_below_top = is_top(upper) || above.is_some_and(|[_, above]| is_top(above));
    if is_below_top && bg == GRAY && !is_reflection {
        // The edge between two light sides.
        return half(WHITE);
    }
    if left.is_some_and(|[_, other]| other != lower && !is_top(other)) {
        return Cell {
            glyph: LEFT_HALF,
            fg: BLACK,
            bg,
        };
    }
    let is_west = lower.0 == 0 && !lower.1;
    if is_west {
        cell('%', BLACK, bg)
    } else if (x + 2 * y).is_multiple_of(6) {
        cell(':', BLACK, bg)
    } else {
        cell(' ', BLACK, bg)
    }
}

/// What is drawn beside a structure, whose surfaces are above, below, left and right of the cell.
fn outline(beside: [Option<Halves>; 4]) -> Cell {
    let [above, below, left, right] = beside.map(|halves| halves.is_some());
    let glyph = match () {
        () if below => LOWER_HALF,
        () if above => UPPER_HALF,
        () if right => RIGHT_HALF,
        () if left => LEFT_HALF,
        () => return EMPTY,
    };
    Cell {
        glyph,
        fg: BLACK,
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

    /// Whatever else is drawn without ink covers the game below it in the item strip.
    #[test]
    fn empty_cells_are_blank_and_every_angle_is_drawn() {
        for structure in STRUCTURES.iter() {
            let slug = structure.item.slug;
            let sheet = sheet(structure, &Drawing::default()).unwrap();
            let picture = &sheet.layers[2];
            let rows = picture.height / ANGLES;
            for angle in 0..ANGLES {
                let frame = (0..rows).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
                let cells: Vec<Cell> = frame
                    .map(|(x, y)| picture.cell(x, angle * rows + y))
                    .collect();
                let is_empty = |cell: &&Cell| cell.bg == KEY && cell.fg != BLACK;
                assert!(cells.iter().filter(is_empty).all(|cell| *cell == EMPTY));
                assert!(cells.iter().any(|cell| cell.bg != KEY), "{slug} {angle}");
            }
        }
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
