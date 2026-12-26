//! Draws creatures as lines of characters, one for each cell of the screen. Ported from
//! `BugCellDrawing.gd` of the Y92 repository.
//!
//! Spiders are drawn as in `spiderFigures` of its `WebCellPaint.js`.
//!
//! Each cell has one glyph of code page 437, one ink and one paper, or the paper of the world
//! behind it. The pose is solved in the world and drawn anew with the camera of the frame.

use std::collections::BTreeMap;
use std::ops::Range;

use asciicker_sim::creatures::{BodyPlan, Color, Creature};
use asciicker_sim::movement::HEIGHT_SCALE;
use bevy::prelude::{Vec2, Vec3};

use crate::actors::rig::{Pose, side_of, to_world};
use crate::asset_loader::constants::{HEIGHT_CELLS, SPRITE_MASK_FULL, SPRITE_TRANSPARENT_INDEX};
use crate::render::camera::{COS30, GameCamera};
use crate::render::glyph_coverage::average_glyph;
use crate::render::quantize::rgb2pal;
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sprite_atlas::{SheetLayout, SpriteAtlas};
use crate::render::sprite_blit::{Canvas, SPRITE_CELL_HEIGHT, blit_cell};
use crate::render::types::AnsiCell;

/// A stroke has to be this long in a cell to earn a character.
const SHORTEST: f32 = 0.3;
/// Of nine points in a cell, to give it to the body.
const COVERED: usize = 4;
/// Cells around the screen that are worked out too: the glyph of a cell depends on its neighbors,
/// and lines at its upper edge go into the cell above.
const MARGIN: i32 = 2;
/// Raw height by which it wins against the ground that it stands on.
const CLEARANCE: f32 = 16.0;
/// Ink on brighter paper of the world is dark, by linear luminance.
const BRIGHT: f32 = 0.3;
/// What dark ink keeps of its color.
const DARK: f32 = 0.2;
/// What reflections keep of their color.
const IN_WATER: f32 = 255.0 / 400.0;
const MIDDLE_DOT: u8 = 250;
const UPRIGHT: u8 = 179;
/// A line at the upper edge of the cell, which code page 437 does not have. It becomes a line at
/// the lower edge of the cell above.
const OVERLINE: u8 = 0;

type Place = [i32; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ink {
    Shell,
    Mark,
    Leg,
    FarLeg,
    Head,
    Horn,
    Eye,
    /// Of one that nobody has beaten.
    WildEye,
    Feeler,
}

impl Ink {
    fn color(self, creature: &Creature) -> Color {
        let inks = &creature.figure.inks;
        match self {
            Self::Shell => inks.shell,
            Self::Mark => inks.mark,
            Self::Leg => inks.leg,
            Self::FarLeg => inks.far_leg,
            Self::Head => inks.head,
            Self::Horn => inks.horn,
            Self::Eye => inks.eye,
            Self::WildEye => creature.wild.as_ref().map_or(inks.eye, |wild| wild.eye),
            Self::Feeler => inks.feeler,
        }
    }

    /// The paper of a part whose outline has this ink.
    fn paper(self, creature: &Creature) -> Color {
        let papers = &creature.figure.papers;
        match self {
            Self::Mark => papers.mark,
            Self::Head => papers.head,
            Self::Horn => papers.horn,
            _ => papers.shell,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    glyph: u8,
    ink: Ink,
    /// Without it one sees the world behind.
    paper: Option<Ink>,
    /// Raw height of what is seen there.
    height: f32,
    part: usize,
}

/// A creature on the screen.
pub struct ProjectedFigure<'a> {
    creature: &'a Creature,
    /// By column and row, counted from the top.
    cells: BTreeMap<Place, Cell>,
    rows: i32,
    water: Option<f32>,
    /// On a sphere, what all of its cells have in place of a height.
    sphere_height: Option<f32>,
    /// Along the view direction, for the drawing order.
    pub dist: f32,
}

impl<'a> ProjectedFigure<'a> {
    /// `size` is that of the picture in cells, and only what is inside is worked out: close to the
    /// plane of the eye a creature would have millions of cells. For a reflection `camera` is the mirrored one
    /// and `mirror` is the water surface. `None` if it cannot be seen.
    pub fn new(
        pose: &'a Pose,
        camera: &GameCamera,
        size: [i32; 2],
        mirror: Option<f32>,
    ) -> Option<Self> {
        Self::with_margin(pose, camera, size, mirror, MARGIN)
    }

    fn with_margin(
        pose: &'a Pose,
        camera: &GameCamera,
        size: [i32; 2],
        mirror: Option<f32>,
        margin: i32,
    ) -> Option<Self> {
        let creature = pose.creature;
        let middle = to_world(&creature.figure, pose.segments[creature.figure.seat].pos);
        let (dist, sphere_height) = match &camera.sphere_view {
            Some(view) => {
                let place = view.project_sprite(middle)?;
                (place.dist, Some(place.height as f32))
            }
            None => (camera.view_distance(render_space(middle)), None),
        };
        let (sin, cos) = camera.yaw.to_radians().sin_cos();
        let toward = Vec3::new(sin, 0.0, cos);
        let down = if mirror.is_some() { 0.5 } else { -0.5 };
        let mut pen = Pen {
            pose,
            camera,
            size,
            margin,
            toward,
            to_viewer: toward * COS30 as f32 - Vec3::Y * down,
            is_mirrored: mirror.is_some(),
            cells: BTreeMap::new(),
        };
        pen.project(pose.segments[creature.figure.seat].pos)?;
        pen.draw();
        Some(Self {
            creature,
            cells: pen.cells,
            rows: size[1],
            water: mirror,
            sphere_height,
            dist,
        })
    }

    /// Draws what is not hidden and is on the right side of the water. Returns the samples it has
    /// covered, with their heights before.
    pub fn blit(&self, canvas: &mut Canvas, water: f32) -> Vec<(usize, f32)> {
        let mut covered = Vec::new();
        for (&[x, y], cell) in &self.cells {
            let at = [x, self.rows - 1 - y];
            if !canvas.contains(at) {
                continue;
            }
            let height = self.sphere_height.unwrap_or(cell.height + CLEARANCE);
            let height = match self.water {
                Some(water) => 2.0 * water - height,
                None => height,
            };
            let is_right_side = match self.water {
                Some(_) => height <= water,
                None => height >= water,
            };
            if !is_right_side {
                continue;
            }
            let index = canvas.index(at);
            let quadrants = canvas.quadrants(at);
            let heights = quadrants.map(|i| canvas.samples.samples[i].height);
            // A line without paper is not cut in halves, which would look like solid blocks.
            let height = match cell.paper {
                Some(_) => height,
                None if heights.iter().filter(|h| **h <= height).count() < 2 => continue,
                None => heights.into_iter().fold(height, f32::max),
            };
            let before = quadrants.map(|i| (i, canvas.samples.samples[i].height));
            let below = average_glyph(&canvas.cells[index], SPRITE_MASK_FULL);
            let src = self.cell(cell, below);
            let samples = &mut canvas.samples.samples;
            if blit_cell(&mut canvas.cells[index], &src, samples, quadrants, height) {
                canvas.drawn.push(index);
                covered.extend(before);
            }
        }
        covered
    }

    /// A cell over one that has the color `below` on average.
    fn cell(&self, cell: &Cell, below: u8) -> AnsiCell {
        let shade = if self.water.is_some() { IN_WATER } else { 1.0 };
        let color = |Color(rgb): Color, shade: f32| {
            rgb2pal(rgb.map(|value| (f32::from(value) * shade) as u8))
        };
        let is_bright = cell.paper.is_none() && luminance(below) > BRIGHT;
        let ink = if is_bright { shade * DARK } else { shade };
        AnsiCell {
            fg: color(cell.ink.color(self.creature), ink),
            bk: cell.paper.map_or(SPRITE_TRANSPARENT_INDEX, |paper| {
                color(paper.paper(self.creature), shade)
            }),
            gl: cell.glyph,
            spare: 0,
        }
    }

    /// The picture without a world, as a sprite.
    fn atlas(&self) -> SpriteAtlas {
        let bounds = |axis: usize| {
            let places = self.cells.keys().map(|place| place[axis]);
            let last = places.clone().max().unwrap_or(0);
            (places.min().unwrap_or(0), last)
        };
        let ((left, right), (top, bottom)) = (bounds(0), bounds(1));
        let empty = AnsiCell {
            fg: SPRITE_TRANSPARENT_INDEX,
            bk: SPRITE_TRANSPARENT_INDEX,
            gl: b' ',
            spare: 0,
        };
        let row = |y| (left..=right).map(move |x| [x, y]);
        let cells = (top..=bottom).rev().flat_map(row);
        let frame = cells.map(|place| {
            let cell = self.cells.get(&place);
            cell.map_or(empty, |cell| self.cell(cell, 0))
        });
        let frame_size = [right - left + 1, bottom - top + 1].map(|size| size as usize);
        let anchor = [frame_size[0] as i32, 0, 0];
        SpriteAtlas {
            layout: SheetLayout {
                has_reflection: false,
                angles: 1,
                anims: vec![1],
                frame_size,
                anchors: [anchor; 2],
            },
            frames: vec![frame.collect()],
        }
    }

    /// The glyphs alone, one line for each row.
    #[cfg(test)]
    fn text(&self) -> String {
        let atlas = self.atlas();
        let rows = atlas.frames[0].chunks(atlas.frame_size[0]).rev();
        let line = |row: &[AnsiCell]| {
            let text: String = row.iter().map(|cell| cell.gl as char).collect();
            let text = text.replace(MIDDLE_DOT as char, "·");
            text.replace(UPRIGHT as char, "│").trim_end().to_owned() + "\n"
        };
        rows.map(line).collect()
    }
}

/// The picture of the item that stands for a creature, seen from the side.
pub fn item_picture(pose: &Pose) -> Option<SpriteAtlas> {
    const SIZE: f32 = 200.0;
    let mut camera = GameCamera {
        pos: to_world(&pose.creature.figure, pose.segments[0].pos),
        yaw: 0.0,
        zoom: 0.5,
        ..GameCamera::default()
    };
    camera.update(f64::from(SIZE), f64::from(SIZE));
    let figure = ProjectedFigure::new(pose, &camera, [SIZE as i32 / 2; 2], None)?;
    Some(figure.atlas())
}

fn render_space([x, y, z]: [f32; 3]) -> [f64; 3] {
    let cells = HEIGHT_CELLS as f32;
    [x * cells, y * cells, z].map(f64::from)
}

/// Of a color of the palette, from 0 to 1.
fn luminance(color: u8) -> f32 {
    let [r, g, b] = XTERM_256_PALETTE[usize::from(color)].map(|value| {
        let value = f32::from(value) / 255.0;
        value.powf(2.2)
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The glyph that carries a stroke through one cell. `a` and `b` are where it enters and leaves,
/// from 0 to 1 with `y` down. `bow` tells on which side of a round shape it is, if on any.
fn stroke_glyph(a: Vec2, b: Vec2) -> u8 {
    let Vec2 { x: run, y: rise } = b - a;
    let (wide, tall) = (run.abs(), rise.abs());
    let middle = (a.y + b.y) * 0.5;
    if tall <= wide * 0.55 {
        // Nearly level: the height in the cell carries the slope.
        return match middle {
            _ if middle > 0.7 => b'_',
            _ if middle > 0.26 => b'-',
            _ => OVERLINE,
        };
    }
    if wide <= tall * 0.3 {
        return match tall < 0.45 {
            true if middle < 0.45 => b'\'',
            true => b'.',
            false => b'|',
        };
    }
    if tall < 0.45 && wide < 0.45 {
        return match middle {
            _ if middle < 0.4 => b'\'',
            _ if middle < 0.65 => b'-',
            _ => b'.',
        };
    }
    if run * rise < 0.0 { b'/' } else { b'\\' }
}

fn place(at: Vec2) -> Place {
    [at.x.floor() as i32, at.y.floor() as i32]
}

/// Draws a pose with the camera of a frame.
struct Pen<'a> {
    pose: &'a Pose,
    camera: &'a GameCamera,
    /// Columns and rows of the picture.
    size: [i32; 2],
    /// Cells around it that are worked out too.
    margin: i32,
    /// Level, to where the viewer is.
    toward: Vec3,
    to_viewer: Vec3,
    is_mirrored: bool,
    cells: BTreeMap<Place, Cell>,
}

impl Pen<'_> {
    fn draw(&mut self) {
        let pose = self.pose;
        match pose.creature.figure.body {
            BodyPlan::Beetle => self.beetle(),
            BodyPlan::Centipede => self.centipede(),
            BodyPlan::Spider => return self.spider(),
        }
        for is_near in [false, true] {
            for leg in &pose.legs {
                let body = pose.segments[leg.segment].pos;
                if ((leg.foot - body).dot(self.toward) > 0.12) == is_near {
                    let ink = if is_near { Ink::Leg } else { Ink::FarLeg };
                    self.stroke(&[leg.hip, leg.knee, leg.foot], ink, false);
                }
            }
        }
        self.outline();
        self.eyes();
    }

    /// Where a point of the figure is, in cells with `y` down.
    fn project(&self, point: Vec3) -> Option<Vec2> {
        let world = to_world(&self.pose.creature.figure, point);
        let [x, y] = self.camera.project_point(render_space(world))?;
        let at = Vec2::new((x - 2.0) * 0.5, self.size[1] as f32 - (y - 2.0) * 0.5);
        // Nothing can be drawn that far outside, and lines there would take long.
        (at.abs().max_element() < 4096.0).then_some(at)
    }

    /// The columns or rows that can matter.
    fn seen(&self, axis: usize) -> Range<i32> {
        -self.margin..self.size[axis] + self.margin
    }

    /// The part of a line that can matter, from 0 to 1; empty if there is none.
    fn seen_part(&self, from: Vec2, to: Vec2) -> Range<f32> {
        let mut part = 0.0..1.0;
        for axis in 0..2 {
            let (seen, way) = (self.seen(axis), to[axis] - from[axis]);
            let ends = [seen.start, seen.end].map(|end| end as f32 - from[axis]);
            if way == 0.0 {
                if ends[0] > 0.0 || ends[1] < 0.0 {
                    return 1.0..0.0;
                }
                continue;
            }
            let ends = ends.map(|end| end / way);
            part.start = ends[0].min(ends[1]).max(part.start);
            part.end = ends[0].max(ends[1]).min(part.end);
        }
        part
    }

    fn height(&self, point: Vec3) -> f32 {
        point.y * self.pose.creature.figure.size * HEIGHT_SCALE
    }

    fn is_open(&self, place: Place) -> bool {
        self.cells
            .get(&place)
            .is_none_or(|cell| cell.paper.is_none())
    }

    fn put(&mut self, place: Place, glyph: u8, ink: Ink, height: f32) {
        let cell = self.cells.entry(place).or_insert(Cell {
            glyph,
            ink,
            paper: None,
            height,
            part: usize::MAX,
        });
        (cell.glyph, cell.ink) = (glyph, ink);
        cell.height = cell.height.max(height);
    }

    /// A line at the upper edge of a cell, if there is room for it above.
    fn put_above(&mut self, [x, y]: Place, ink: Ink, height: f32) -> bool {
        let above = [x, y - 1];
        let is_free = !self.cells.contains_key(&above);
        if is_free {
            self.put(above, b'_', ink, height);
        }
        is_free
    }

    /// Cuts a line into cells. Returns the glyph and the raw height for each one it crosses.
    fn trace(&self, points: &[Vec3]) -> Vec<(Place, u8, f32)> {
        let mut out = Vec::new();
        // Place, where the line enters it, where it was last and how high.
        let mut open: Option<(Place, Vec2, Vec2, f32)> = None;
        let mut close = |open: &mut Option<(Place, Vec2, Vec2, f32)>| {
            let Some((place, enter, last, height)) = open.take() else {
                return;
            };
            // What only clips a corner says nothing. Its neighbors carry the line.
            if (last - enter).length() >= SHORTEST {
                let corner = Vec2::new(place[0] as f32, place[1] as f32);
                let glyph = stroke_glyph(enter - corner, last - corner);
                out.push((place, glyph, height));
            }
        };
        for pair in points.windows(2) {
            let (Some(from), Some(to)) = (self.project(pair[0]), self.project(pair[1])) else {
                close(&mut open);
                continue;
            };
            let heights = [pair[0], pair[1]].map(|point| self.height(point));
            let steps = (from.distance(to) * 8.0).ceil().max(1.0) as usize;
            let part = self.seen_part(from, to);
            // Nothing of a line outside belongs to the next one.
            if part.is_empty() || part.start > 0.0 {
                close(&mut open);
            }
            let first = (part.start * steps as f32).floor() as usize;
            let last = (part.end * steps as f32).ceil() as usize;
            for step in first..=last {
                let t = step as f32 / steps as f32;
                let at = from.lerp(to, t);
                let height = heights[0] + (heights[1] - heights[0]) * t;
                match &mut open {
                    Some((here, _, last, highest)) if *here == place(at) => {
                        *last = at;
                        *highest = highest.max(height);
                    }
                    _ => {
                        close(&mut open);
                        open = Some((place(at), at, at, height));
                    }
                }
            }
        }
        close(&mut open);
        out
    }

    /// A leg, a feeler or a horn. A solid one owns the paper of its cells, any other is seen only
    /// outside the body.
    fn stroke(&mut self, points: &[Vec3], ink: Ink, is_solid: bool) {
        for (place, glyph, height) in self.trace(points) {
            let glyph = match glyph {
                OVERLINE if is_solid => b'-',
                OVERLINE if !self.is_open(place) => continue,
                OVERLINE if self.put_above(place, ink, height) => continue,
                OVERLINE => b'\'',
                glyph => glyph,
            };
            if is_solid || self.is_open(place) {
                self.put(place, glyph, ink, height);
            }
            if is_solid && let Some(cell) = self.cells.get_mut(&place) {
                cell.paper = Some(ink);
            }
        }
    }

    fn mark(&mut self, point: Vec3, glyph: u8, ink: Ink) {
        let Some(at) = self.project(point) else {
            return;
        };
        if !self.is_open(place(at)) {
            self.put(place(at), glyph, ink, self.height(point));
        }
    }

    /// Gives the cells of an ellipsoid to the body. `axes` are its three radii.
    fn shell(&mut self, center: Vec3, axes: [Vec3; 3], ink: Ink, part: usize) -> Vec<Place> {
        let Some(c) = self.project(center) else {
            return Vec::new();
        };
        // The outline is x = M^(1/2) * unit circle with M = sum of a a^T.
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for axis in axes {
            let Some(end) = self.project(center + axis) else {
                return Vec::new();
            };
            let a = end - c;
            xx += a.x * a.x;
            xy += a.x * a.y;
            yy += a.y * a.y;
        }
        let l11 = xx.max(0.0001).sqrt();
        let l21 = xy / l11;
        let l22 = (yy - l21 * l21).max(0.0001).sqrt();
        let range = |axis: usize, reach: f32| {
            let seen = self.seen(axis);
            let [first, last] = [c[axis] - reach, c[axis] + reach].map(|end| end.floor() as i32);
            first.max(seen.start)..(last + 1).min(seen.end)
        };
        let mut mine = Vec::new();
        for y in range(1, yy.sqrt()) {
            for x in range(0, l11) {
                let is_inside = |n: &usize| {
                    let third = |n: usize| (n as f32 + 0.5) / 3.0;
                    let p = Vec2::new(x as f32 + third(n % 3), y as f32 + third(n / 3)) - c;
                    let u = p.x / l11;
                    let v = (p.y - l21 * u) / l22;
                    u * u + v * v <= 1.0
                };
                if (0..9).filter(is_inside).count() >= COVERED {
                    mine.push([x, y]);
                }
            }
        }
        if mine.is_empty() {
            mine.push(place(c));
        }
        let middle = self.height(center);
        for &at in &mine {
            // It stands upright in the middle, as sprites do.
            let above = (c.y - (at[1] as f32 + 0.5)) * SPRITE_CELL_HEIGHT;
            let height = middle + if self.is_mirrored { -above } else { above };
            let cell = Cell {
                glyph: b' ',
                ink,
                paper: Some(ink),
                height,
                part,
            };
            self.cells.insert(at, cell);
        }
        mine
    }

    /// A line over the visible side of an ellipsoid. The points are in its own space, in which it
    /// is a sphere of radius 1.
    fn shell_line(&mut self, center: Vec3, axes: [Vec3; 3], line: &[Vec3], over: &[Place]) {
        let seen = line.iter().filter_map(|u| {
            let parts = [axes[0] * u.x, axes[1] * u.y, axes[2] * u.z];
            let normal: Vec3 = parts
                .iter()
                .zip(axes)
                .map(|(part, axis)| *part / axis.length_squared())
                .sum();
            let point = center + parts[0] + parts[1] + parts[2];
            (normal.dot(self.to_viewer) > 0.0).then_some(point)
        });
        let points: Vec<Vec3> = seen.collect();
        for (place, glyph, _) in self.trace(&points) {
            if over.contains(&place)
                && let Some(cell) = self.cells.get_mut(&place)
                && cell.glyph == b' '
            {
                let glyph = if glyph == OVERLINE { b'-' } else { glyph };
                (cell.glyph, cell.ink) = (glyph, Ink::Shell);
            }
        }
    }

    /// Edges of the body. The glyph of a cell follows from its neighbors, so the outline is closed
    /// and changes only when the shape itself moves to other cells.
    fn outline(&mut self) {
        let part = |place: Place| self.cells.get(&place).map(|cell| cell.part);
        let is_blank = |cell: &Cell| cell.paper.is_some() && cell.glyph == b' ';
        let blank = self.cells.iter().filter(|(_, cell)| is_blank(cell));
        let edges: Vec<(Place, u8)> = blank
            .map(|(&[x, y], cell)| {
                let sides = [[x, y - 1], [x, y + 1], [x - 1, y], [x + 1, y]];
                let [up, down, left, right] = sides.map(|side| self.is_open(side));
                let other = |place| part(place) != Some(cell.part);
                let glyph = match (up, down, left, right) {
                    (true, _, true, true) => b'^',
                    (_, true, true, true) => b'v',
                    (_, _, true, true) => b'|',
                    (true, true, true, _) => b'(',
                    (true, true, _, true) => b')',
                    (true, true, ..) => b'=',
                    (true, _, true, _) => b'/',
                    (true, _, _, true) => b'\\',
                    (true, ..) => OVERLINE,
                    (_, true, true, _) => b'\\',
                    (_, true, _, true) => b'/',
                    (_, true, ..) => b'_',
                    (_, _, true, _) => b'(',
                    (_, _, _, true) => b')',
                    _ if other([x, y + 1]) => b'_',
                    _ if other([x + 1, y]) => b')',
                    _ => b' ',
                };
                ([x, y], glyph)
            })
            .collect();
        for (place, glyph) in edges {
            let Cell { ink, height, .. } = self.cells[&place];
            if glyph == OVERLINE {
                self.put_above(place, ink, height);
            } else if let Some(cell) = self.cells.get_mut(&place) {
                cell.glyph = glyph;
            }
        }
    }

    /// The radii of a segment as vectors.
    fn axes(&self, segment: usize) -> [Vec3; 3] {
        let segment = &self.pose.segments[segment];
        let side = segment.up.cross(segment.ahead).normalize_or_zero();
        [
            side * segment.radii.x,
            segment.up * segment.radii.y,
            segment.ahead * segment.radii.z,
        ]
    }

    fn feelers(&mut self, root: Vec3, ahead: Vec3, side: Vec3, [length, spread]: [f32; 2]) {
        let t = self.pose.time;
        for s in [-1.0, 1.0] {
            // Each one sweeps at its own pace.
            let pace = if s > 0.0 { 2.1 } else { 1.7 };
            let sweep = 0.22 * (t * pace + s).sin();
            let from = root + side * s * 0.14;
            let bend = ahead + side * s * (spread * 0.7 + sweep * 0.5);
            let tip = ahead * 0.95 + side * s * (spread + sweep);
            let rise = 0.1 + 0.08 * (t * 2.7 + s).sin();
            let points = [
                from,
                from + bend * length * 0.5 + Vec3::Y * 0.24,
                from + tip * length + Vec3::Y * rise,
            ];
            self.stroke(&points, Ink::Feeler, false);
        }
    }

    fn centipede(&mut self) {
        let segments = &self.pose.segments;
        let last = segments.len() - 1;
        let tail = segments[last];
        let side = side_of(tail.ahead);
        for s in [-1.0, 1.0] {
            let points = [
                tail.pos,
                tail.pos - tail.ahead * 0.55 + side * s * 0.22,
                tail.pos - tail.ahead * 1.05 + side * s * 0.46 - Vec3::Y * 0.25,
            ];
            self.stroke(&points, Ink::Leg, false);
        }
        // From tail to head, as each plate lies over the one behind it. The spine below them keeps
        // the body in one piece where no plate fills a cell.
        let ink = |i: usize| if i % 2 == 1 { Ink::Shell } else { Ink::Mark };
        for i in (1..=last).rev() {
            for n in 0..9 {
                let point = segments[i].pos.lerp(segments[i - 1].pos, n as f32 / 8.0);
                let Some(at) = self.project(point) else {
                    continue;
                };
                let cell = Cell {
                    glyph: b' ',
                    ink: ink(i),
                    paper: Some(ink(i)),
                    height: self.height(point),
                    part: i,
                };
                self.cells.insert(place(at), cell);
            }
        }
        for i in (1..=last).rev() {
            self.shell(segments[i].pos, self.axes(i), ink(i), i);
        }
        let head = segments[0];
        let axes = self.axes(0);
        let side = axes[0].normalize_or_zero();
        let is_away = head.ahead.dot(self.toward) < -0.2;
        if is_away {
            self.claws(axes, side);
        }
        self.feelers(head.pos + head.ahead * 0.25, head.ahead, side, [1.25, 0.55]);
        if !is_away {
            self.claws(axes, side);
        }
    }

    /// The head of a centipede, with its curved hooks.
    fn claws(&mut self, axes: [Vec3; 3], side: Vec3) {
        let head = self.pose.segments[0];
        let bite = 0.2 + 0.04 * (self.pose.time * 3.1).sin();
        let axes = [axes[0] * 1.02, axes[1] * 1.12, axes[2] * 1.18];
        self.shell(head.pos, axes, Ink::Head, 0);
        for s in [-1.0, 1.0] {
            let root = side * s * (0.3 + bite * 0.5) + head.ahead * 0.52 - Vec3::Y * 0.16;
            let tip = side * s * bite * 0.6 + head.ahead * 0.95 - Vec3::Y * 0.2;
            self.stroke(&[head.pos + root, head.pos + tip], Ink::Horn, false);
        }
    }

    fn beetle(&mut self) {
        let body = self.pose.segments[0];
        let (ahead, up) = (body.ahead, body.up);
        let axes = self.axes(0);
        let side = axes[0].normalize_or_zero();
        let is_away = ahead.dot(self.toward) < -0.15;
        let head = body.pos + ahead * 1.28 - up * 0.1;
        let parts = if is_away { [2, 1, 0] } else { [0, 1, 2] };
        for part in parts {
            match part {
                0 => self.hull(body.pos - ahead * 0.3, axes),
                1 => {
                    let axes = [side * 0.72, up * 0.46, ahead * 0.48];
                    self.shell(body.pos + ahead * 0.8, axes, Ink::Head, 1);
                }
                _ => {
                    if is_away {
                        self.feelers(head, ahead, side, [0.8; 2]);
                    }
                    self.shell(head, [side * 0.4, up * 0.3, ahead * 0.36], Ink::Head, 2);
                    if !is_away {
                        self.feelers(head + ahead * 0.2, ahead, side, [0.8; 2]);
                    }
                    // The great horn sweeps forward and up.
                    let points = [
                        head + ahead * 0.28 + up * 0.12,
                        head + ahead * 0.78 + up * 0.34,
                        head + ahead * 1.02 + up * 0.98,
                    ];
                    self.stroke(&points, Ink::Horn, true);
                }
            }
        }
    }

    /// Eight legs, a head and an abdomen of characters, without paper. The bones carry it all.
    fn spider(&mut self) {
        let pose = self.pose;
        for leg in &pose.legs {
            self.bone(leg.hip, leg.knee);
            self.bone(leg.knee, leg.foot);
        }
        for leg in &pose.legs {
            let points = [leg.hip, leg.knee, leg.foot].map(|point| self.project(point));
            if let [Some(hip), Some(knee), Some(foot)] = points.map(|at| at.map(place))
                && knee[1] < hip[1]
                && knee[1] < foot[1]
            {
                self.put_seen(knee, b'^', Ink::Leg, self.height(leg.knee));
            }
        }

        let body = pose.segments[0];
        let ahead = body.ahead.with_y(0.0).normalize_or_zero();
        let points = [
            body.pos,
            body.pos + Vec3::Y,
            body.pos + ahead * 0.7,
            body.pos - ahead * 0.8 + Vec3::Y * 0.15,
        ];
        let [Some(at), Some(above), Some(front), Some(rear)] = points.map(|p| self.project(p))
        else {
            return;
        };
        let height = self.height(body.pos);
        let eye = if pose.is_wild { Ink::WildEye } else { Ink::Eye };
        let mut part = |[x, y]: Place, left: i32, text: &[u8]| {
            for (i, &glyph) in text.iter().enumerate() {
                let ink = if b"o@".contains(&glyph) && text.len() > 1 {
                    eye
                } else {
                    Ink::Head
                };
                self.put_seen([x + left + i as i32, y], glyph, ink, height);
            }
        };
        // Cells for a length of 1.
        let scale = at.distance(above);
        if scale < 1.4 {
            part(place(at), 0, b"@");
        } else if scale < 3.0 {
            part(place(at), -1, b"(@)");
        } else {
            part(place(rear), -1, b"(_)");
            part(place(at), -2, b"(oo)");
            let aside = (front.x - at.x).round();
            if aside != 0.0 {
                part(place(at), if aside > 0.0 { 2 } else { -3 }, b"v");
            }
        }
    }

    /// A bone of a spider: one character for all of it, which is never a level line.
    fn bone(&mut self, from: Vec3, to: Vec3) {
        let (Some(a), Some(b)) = (self.project(from), self.project(to)) else {
            return;
        };
        let way = b - a;
        let glyph = match way.x.abs() < 0.4 * way.y.abs() {
            true => UPRIGHT,
            false if (way.x > 0.0) == (way.y > 0.0) => b'\\',
            false => b'/',
        };
        let (first, last) = (place(a), place(b));
        let run = [last[0] - first[0], last[1] - first[1]];
        let count = run[0].abs().max(run[1].abs());
        let heights = [from, to].map(|point| self.height(point));
        for step in 1..=count {
            let t = step as f32 / count as f32;
            // As JavaScript rounds.
            let along = |axis: usize| (first[axis] as f32 + run[axis] as f32 * t + 0.5).floor();
            let height = heights[0] + (heights[1] - heights[0]) * t;
            self.put_seen([along(0) as i32, along(1) as i32], glyph, Ink::Leg, height);
        }
    }

    fn put_seen(&mut self, place: Place, glyph: u8, ink: Ink, height: f32) {
        if (0..2).all(|axis| self.seen(axis).contains(&place[axis])) {
            self.put(place, glyph, ink, height);
        }
    }

    /// The wing cases: a seam, and pits that thin out towards the rim.
    fn hull(&mut self, center: Vec3, axes: [Vec3; 3]) {
        let mine = self.shell(center, axes, Ink::Shell, 0);
        let (front, back) = (Vec3::new(0.0, 0.45, 0.9), Vec3::new(0.0, 0.25, -1.0));
        let seam = (0..=10).map(|i| front.lerp(back, i as f32 / 10.0).normalize());
        self.shell_line(center, axes, &seam.collect::<Vec<_>>(), &mine);
        for x in [-1.0, 1.0] {
            for (x, z, glyph) in [(x * 0.46, 0.35, b':'), (x * 0.48, -0.4, MIDDLE_DOT)] {
                let y = (1.0f32 - x * x - z * z).max(0.0).sqrt();
                let out = axes[0] * x + axes[1] * y + axes[2] * z;
                let Some(at) = self.project(center + out).map(place) else {
                    continue;
                };
                let is_blank = self.cells.get(&at).is_some_and(|cell| cell.glyph == b' ');
                if mine.contains(&at) && is_blank && out.dot(self.to_viewer) > 0.2 {
                    self.mark(center + out, glyph, Ink::Mark);
                }
            }
        }
    }

    /// Two that fall into one cell are one.
    fn eyes(&mut self) {
        let segment = self.pose.segments[0];
        let (ahead, up) = (segment.ahead, segment.up);
        let side = side_of(ahead).normalize_or_zero();
        let head = match self.pose.creature.figure.body {
            BodyPlan::Beetle => segment.pos + ahead * 1.28 - up * 0.1,
            BodyPlan::Centipede => segment.pos,
            BodyPlan::Spider => return,
        };
        for s in [-1.0, 1.0] {
            let way = (side * s * 0.62 + ahead * 0.62 + up * 0.5).normalize_or_zero();
            if way.dot(self.to_viewer) <= 0.12 {
                continue;
            }
            let eye = head + side * s * 0.24 + ahead * 0.16 + up * 0.14;
            let cell = self.project(eye).and_then(|at| self.cells.get(&place(at)));
            if cell.is_some_and(|cell| cell.paper.is_some_and(|paper| paper != Ink::Horn)) {
                self.mark(eye, b'o', Ink::Eye);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use asciicker_sim::creatures::CREATURES;

    use super::*;
    use crate::actors::rig::{Land, Rig};

    const GROUND: f32 = 100.0;
    /// Of the picture that the camera makes.
    const SIZE: [i32; 2] = [80, 60];

    /// Somebody who has walked for a second to where the camera looks.
    fn pose(creature: usize, facing: f32) -> std::sync::Arc<Pose> {
        let land = Land {
            ground: &|_| Some(GROUND),
            water: 55.0,
        };
        let mut rig = Rig::default();
        let (sin, cos) = facing.to_radians().sin_cos();
        let mut follow = |frame: i32| {
            let way = (frame - 60) as f32 / 60.0 * 20.0;
            let pos = [sin * way, -cos * way, GROUND];
            rig.follow(&CREATURES[creature], pos, facing, 1.0 / 60.0, &land)
        };
        (0..60).for_each(|frame| drop(follow(frame)));
        follow(60)
    }

    fn camera(yaw: f32) -> GameCamera {
        let mut camera = GameCamera {
            pos: [0.0, 0.0, GROUND],
            yaw,
            ..GameCamera::default()
        };
        camera.update(160.0, 120.0);
        camera
    }

    #[test]
    fn creatures_look_as_drawn() {
        let mut text = String::new();
        for (i, creature) in CREATURES.iter().enumerate() {
            for facing in [0.0, 45.0, 90.0, 180.0, 225.0] {
                let pose = pose(i, facing);
                let figure = ProjectedFigure::new(&pose, &camera(0.0), SIZE, None).unwrap();
                text += &format!("{} {facing}\n{}\n", creature.name, figure.text());
            }
            let picture = item_picture(&pose(i, 90.0)).unwrap();
            let [width, height] = picture.frame_size;
            let is_small = (6..=24).contains(&width) && (4..=14).contains(&height);
            assert!(is_small, "{}: {width} x {height}", creature.name);
        }
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/creatures.txt");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(file, &text).unwrap();
        }
        let expected = std::fs::read_to_string(file).unwrap_or_default();
        assert_eq!(expected.replace('\r', ""), text);
    }

    #[test]
    fn only_glyphs_that_every_terminal_has_are_used() {
        for i in 0..CREATURES.len() {
            for facing in (0..360).step_by(15) {
                let pose = pose(i, facing as f32);
                let figure = ProjectedFigure::new(&pose, &camera(30.0), SIZE, None).unwrap();
                let is_known = |cell: &Cell| {
                    let is_drawn = [MIDDLE_DOT, UPRIGHT].contains(&cell.glyph);
                    b"_.,-'|/\\()<>oO@v^=: ".contains(&cell.glyph) || is_drawn
                };
                assert!(figure.cells.values().all(is_known), "{i} {facing}");
                // The body is drawn, whichever way it looks.
                let is_spider = CREATURES[i].figure.body == BodyPlan::Spider;
                let is_body = |cell: &&Cell| cell.paper.is_some() || is_spider;
                let body = figure.cells.values().filter(is_body);
                assert!(body.count() > 20, "{i} {facing}");
            }
        }
    }

    /// The camera with the creature `dist` behind the plane of the eye, where 1 is the usual
    /// distance, and `aside` units from the middle.
    fn close_camera(pose: &Pose, dist: f32, aside: f32) -> GameCamera {
        let at = |back: f32| {
            let mut camera = GameCamera {
                perspective: true,
                ..camera(0.0)
            };
            camera.pos = [aside, -back, GROUND];
            camera.update(160.0, 120.0);
            camera
        };
        let middle = render_space(to_world(&pose.creature.figure, pose.segments[0].pos));
        let [here, there] = [0.0, 1.0].map(|back| at(back).view_distance(middle));
        at((dist - here) / (there - here))
    }

    #[test]
    fn only_what_can_be_seen_is_worked_out() {
        let most = (SIZE[0] + 2 * MARGIN) * (SIZE[1] + 2 * MARGIN);
        for i in 0..CREATURES.len() {
            let pose = pose(i, 90.0);
            for dist in (1..200).map(|step| step as f32 / 1000.0) {
                let camera = close_camera(&pose, dist, 0.0);
                let figure = ProjectedFigure::new(&pose, &camera, SIZE, None);
                let cells = figure.map_or(0, |figure| figure.cells.len());
                assert!(cells <= most as usize, "{i} {dist}: {cells}");
            }
        }
    }

    #[test]
    fn the_edge_of_the_picture_changes_nothing_inside() {
        // A picture in the middle of a larger one, with the same camera.
        let inside = |figure: &ProjectedFigure| {
            let is_inside = |[x, y]: Place| x >= 0 && y >= 0 && x < SIZE[0] && y < SIZE[1];
            let cells = figure.cells.iter().filter(|(place, _)| is_inside(**place));
            cells
                .map(|(place, cell)| (*place, format!("{cell:?}")))
                .collect::<Vec<_>>()
        };
        let mut cut = 0;
        for i in 0..CREATURES.len() {
            for facing in [45.0, 90.0] {
                let pose = pose(i, facing);
                for dist in [0.4, 1.0] {
                    for aside in (-48..=48).step_by(6) {
                        let camera = close_camera(&pose, dist, aside as f32);
                        let new = |margin| {
                            ProjectedFigure::with_margin(&pose, &camera, SIZE, None, margin)
                        };
                        let (Some(small), Some(large)) = (new(MARGIN), new(200)) else {
                            continue;
                        };
                        assert_eq!(
                            inside(&small),
                            inside(&large),
                            "{i} {facing} {dist} {aside}"
                        );
                        cut += usize::from(small.cells.len() < large.cells.len());
                    }
                }
            }
        }
        assert!(cut > 10, "{cut}");
    }

    #[test]
    fn only_wild_spiders_have_red_eyes() {
        let wild = CREATURES.iter().position(|c| c.wild.is_some()).unwrap();
        let mut pose = (*pose(wild, 45.0)).clone();
        for is_wild in [false, true] {
            pose.is_wild = is_wild;
            let figure = ProjectedFigure::new(&pose, &camera(0.0), SIZE, None).unwrap();
            let eyes = figure.cells.values().filter(|c| b"o@".contains(&c.glyph));
            let colors: Vec<_> = eyes.map(|c| c.ink.color(figure.creature).0).collect();
            assert!(!colors.is_empty());
            let expected = if is_wild {
                [255, 92, 77]
            } else {
                [179, 148, 219]
            };
            assert!(colors.iter().all(|&color| color == expected), "{colors:?}");
        }
    }

    #[test]
    fn reflections_hang_below() {
        let pose = pose(0, 90.0);
        let camera = camera(0.0);
        let mirrored = camera.reflected(GROUND);
        let upright = ProjectedFigure::new(&pose, &camera, SIZE, None).unwrap();
        let mirrored = ProjectedFigure::new(&pose, &mirrored, SIZE, Some(GROUND)).unwrap();
        let middle = |figure: &ProjectedFigure| {
            let rows: i32 = figure.cells.keys().map(|[_, y]| y).sum();
            rows as f32 / figure.cells.len() as f32
        };
        assert!(middle(&mirrored) > middle(&upright) + 3.0);
    }
}
