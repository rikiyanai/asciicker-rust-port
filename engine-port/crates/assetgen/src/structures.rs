//! Draws the sheets and meshes of the structures of `crates/sim/structures.json` from their boxes,
//! which are also what is in the way, so that the three always agree.

use std::fmt::Write as _;
use std::path::Path;

use asciicker_sim::catalog::{Drawing, ItemStyle, Material, Part, STRUCTURES, Side, Structure};
use asciicker_viewer::sheet::{Cell, Layer, Rgb, Sheet};

use crate::{Result, at, fail};

const ANGLES: usize = 24;
/// Width of a frame, as that of the block of C++.
const COLUMNS: usize = 13;

const KEY: Rgb = [255, 255, 85];
const BLACK: Rgb = [0; 3];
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
    let all = || STRUCTURES.iter().flat_map(looks);
    for (structure, look, drawing) in all() {
        update_sheet(look.sprite, structure, &drawing)?;
    }
    for (structure, look, drawing) in all() {
        let path = assets
            .join("meshes")
            .join(format!("{}.akm", look.mesh.expect("blocks have a mesh")));
        let faces = surface(structure, &drawing);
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

/// All that has to be drawn of a structure: its files and how, the plain look first.
fn looks(structure: &'static Structure) -> Vec<(&'static Structure, ItemStyle, Drawing)> {
    let plain = [structure.drawing.clone()].into_iter();
    let others = structure.styles.iter();
    let drawings = plain.chain(others.map(|style| style.drawing(&structure.drawing)));
    let looks = structure.item.looks().zip(drawings);
    looks
        .map(|(look, drawing)| (structure, look, drawing))
        .collect()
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

/// What the mesh of a structure shows.
fn surface(structure: &Structure, drawing: &Drawing) -> Vec<Face> {
    let faces = faces(structure, drawing);
    if drawing.material != Material::Cheese {
        return faces;
    }
    let block = structure.block();
    let units = [
        block.half_width,
        block.half_width,
        block.height / RAW as f32,
    ];
    let whole = merged(faces);
    whole
        .iter()
        .flat_map(|face| with_holes(face, units))
        .collect()
}

/// A face cut into rectangles, some of which are darker: the holes of cheese. `units` is the size of
/// the space of the structure in world units, by axis.
fn with_holes(face: &Face, units: [f32; 3]) -> Vec<Face> {
    /// Width of a hole and from one to the next, in world units.
    const HOLE: f32 = 1.0;
    const STEP: f32 = 2.5;
    let scale = [1, 2].map(|i| units[(face.axis + i) % 3]);
    let size = [0, 1].map(|i| (face.high[i] - face.low[i]) * scale[i]);
    let count = size.map(|size| ((size - HOLE) / STEP).floor().max(0.0) as usize);
    // Where each hole begins and ends, from 0 to 1. Every second row is moved by a third of a step.
    let start = |i: usize, index: usize, shift: f32| {
        let step = size[i] / count[i] as f32;
        ((index as f32 + 0.3 + shift) * step) / size[i]
    };
    let mut holes = Vec::new();
    for v in 0..count[1] {
        for u in 0..count[0] {
            let at = [
                start(0, u, (v % 2) as f32 / 3.0),
                start(1, v, (u % 2) as f32 / 4.0),
            ];
            // The last of a row may reach over the edge.
            let end = [0, 1].map(|i| at[i] + HOLE / size[i]);
            if end.iter().all(|&end| end < 0.96) {
                holes.push([at, end]);
            }
        }
    }
    let cuts = [0, 1].map(|i| {
        let ends = holes.iter().flatten().map(|corner| corner[i]);
        let mut cuts: Vec<f32> = ends.chain([0.0, 1.0]).collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        cuts
    });
    let mut parts = Vec::new();
    for v in cuts[1].windows(2) {
        for u in cuts[0].windows(2) {
            let middle = [(u[0] + u[1]) / 2.0, (v[0] + v[1]) / 2.0];
            let is_in = |[low, high]: &[[f32; 2]; 2]| {
                (0..2).all(|i| low[i] < middle[i] && middle[i] < high[i])
            };
            let is_hole = holes.iter().any(is_in);
            let at = |part: [f32; 2]| {
                [0, 1].map(|i| match part[i] {
                    1.0 => face.high[i],
                    part => face.low[i] + part * (face.high[i] - face.low[i]),
                })
            };
            let color = match is_hole {
                true if face.axis == 2 => [221, 153, 0],
                true => [204, 85, 0],
                false => face.color,
            };
            parts.push(Face {
                low: at([u[0], v[0]]),
                high: at([u[1], v[1]]),
                color,
                ..*face
            });
        }
    }
    parts
}

/// The surface of all boxes together, cut wherever a box begins or ends.
fn faces(structure: &Structure, drawing: &Drawing) -> Vec<Face> {
    let parts = structure.block().parts;
    let dark_sides: Vec<_> = drawing.dark_sides.iter().copied().map(facing).collect();
    // The top and lit sides, and dark sides. Then those on the Moon: the top, the sides that look
    // east or west, and the others.
    let light = surface_color(drawing.material);
    let dark = light.map(|v| (f32::from(v) * drawing.dark_shade.unwrap_or(0.5)).round() as u8);
    let own_sides = moon_sides(drawing.material);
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
                    let color = match own_sides {
                        Some(sides) if axis < 2 => sides[axis],
                        None if is_dark => dark,
                        _ => light,
                    };
                    faces.push(Face {
                        axis,
                        is_up: is_solid_below,
                        level,
                        low: [u[0], v[0]],
                        high: [u[1], v[1]],
                        color,
                    });
                }
            }
        }
    }
    faces
}

/// The axis along which a side looks, and whether towards higher numbers.
fn facing(side: Side) -> (usize, bool) {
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

/// What a cell shows: one surface, two halves of which one can be empty, or nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    Whole(Surface),
    /// Upper and lower half.
    Stacked([Option<Surface>; 2]),
    /// Left and right half.
    Beside([Option<Surface>; 2]),
    Empty,
}

/// Cells of a sheet for a world unit, the same for all structures: straight views then begin and end
/// at whole or half cells, and eight units turned by 45 degrees fit into the columns. In the world a
/// unit has 1.5 cells.
const SCALE: f64 = 1.0;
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
    let place = |corner: [f32; 3]| {
        let [x, y, z] = corner.map(f64::from);
        // Edges between half rows would get crumbs.
        let row = (z * height * 2.0).round() / 2.0;
        [x * half_width, y * half_width, row]
    };
    let shapes: Vec<Shape> = block.parts.iter().map(|part| part.map(place)).collect();
    let reflections: Vec<Shape> = shapes
        .iter()
        .map(|&[low, high]| [[low[0], low[1], -high[2]], [high[0], high[1], -low[2]]])
        .collect();

    let turn = |angle: usize| (FIRST_ANGLE + angle as f64 * 360.0 / ANGLES as f64).to_radians();
    // Where the front of the straight view begins, so that it fills whole rows.
    let shift = extent(&shapes, 0.0).1[0].abs().fract();
    // Rows below and above the middle of the ground, which stays in its place when the view turns.
    let [mut below, mut above] = [0.0_f64; 2];
    for angle in 0..ANGLES {
        let ([left, right], [low, high]) = extent(&shapes, turn(angle));
        if right - left > COLUMNS as f64 {
            fail!("{slug} is too wide for its sheet");
        }
        below = below.max(-low);
        above = above.max(high + shift);
    }
    // With an empty row on both ends.
    let [below, above] = [below, above].map(|rows| rows.ceil() as usize + 1);
    let rows = below + above;

    let ink = Ink::new(drawing.material);
    let mut picture = Layer::new(2 * COLUMNS, ANGLES * rows, EMPTY);
    for angle in 0..ANGLES {
        // The reflection hangs from the ground.
        for (shapes, origin, is_reflection) in
            [(&shapes, below, false), (&reflections, above, true)]
        {
            let cells = frame(
                shapes,
                turn(angle),
                ([origin, rows], shift),
                &ink,
                is_reflection,
            );
            for (index, cell) in cells.into_iter().enumerate() {
                let x = index % COLUMNS + usize::from(is_reflection) * COLUMNS;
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

/// The color of the meshes, which the light of the world shades.
fn surface_color(material: Material) -> Rgb {
    match material {
        Material::Stone => [170; 3],
        Material::Wood => [153, 119, 51],
        Material::Cheese => [255, 255, 102],
        Material::Rind => [255, 204, 51],
    }
}

/// The sides of meshes on the Moon that look along each axis. They are as orange as they are because
/// yellow in the shade is the color of the sand there.
fn moon_sides(material: Material) -> Option<[Rgb; 2]> {
    match material {
        Material::Cheese => Some([[255, 170, 0], [255, 136, 0]]),
        Material::Rind => Some([[204, 102, 0], [153, 68, 0]]),
        Material::Stone | Material::Wood => None,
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

/// Points across and down a cell where the surface is looked up. Even, so that halves are fair.
const POINTS: usize = 6;

/// One frame, row by row.
fn frame(
    shapes: &[Shape],
    turn: f64,
    ([origin, count], shift): ([usize; 2], f64),
    ink: &Ink,
    is_reflection: bool,
) -> Vec<Cell> {
    let (sin, cos) = turn.sin_cos();
    let places = (0..count).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
    let looks: Vec<Look> = places
        .clone()
        .map(|(column, row)| {
            let part = |i: usize| (i as f64 + 0.5) / POINTS as f64;
            let seen: [[Option<Surface>; POINTS]; POINTS] = std::array::from_fn(|down| {
                std::array::from_fn(|right| {
                    let x = column as f64 + part(right) - COLUMNS as f64 / 2.0;
                    let y = (count - row) as f64 - origin as f64 - shift - part(down);
                    trace(shapes, [sin, cos], x, y)
                })
            });
            fit(&seen, ink)
        })
        .collect();
    places
        .map(|(x, y)| ink.cell(looks[y * COLUMNS + x], [x, y], is_reflection))
        .collect()
}

/// The look that differs least from the points of a cell. Of equal ones the simplest.
fn fit(seen: &[[Option<Surface>; POINTS]; POINTS], ink: &Ink) -> Look {
    let half = |is_in: &dyn Fn(usize, usize) -> bool| -> Vec<Option<Surface>> {
        let points = (0..POINTS).flat_map(|y| (0..POINTS).map(move |x| (x, y)));
        points
            .filter(|&(x, y)| is_in(x, y))
            .map(|(x, y)| seen[y][x])
            .collect()
    };
    // What most points show, and how many show another color.
    let most = |points: &[Option<Surface>]| {
        let color = |point: &Option<Surface>| point.map(|surface| ink.tone(surface));
        let alike = |a: &Option<Surface>| points.iter().filter(|b| color(b) == color(a)).count();
        let best = points.iter().rev().max_by_key(|point| alike(point));
        best.map_or((None, 0), |best| (*best, points.len() - alike(best)))
    };
    let middle = POINTS / 2;
    let (whole, whole_error) = most(&half(&|_, _| true));
    let [upper, lower] = [
        most(&half(&|_, y| y < middle)),
        most(&half(&|_, y| y >= middle)),
    ];
    let [left, right] = [
        most(&half(&|x, _| x < middle)),
        most(&half(&|x, _| x >= middle)),
    ];
    let stacked = upper.1 + lower.1;
    let beside = left.1 + right.1;
    // A half has to be worth it, or edges get crumbs.
    let least = POINTS * POINTS / 9;
    if whole_error <= stacked.min(beside) + least {
        whole.map_or(Look::Empty, Look::Whole)
    } else if stacked <= beside {
        Look::Stacked([upper.0, lower.0])
    } else {
        Look::Beside([left.0, right.0])
    }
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

/// The colors of a sheet. All are of the 216 that the game shows, and none is the key.
struct Ink {
    material: Material,
    /// The top, the sides that look east or west, and those that look north or south. Two sides that
    /// meet at a corner always differ, so shapes need no black lines.
    tones: [Rgb; 3],
    /// Joints, grain and holes on each of them.
    marks: [Rgb; 3],
    /// What a reflection shows from below.
    under: Rgb,
}

impl Ink {
    fn new(material: Material) -> Self {
        let (tones, marks, under) = match material {
            Material::Stone => (
                [[204; 3], [153; 3], [102; 3]],
                [[153; 3], [102; 3], [51; 3]],
                [51; 3],
            ),
            Material::Wood => (
                [[153, 102, 51], [102, 51, 0], [51, 0, 0]],
                [[102, 51, 0], [153, 102, 51], [102, 51, 0]],
                [51, 0, 0],
            ),
            Material::Cheese => (
                [[255, 255, 102], [255, 204, 0], [255, 153, 0]],
                [[204, 153, 0], [204, 102, 0], [204, 51, 0]],
                [102, 51, 0],
            ),
            Material::Rind => (
                [[255, 204, 51], [204, 102, 0], [153, 51, 0]],
                [[204, 102, 0], [255, 204, 51], [204, 102, 0]],
                [102, 51, 0],
            ),
        };
        Self {
            material,
            tones,
            marks,
            under,
        }
    }

    fn side((axis, ..): Surface) -> usize {
        [1, 2, 0][axis]
    }

    fn tone(&self, surface: Surface) -> Rgb {
        self.tones[Self::side(surface)]
    }

    fn cell(&self, look: Look, place: [usize; 2], is_reflection: bool) -> Cell {
        let color = |surface: Option<Surface>| match surface {
            Some((2, ..)) if is_reflection => self.under,
            Some(surface) => self.tone(surface),
            None => KEY,
        };
        let halves = |[first, second]: [Option<Surface>; 2], glyphs: [u32; 2]| match first {
            Some(_) => Cell {
                glyph: glyphs[0],
                fg: color(first),
                bg: color(second),
            },
            None => Cell {
                glyph: glyphs[1],
                fg: color(second),
                bg: KEY,
            },
        };
        match look {
            Look::Empty => EMPTY,
            Look::Stacked(both) => halves(both, [UPPER_HALF, LOWER_HALF]),
            Look::Beside(both) => halves(both, [LEFT_HALF, RIGHT_HALF]),
            Look::Whole(surface) if is_reflection => {
                let color = color(Some(surface));
                Cell {
                    glyph: ' ' as u32,
                    fg: color,
                    bg: color,
                }
            }
            Look::Whole(surface) => {
                let glyph = self.texture(Self::side(surface), place);
                let bg = self.tone(surface);
                let mark = self.marks[Self::side(surface)];
                Cell {
                    glyph: glyph as u32,
                    fg: if glyph == ' ' { bg } else { mark },
                    bg,
                }
            }
        }
    }

    /// A few marks that tell materials apart, also without color.
    fn texture(&self, side: usize, [x, y]: [usize; 2]) -> char {
        match (self.material, side) {
            (Material::Stone, 0) if (x + 2 * y) % 5 == 0 => '.',
            // Courses of large stones.
            (Material::Stone, 1 | 2) if y % 2 == 1 => '_',
            (Material::Stone, 1 | 2) if (x + y) % 4 == 0 => '\u{b3}',
            (Material::Wood | Material::Rind, 0) => '-',
            (Material::Cheese, _) => match (3 * x + 5 * y) % 11 {
                0 => 'O',
                4 => 'o',
                7 => '.',
                _ => ' ',
            },
            _ => ' ',
        }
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

    /// The item strip shows the game in the empty half of a half block. Whatever else is drawn on
    /// nothing covers a whole cell of it.
    #[test]
    fn empty_cells_are_blank_and_every_angle_is_drawn() {
        for (structure, look, drawing) in STRUCTURES.iter().flat_map(looks) {
            let slug = look.sprite;
            let sheet = sheet(structure, &drawing).unwrap();
            let picture = &sheet.layers[2];
            let rows = picture.height / ANGLES;
            for angle in 0..ANGLES {
                let frame = (0..rows).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
                let cells: Vec<Cell> = frame
                    .map(|(x, y)| picture.cell(x, angle * rows + y))
                    .collect();
                let is_half = |cell: &Cell| {
                    let halves = [LOWER_HALF, LEFT_HALF, RIGHT_HALF, UPPER_HALF];
                    halves.contains(&cell.glyph) && cell.fg != KEY
                };
                let mut on_nothing = cells.iter().filter(|cell| cell.bg == KEY);
                assert!(
                    on_nothing.all(|cell| *cell == EMPTY || is_half(cell)),
                    "{slug} {angle}"
                );
                assert!(cells.iter().any(|cell| cell.bg != KEY), "{slug} {angle}");
            }
        }
    }

    #[test]
    fn written_meshes_show_their_boxes_and_other_meshes_do_not() {
        let all: Vec<_> = STRUCTURES.iter().flat_map(looks).collect();
        for (structure, look, drawing) in &all {
            let slug = look.mesh.unwrap();
            let surface = surface(structure, drawing);
            let text = mesh(&merged(surface.clone()));
            assert!(shows(&text, &surface), "{slug}");
            for (other, other_look, drawing) in &all {
                // C++ has two of the same shape.
                let is_same = other_look.mesh == look.mesh;
                assert!(
                    is_same || !shows(&text, &super::surface(other, drawing)),
                    "{slug}"
                );
            }
            let last = text.trim_end().rfind('\n').unwrap();
            assert!(!shows(&text[..last], &surface), "{slug} with a hole");
        }
    }
}
