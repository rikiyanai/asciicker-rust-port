//! Puts sheets together: a mount, a body and the gear that it wears.

use std::collections::HashMap;

use asciicker_sim::skins::{Adjustment, Layers, Part, Role};

use crate::asset_loader::error::AssetError;
use crate::asset_loader::xp_sprite::{XpCell, XpSprite};
use crate::render::sprite_atlas::{
    CYAN, MAGENTA, SheetLayout, SpriteAtlas, cell_height, merge_layers, merge_swoosh,
};

type Rgb = [u8; 3];

/// Transparent in a finished sheet. In gear it erases what is below.
pub const KEY: Rgb = [255, 255, 85];
/// Shows what is below. Layers of sprite sheets have the same color where they are empty.
pub const THROUGH: Rgb = MAGENTA;

/// Column and row from the upper left corner of a frame, and what is there.
type Place = (i32, i32, XpCell);

/// What composing needs of a sheet, without the many empty cells.
pub struct Piece {
    layout: SheetLayout,
    heights: Vec<u8>,
    /// Frames in the order of an atlas.
    frames: Vec<Vec<Place>>,
    /// Gear: what else changes on the body that the gear was drawn on.
    on_model: Vec<Vec<Place>>,
}

impl Piece {
    /// Gear has its picture on layer 2, and on layer 3 what changes on its model. In all other
    /// sheets all layers belong to the picture.
    pub fn read(xp: &XpSprite, role: Role) -> Result<Self, AssetError> {
        let layout = SheetLayout::read(xp)?;
        let keys = &xp.layers[0].cells;
        let frames = |cells: &[XpCell], key: Rgb| {
            let of_frame = |i: usize| {
                let [width, height] = layout.frame_size;
                let columns = layout.columns();
                let places = (0..width).flat_map(|x| (0..height).map(move |y| (x, y)));
                let places = places.filter_map(|(x, y)| {
                    let at = layout.index(i / columns, i % columns, x, y);
                    let mut cell = cells[at];
                    if cell.bg == MAGENTA && cell.fg != CYAN && key == THROUGH {
                        return None;
                    }
                    for color in [&mut cell.fg, &mut cell.bg] {
                        if *color == keys[at].bg {
                            *color = key;
                        }
                    }
                    (cell.fg != THROUGH || cell.bg != THROUGH).then_some((x as i32, y as i32, cell))
                });
                places.collect::<Vec<_>>()
            };
            let count = layout.angles * layout.columns();
            (0..count).map(of_frame).collect::<Vec<_>>()
        };
        let is_gear = matches!(role, Role::Gear { .. } | Role::Swoosh);
        let (picture, on_model) = if is_gear {
            let on_model = xp.layers.get(3).map(|layer| frames(&layer.cells, KEY));
            (
                frames(&xp.layers[2].cells, KEY),
                on_model.unwrap_or_default(),
            )
        } else {
            (frames(&merge_layers(xp), THROUGH), Vec::new())
        };
        let heights = xp.layers[1].cells.iter();
        Ok(Self {
            heights: heights.map(|cell| cell_height(cell.glyph)).collect(),
            frames: picture,
            on_model,
            layout,
        })
    }

    /// Where the upper left corner of a frame goes in the frames of another sheet. All sheets of a
    /// family stand on the same ground; those with helmets are higher, for example.
    fn corner(&self, canvas: &SheetLayout, is_reflection: bool) -> [i32; 2] {
        let [width, height] = [0, 1].map(|i| {
            let size = |layout: &SheetLayout| layout.frame_size[i] as i32;
            size(canvas) - size(&self.layout)
        });
        [width.div_euclid(2), if is_reflection { 0 } else { height }]
    }
}

/// A sheet that has been put together.
#[derive(Clone)]
pub struct Canvas {
    pub layout: SheetLayout,
    heights: Vec<u8>,
    /// In the order of an XP file.
    pub cells: Vec<XpCell>,
}

/// A frame of a [`Canvas`].
struct Frame<'a> {
    canvas: &'a mut Canvas,
    angle: usize,
    column: usize,
    is_reflection: bool,
}

impl Frame<'_> {
    fn cell(&mut self, x: i32, y: i32) -> Option<&mut XpCell> {
        let [width, height] = self.canvas.layout.frame_size;
        let [x, y] = [x, y].map(|v| usize::try_from(v).ok());
        let (x, y) = (x.filter(|x| *x < width)?, y.filter(|y| *y < height)?);
        let index = self.canvas.layout.index(self.angle, self.column, x, y);
        Some(&mut self.canvas.cells[index])
    }

    fn put(&mut self, places: impl Iterator<Item = Place>, role: Role) {
        for (x, y, over) in places {
            let Some(cell) = self.cell(x, y) else {
                continue;
            };
            if role == Role::Swoosh && over.fg == CYAN {
                merge_swoosh(cell, over, KEY);
            } else {
                *cell = lay_over(*cell, over);
            }
        }
    }
}

impl Canvas {
    /// Puts the parts together. All of their sheets have to be in `pieces`.
    pub fn compose(layers: &Layers, pieces: &HashMap<String, Piece>) -> Result<Self, String> {
        let mut parts = Vec::new();
        for part in &layers.parts {
            let piece = pieces.get(part.sheet);
            parts.push((part, piece.ok_or(format!("{} is missing", part.sheet))?));
        }
        let body = parts.iter().find(|(part, _)| part.role == Role::Body);
        let (_, body) = *body.ok_or("there is no body")?;
        let area = |piece: &Piece| piece.layout.frame_size.iter().product::<usize>();
        let mut largest = body;
        for (part, piece) in &parts {
            if matches!(part.role, Role::Mount { .. }) {
                continue;
            }
            let same = |a: &SheetLayout| (a.has_reflection, a.angles, a.anims.clone());
            if same(&piece.layout) != same(&body.layout) {
                return Err(format!("{} has other frames than the body", part.sheet));
            }
            if area(piece) > area(largest) {
                largest = piece;
            }
        }
        let empty = XpCell {
            glyph: b' '.into(),
            fg: KEY,
            bg: KEY,
        };
        let mut canvas = Self {
            layout: largest.layout.clone(),
            heights: largest.heights.clone(),
            cells: vec![empty; largest.heights.len()],
        };
        for angle in 0..canvas.layout.angles {
            for column in 0..canvas.layout.columns() {
                let is_reflection = canvas.layout.is_reflection(column);
                let frame = Frame {
                    canvas: &mut canvas,
                    angle,
                    column,
                    is_reflection,
                };
                compose_frame(frame, layers, &parts, body)?;
            }
        }
        Ok(canvas)
    }

    pub fn atlas(&self) -> SpriteAtlas {
        SpriteAtlas::from_cells(self.layout.clone(), |i| {
            (&self.cells[i], KEY, self.heights[i])
        })
    }
}

fn compose_frame(
    mut frame: Frame,
    layers: &Layers,
    parts: &[(&Part, &Piece)],
    body: &Piece,
) -> Result<(), String> {
    let layout = frame.canvas.layout.clone();
    let (angle, is_reflection) = (frame.angle, frame.is_reflection);
    let half = layout.anims.iter().sum::<usize>();
    let count = frame.column % half;
    // Turns rows and columns from the crown into places.
    let from_crown = |cells: &[[i32; 2]]| -> Vec<(i32, i32)> {
        let crown = layers
            .crown
            .and_then(|c| Some((c.row, *c.columns.get(angle)?)));
        let [left, top] = body.corner(&layout, is_reflection);
        let places = crown.into_iter().flat_map(|(row, column)| {
            cells.iter().map(move |[r, c]| {
                let down = row + r;
                let y = if is_reflection {
                    body.layout.frame_size[1] as i32 - 1 - down
                } else {
                    down
                };
                (left + column + c, top + y)
            })
        });
        places.collect()
    };
    let shown = |piece: &Piece, places: &[Vec<Place>], part: &Part| -> Vec<Place> {
        let adjustments = adjustments(part, angle, count);
        let is_single = !matches!(part.role, Role::Gear { is_single: false });
        let is_moved = adjustments
            .clone()
            .any(|a| a.offset != [0; 2] || a.is_behind);
        if is_moved && !is_single {
            return Vec::new();
        }
        let [left, top] = piece.corner(&layout, is_reflection);
        let (mut x, mut y) = (left, top);
        for [right, up] in adjustments.clone().map(|a| a.offset) {
            x += right;
            y += if is_reflection { up } else { -up };
        }
        let cells = |of: fn(&Adjustment) -> &Vec<[i32; 2]>| -> Vec<_> {
            let cells = adjustments.clone().map(of);
            cells.flat_map(|cells| from_crown(cells)).collect()
        };
        let (masks, fills) = (cells(|a| &a.mask), cells(|a| &a.fill));
        let columns = piece.layout.columns();
        let places = places.get(angle * columns + frame.column);
        let places = places.into_iter().flatten();
        let places = places.map(|(px, py, cell)| {
            let (place, mut cell) = ((px + x, py + y), *cell);
            if fills.contains(&place) && is_single {
                match (cell.fg == THROUGH, cell.bg == THROUGH) {
                    (true, _) => cell.fg = cell.bg,
                    (_, true) => cell.bg = cell.fg,
                    _ => {}
                }
            }
            (place.0, place.1, cell)
        });
        places
            .filter(|(x, y, _)| !masks.contains(&(*x, *y)))
            .collect()
    };

    let mut hidden = Vec::new();
    let mut behind = Vec::new();
    let mut over = Vec::new();
    for (part, piece) in parts {
        if !matches!(part.role, Role::Gear { .. } | Role::Swoosh) {
            continue;
        }
        let places = shown(piece, &piece.frames, part);
        for adjustment in adjustments(part, angle, count) {
            hidden.extend(from_crown(&adjustment.covers));
            if adjustment.hides_body && part.role == (Role::Gear { is_single: true }) {
                hidden.extend(places.iter().map(|(x, y, _)| (*x, *y)));
            }
        }
        if adjustments(part, angle, count).any(|a| a.is_behind) {
            behind.push((places, part.role));
        } else {
            let mut places = places;
            if layers.is_model {
                let own = shown(piece, &piece.on_model, part);
                let owned: Vec<_> = own.iter().map(|(x, y, _)| (*x, *y)).collect();
                places.retain(|(x, y, _)| !owned.contains(&(*x, *y)));
                places.extend(own);
            }
            over.push((places, part.role));
        }
    }

    let is_body = |(part, _): &(&Part, &Piece)| part.role == Role::Body;
    let body_at = parts.iter().position(is_body).unwrap_or(0);
    let mount = |frame: &mut Frame, parts: &[(&Part, &Piece)]| {
        for (part, piece) in parts {
            let Role::Mount { animation } = part.role else {
                continue;
            };
            let mount = &piece.layout;
            let (animation, i) = match animation {
                Some(animation) => (animation, count),
                None => position(&layout, count),
            };
            let length = *mount.anims.get(animation).unwrap_or(&0);
            if length == 0 || mount.angles != layout.angles || !mount.has_reflection {
                return Err(format!("{} has other frames than the rider", part.sheet));
            }
            let first = mount.anims[..animation].iter().sum::<usize>();
            let reflections = if is_reflection {
                mount.columns() / 2
            } else {
                0
            };
            let index = angle * mount.columns() + reflections + first + i % length;
            let [left, top] = piece.corner(&layout, is_reflection);
            let places = piece.frames[index].iter();
            frame.put(places.map(|(x, y, c)| (x + left, y + top, *c)), part.role);
        }
        Ok(())
    };
    mount(&mut frame, &parts[..body_at])?;
    for (places, role) in behind {
        frame.put(places.into_iter(), role);
    }
    let [left, top] = body.corner(&layout, is_reflection);
    let places = body.frames[angle * layout.columns() + frame.column].iter();
    let places = places.map(|(x, y, cell)| (x + left, y + top, *cell));
    let places = places.filter(|(x, y, _)| !hidden.contains(&(*x, *y)));
    frame.put(places, Role::Body);
    mount(&mut frame, &parts[body_at..])?;
    for (places, role) in over {
        frame.put(places.into_iter(), role);
    }
    Ok(())
}

fn adjustments<'a>(
    part: &'a Part,
    angle: usize,
    frame: usize,
) -> impl Iterator<Item = &'a Adjustment> + Clone {
    let all = part.adjustments.iter().copied();
    all.filter(move |adjustment| adjustment.fits(angle, frame))
}

/// The animation of a frame that counts through all of them, and the frame in it.
fn position(layout: &SheetLayout, mut frame: usize) -> (usize, usize) {
    for (animation, length) in layout.anims.iter().enumerate() {
        if frame < *length {
            return (animation, frame);
        }
        frame -= length;
    }
    (0, 0)
}

/// The colors of the quarters of a cell: upper left, upper right, lower left, lower right. Glyphs
/// other than blocks count as their background.
pub fn quarters(cell: &XpCell) -> [Rgb; 4] {
    let (f, b) = (cell.fg, cell.bg);
    match cell.glyph {
        219 => [f; 4],
        220 => [b, b, f, f],
        221 => [f, b, f, b],
        222 => [b, f, b, f],
        223 => [f, f, b, b],
        _ => [b; 4],
    }
}

/// The quarters that a block glyph fills with its foreground. Empty for other glyphs.
pub fn filled(glyph: u32) -> &'static [usize] {
    match glyph {
        219 => &[0, 1, 2, 3],
        220 => &[2, 3],
        221 => &[0, 2],
        222 => &[1, 3],
        223 => &[0, 1],
        _ => &[],
    }
}

/// `over` on `below`. Where a color of `over` is [`THROUGH`], that of `below` stays, or the more
/// frequent one if there are several.
pub fn lay_over(below: XpCell, over: XpCell) -> XpCell {
    let is_blank = matches!(over.glyph, 0 | 32 | 255);
    let is_full = over.glyph == 219;
    let [fg_through, bg_through] = [over.fg, over.bg].map(|color| color == THROUGH);
    if is_blank && bg_through || is_full && fg_through || fg_through && bg_through {
        return below;
    }
    if is_blank || is_full {
        // A color that does not show must not hide the cell.
        let known = |color| if color == THROUGH { KEY } else { color };
        return XpCell {
            fg: known(over.fg),
            bg: known(over.bg),
            ..over
        };
    }
    if !fg_through && !bg_through {
        return over;
    }
    let filled = filled(over.glyph);
    let colors = quarters(&below);
    let seen: Vec<Rgb> = (0..4)
        .filter(|i| filled.contains(i) == fg_through)
        .map(|i| colors[i])
        .collect();
    let count = |color: &Rgb| seen.iter().filter(|other| *other == color).count();
    let mut stays = seen.first().copied().unwrap_or(KEY);
    for color in &seen {
        if count(color) > count(&stays) {
            stays = *color;
        }
    }
    match fg_through {
        true => XpCell { fg: stays, ..over },
        false => XpCell { bg: stays, ..over },
    }
}
