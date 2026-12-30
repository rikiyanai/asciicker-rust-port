//! Moves the picture by less than a cell.
//!
//! Everything is drawn in whole cells. On a phone a cell is a large part of the screen, and who walks
//! slowly sees the picture stand still and then jump. A window can do better: the ground is drawn
//! where it falls on whole cells, and the shader moves the picture of it by the rest. What moves
//! against the ground has cells of its own, moved by a rest of its own, so that the player does not
//! tremble in the middle of the view. The interface stays where it is.
//!
//! The grid itself has the picture without this, for terminals, captures and comparisons with C++.

use bevy::prelude::*;

use super::camera::GameCamera;
use crate::asset_loader::constants::HEIGHT_CELLS;
use crate::output::ascii_cell_grid::AsciiCellGrid;

/// Where a place falls on the middle of a cell, in samples from the first one of the cell.
const MIDDLE: f32 = 1.5;

/// How far the ground is moved, in cells to the right and up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shift {
    /// At the height of the player on the screen.
    pub cells: [f32; 2],
    /// With perspective, how much larger everything becomes on the way that is left.
    pub growth: f32,
    /// With perspective, how much less it is one row farther up.
    pub slope: f32,
    /// Column and row around which that is.
    pub center: [f32; 2],
}

impl Shift {
    /// For the cell with this middle. The shader does the same.
    pub fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let way = [x - self.center[0], y - self.center[1]];
        let nearness = (1.0 - way[1] * self.slope).clamp(0.0, 2.0);
        [0, 1].map(|i| (self.cells[i] + way[i] * self.growth) * nearness)
    }
}

/// The cameras for one picture.
pub struct Glide {
    /// Sees the ground on whole cells.
    pub ground: GameCamera,
    /// Sees everything where it is.
    pub exact: GameCamera,
    /// For the shadow of the player on the ground.
    pub shadow: GameCamera,
    pub shift: Shift,
}

impl Glide {
    /// `size` is that of the samples. `None` for a sphere, where nothing moves evenly.
    pub fn new(camera: &GameCamera, size: [f64; 2]) -> Option<Self> {
        if camera.sphere_view.is_some() {
            return None;
        }
        let exact = camera.exact();
        let is_settled = camera.is_settled && size[0] > 0.0;
        if !is_settled {
            return Some(Self {
                ground: exact.clone(),
                shadow: exact.clone(),
                exact,
                shift: Shift::default(),
            });
        }
        Some(if camera.perspective {
            Self::with_perspective(exact, size)
        } else {
            Self::parallel(camera.clone(), exact)
        })
    }

    /// The camera snaps already. What it leaves out is the same everywhere.
    fn parallel(ground: GameCamera, exact: GameCamera) -> Self {
        let rest = [0, 1].map(|i| ((exact.add[i] - ground.add[i]) / 2.0) as f32);
        let mut shadow = ground.clone();
        shadow.look_through_offset();
        Self {
            ground,
            exact,
            shadow,
            shift: Shift {
                cells: rest,
                ..Shift::default()
            },
        }
    }

    /// The ground is seen from the nearest place from which the same points of it fall on the
    /// middles of cells.
    fn with_perspective(exact: GameCamera, [width, height]: [f64; 2]) -> Self {
        let mut ground = exact.clone();
        let rest = ground.step_onto_cells();
        ground.update(width, height);
        ground.extract_frustum_planes(width, height);
        let mut shadow = ground.clone();
        shadow.pos = exact.pos;
        let focal = f64::from(exact.focal);
        let forward = [0, 1].map(|i| {
            let way = f64::from(exact.pos[i]) - f64::from(ground.pos[i]);
            way * HEIGHT_CELLS as f64
        });
        let direction = exact.view_dir.map(|v| f64::from(v) * focal);
        let forward = forward[0] * direction[0] + forward[1] * direction[1];
        // One row is two samples, and so many samples up the ground is twice as far.
        let samples_to_double = exact.samples_per_level_unit() * focal;
        Self {
            shift: Shift {
                cells: rest.map(|samples| (samples / 2.0) as f32),
                growth: (forward / focal) as f32,
                slope: (2.0 / samples_to_double) as f32,
                center: exact.view_ofs.map(|v| (v - 2.0) / 2.0),
            },
            ground,
            exact,
            shadow,
        }
    }
}

/// The camera that sees `anchor`, a point in render space, on the middle of the nearest cell, and
/// how far the picture has to be moved then, in cells. Something that keeps its place on the screen
/// keeps its cells as well.
pub fn locked(exact: &GameCamera, anchor: [f64; 3]) -> Option<(GameCamera, [f32; 2])> {
    let at = exact.project_point(anchor)?;
    let missing = at.map(|v| ((v - MIDDLE) / 2.0).round() * 2.0 + MIDDLE - v);
    let mut camera = exact.clone();
    for i in 0..2 {
        camera.add[i] += f64::from(missing[i]);
        camera.view_ofs[i] += missing[i];
    }
    Some((camera, missing.map(|samples| -samples / 2.0)))
}

/// What a cell of the picture belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Layer {
    #[default]
    Ground,
    /// Is moved by so many cells to the right and up, at most one.
    Moving([f32; 2]),
    /// Part of the interface.
    Fixed,
}

/// What the shader needs to know besides the grid.
#[derive(Resource, Default)]
pub struct Layers {
    /// The output can move cells. The window turns it on.
    pub is_on: bool,
    /// Everything stands still without it, as in menus.
    pub shift: Option<Shift>,
    /// The picture without anything that moves.
    pub ground: Option<AsciiCellGrid>,
    pub cells: Vec<Layer>,
}

impl Layers {
    /// Before a picture is drawn.
    pub fn begin(&mut self, cells: usize) {
        self.shift = None;
        self.cells.clear();
        self.cells.resize(cells, Layer::Ground);
    }

    /// The same picture as a window shows it, one color for each pixel of a cell of `font` pixels,
    /// upper row first. For tests and for looking at pictures without a graphics card. `color` gets
    /// the grid, the cell and the pixel in it.
    pub fn compose<T: Copy>(
        &self,
        grid: &AsciiCellGrid,
        font: i32,
        mut color: impl FnMut(&AsciiCellGrid, usize, [i32; 2]) -> T,
    ) -> Vec<T> {
        let [width, height] = [grid.width as i32, grid.height as i32];
        let index = |[x, y]: [i32; 2]| (y * width + x) as usize;
        let ground = self.ground.as_ref().unwrap_or(grid);
        let to_pixels = |cells: [f32; 2]| cells.map(|v| (v * font as f32 + 0.5).floor() as i32);
        let mut picture = Vec::with_capacity((width * height * font * font) as usize);
        for down in 0..height * font {
            for x in 0..width * font {
                // From the lower edge, as the rows of the grid.
                let pixel = [x, height * font - 1 - down];
                let own = pixel.map(|v| v.div_euclid(font));
                let inside = |cell: [i32; 2], moved: [i32; 2]| {
                    let at = [0, 1].map(|i| pixel[i] - cell[i] * font - moved[i]);
                    at.iter()
                        .all(|v| (0..font).contains(v))
                        .then_some([at[0], font - 1 - at[1]])
                };
                let Some(shift) = &self.shift else {
                    let at = inside(own, [0; 2]).unwrap();
                    picture.push(color(grid, index(own), at));
                    continue;
                };
                if self.cells[index(own)] == Layer::Fixed {
                    let at = inside(own, [0; 2]).unwrap();
                    picture.push(color(grid, index(own), at));
                    continue;
                }
                let near = (-1..=1).flat_map(|y| (-1..=1).map(move |x| [own[0] + x, own[1] + y]));
                let moving = near
                    .filter(|&[x, y]| (0..width).contains(&x) && (0..height).contains(&y))
                    .find_map(|cell| match self.cells[index(cell)] {
                        Layer::Moving(cells) => Some((cell, inside(cell, to_pixels(cells))?)),
                        _ => None,
                    });
                if let Some((cell, at)) = moving {
                    picture.push(color(grid, index(cell), at));
                    continue;
                }
                let shift_of = |cell: [i32; 2]| to_pixels(shift.at(cell.map(|v| v as f32 + 0.5)));
                let guess = shift_of(own);
                let cell = [0, 1].map(|i| (pixel[i] - guess[i]).div_euclid(font));
                let moved = shift_of(cell);
                let at = [0, 1].map(|i| (pixel[i] - cell[i] * font - moved[i]).clamp(0, font - 1));
                let cell = [cell[0].clamp(0, width - 1), cell[1].clamp(0, height - 1)];
                picture.push(color(ground, index(cell), [at[0], font - 1 - at[1]]));
            }
        }
        picture
    }
}
