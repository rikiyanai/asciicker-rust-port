//! The minimap in the lower right corner: ground, buildings, named places and
//! everybody around the player. Ported from C++ `minimap_renderer.cpp`.

use std::collections::HashMap;
use std::ops::Range;

use bevy::prelude::*;

use super::cells::{
    UiCells,
    color::{BLACK, WHITE},
};
use super::data::{ActorKind, LocalVitals, MapMarker, MapMarkers, RemoteActor, RemoteActors};
use super::{UiSet, UiState};
use crate::asset_loader::akm_mesh::{AkmMesh, AkmVertex, FACES_PER_GROUP};
use crate::asset_loader::constants::VISUAL_CELLS;
use crate::input::{UiAreas, UiTarget};
use crate::render::WaterConfig;
use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::camera::GameCamera;
use crate::render::material::Material;
use crate::render::parallel::par_each;
use crate::render::simd::vectorized;
use crate::render::spherical::Planet;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;
use crate::world::instance::RuntimeInstance;

const WIDTH: i32 = 32;
const HEIGHT: i32 = 16;
/// The player is in this cell.
const CENTER: [i32; 2] = [WIDTH / 2, HEIGHT / 2];
/// Lines of text below the map.
const INFO_LINES: i32 = 2;
pub(super) const MAP_ROWS: i32 = INFO_LINES + HEIGHT + 2;
/// Size of what brings the map back, large enough for a finger.
const TAB: [i32; 2] = [6, 5];
/// Side of a cell in world units.
const SCALE: f32 = 48.0;
/// Buildings that cover fewer cells are left out.
const MIN_FOOTPRINT: usize = 2;
/// Buildings that a thread looks at in one go.
const BUILDINGS: usize = 16;

const LAVA: usize = 5;
/// Colors of the terminal palette.
const GREY: u8 = 0x07;
const DARK: u8 = 0x08;
const TEAL: u8 = 0x2F;
const RED: u8 = 0xC4;
const ARROW: u8 = 0xFE;
const BRIGHT: u8 = 0xFF;

/// One value for each cell of the map, the lower row first.
type Cells = [bool; (WIDTH * HEIGHT) as usize];
const NOTHING: Cells = [false; (WIDTH * HEIGHT) as usize];
/// Columns and rows of the map.
type Area = [Range<i32>; 2];

pub(super) struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                draw_minimap.run_if(|ui: Res<UiState>| ui.show_minimap),
                draw_tab.run_if(|ui: Res<UiState>| !ui.show_minimap),
            )
                .in_set(UiSet::Minimap)
                .run_if(|ui: Res<UiState>| !ui.clean_view && !ui.show_inventory),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_minimap(
    mut cells: ResMut<UiCells>,
    local: Res<LocalVitals>,
    remotes: Res<RemoteActors>,
    markers: Res<MapMarkers>,
    camera: Res<GameCamera>,
    water: Res<WaterConfig>,
    terrain: Res<RuntimeTerrain>,
    materials: Option<Res<RuntimeMaterials>>,
    world: Res<RuntimeWorld>,
    meshes: Res<MeshRegistry>,
    mut areas: ResMut<UiAreas>,
    ui: Res<UiState>,
) {
    let Some(materials) = materials else {
        return;
    };
    let map = Minimap {
        local: &local,
        zoom: camera.zoom,
        planet: camera.planet.as_ref(),
        actors: &remotes.0,
        markers: &markers.0,
        water: water.water_z,
        terrain: &terrain,
        materials: &materials.0,
        world: &world,
        meshes: &meshes.loaded,
    };
    map.paint(&mut cells);
    if fits(&cells) {
        let left = cells.width() - WIDTH - 2;
        let height = MAP_ROWS;
        areas.add(UiTarget::Minimap, left, 0, WIDTH + 2, height);
        if ui.has_touch {
            let text = "< SWIPE TO HIDE >";
            let x = left + 1 + (WIDTH - text.len() as i32) / 2;
            cells.label(x, height - 1, text, WHITE, BLACK);
        }
    }
}

/// Whether the grid is large enough for the map.
fn fits(cells: &UiCells) -> bool {
    cells.width() >= WIDTH + 10 && cells.height() >= HEIGHT + INFO_LINES + 6
}

/// What stands in the corner while the map is away.
fn draw_tab(mut cells: ResMut<UiCells>, mut areas: ResMut<UiAreas>) {
    if !fits(&cells) {
        return;
    }
    let [width, height] = TAB;
    let [left, bottom] = [cells.width() - width, INFO_LINES];
    super::touch::paint_button(&mut cells, [left, bottom], TAB, &["MAP"], TEAL);
    areas.add(UiTarget::MinimapTab, left, bottom, width, height);
}

/// What the map shows.
pub struct Minimap<'a> {
    pub local: &'a LocalVitals,
    pub zoom: f32,
    /// Set where the map covers a sphere. Then the directions are those of the player.
    pub planet: Option<&'a Planet>,
    pub actors: &'a [RemoteActor],
    pub markers: &'a [MapMarker],
    /// Raw height of the water.
    pub water: f32,
    pub terrain: &'a RuntimeTerrain,
    pub materials: &'a [Material],
    pub world: &'a RuntimeWorld,
    pub meshes: &'a HashMap<String, AkmMesh>,
}

impl Minimap<'_> {
    /// Draw the map, unless the grid is too small.
    pub fn paint(&self, cells: &mut UiCells) {
        if !fits(cells) {
            return;
        }
        let left = cells.width() - WIDTH - 1;
        let bottom = 1 + INFO_LINES;

        let [x, y, z] = self.local.pos;
        let (yaw, dir) = (self.local.yaw, self.local.dir);
        let place = format!("pos {x:.2} {y:.2} {z:.2}");
        let view = format!("yaw {yaw:.1} dir {dir:.1} zm {:.2}", self.zoom);
        cells.mini_text(left, 0, place, GREY, 0, WIDTH);
        cells.mini_text(left, 1, view, GREY, 0, WIDTH);

        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let (gl, fg, bk) = self.ground([x, y]);
                cells.put(left + x, bottom + y, gl, fg, bk);
            }
        }
        let footprints = self.footprints();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if let Some((gl, fg, bk)) = building(&footprints, [x, y]) {
                    cells.put(left + x, bottom + y, gl, fg, bk);
                }
            }
        }
        self.paint_markers(cells, [left, bottom]);
        self.paint_actors(cells, [left, bottom]);
        paint_border(cells, [left, bottom]);
    }

    /// Glyph and colors of the ground.
    fn ground(&self, [x, y]: [i32; 2]) -> (u8, u8, u8) {
        let patch_size = VISUAL_CELLS as f32;
        let way = [x - CENTER[0], y - CENTER[1]].map(|cells| cells as f32 * SCALE);
        let pos = match self.planet {
            Some(planet) => planet.ahead(way),
            None => [0, 1].map(|axis| self.local.pos[axis] + way[axis]),
        };
        let at = |world: f32| {
            let patch = (world / patch_size).floor() as i32;
            (patch, world.rem_euclid(patch_size) as usize % VISUAL_CELLS)
        };
        let [(patch_x, x), (patch_y, y)] = pos.map(at);
        let Some(patch) = self.terrain.get_patch_at(patch_x, patch_y) else {
            return (b' ', DARK, 0);
        };
        let height = patch.height[y / 2][x / 2];
        if (height as f32) < self.water {
            return (b'~', color([40, 100, 200]), color([0, 25, 80]));
        }
        let material = (patch.visual[y][x] & 0xFF) as usize;
        if material == LAVA {
            return (b'*', color([255, 80, 80]), color([80, 0, 0]));
        }
        let shade = &self.materials[material].shade[0][8];
        let elevation = ((height as i32 - self.water as i32) >> 13).clamp(0, 3);
        let bk = shade.bg.map(|v| v.saturating_add(elevation as u8 * 10));
        let is_text = (b' '..127).contains(&shade.gl);
        let gl = if is_text { shade.gl } else { b'.' };
        (gl, color(shade.fg), color(bk))
    }

    /// The cells under buildings.
    fn footprints(&self) -> Cells {
        // On a sphere buildings from farther away on the map can be near.
        let reach = if self.planet.is_some() { 2.0 } else { 1.0 };
        let [min, max] = [-reach, reach].map(|side| {
            [0, 1].map(|axis| {
                self.local.pos[axis] as f64 + side * (CENTER[axis] as f32 * SCALE) as f64
            })
        });
        let mut buildings = Vec::new();
        for instance in &self.world.instances {
            let RuntimeInstance::Mesh {
                mesh_id, tm, bbox, ..
            } = instance
            else {
                continue;
            };
            let is_outside =
                bbox[1] < min[0] || bbox[0] > max[0] || bbox[3] < min[1] || bbox[2] > max[1];
            if is_outside || !instance.is_visible() {
                continue;
            }
            let bounds = self.planet.is_none().then(|| {
                let [x0, x1, y0, y1, ..] = *bbox;
                cells_inside([[x0, x1], [y0, y1]], self.local.pos)
            });
            if bounds.as_ref().is_some_and(|b| count(b) < MIN_FOOTPRINT) {
                continue;
            }
            if let Some(mesh) = self.meshes.get(mesh_id) {
                buildings.push((mesh, tm, bounds));
            }
        }
        let mut parts: Vec<_> = buildings
            .chunks(BUILDINGS)
            .map(|buildings| (buildings, NOTHING))
            .collect();
        par_each(&mut parts, |(buildings, occupied)| {
            for (mesh, tm, bounds) in *buildings {
                let is_known = |[columns, rows]: &Area| {
                    let mut cells = rows
                        .clone()
                        .flat_map(|y| columns.clone().map(move |x| [x, y]));
                    cells.all(|cell| occupied[index(cell)])
                };
                if bounds.as_ref().is_some_and(is_known) {
                    continue;
                }
                let mut covered = NOTHING;
                self.footprint(mesh, tm, &mut covered);
                if covered.iter().filter(|&&c| c).count() >= MIN_FOOTPRINT {
                    add(occupied, &covered);
                }
            }
        });
        let mut occupied = NOTHING;
        for (_, part) in &parts {
            add(&mut occupied, part);
        }
        occupied
    }

    /// Mark the cells whose middle is below a mesh.
    fn footprint(&self, mesh: &AkmMesh, tm: &[f64; 16], covered: &mut Cells) {
        let Some(planet) = self.planet else {
            return cover_flat(mesh, tm, self.local.pos, covered);
        };
        let place = |v: &AkmVertex| {
            let way = planet.way_to(transform(tm, v).map(|v| v as f32));
            to_cells(way.map(f64::from))
        };
        let corners: Vec<_> = mesh.vertices.iter().map(place).collect();
        for face in &mesh.faces {
            cover(face.indices.map(|i| corners[i as usize]), covered);
        }
    }

    /// Cell of a position, if it is on the map.
    fn cell(&self, x: f32, y: f32) -> Option<[i32; 2]> {
        let [east, north] = match self.planet {
            Some(planet) => planet.way_to([x, y]),
            None => [x - self.local.pos[0], y - self.local.pos[1]],
        };
        let cell = [
            CENTER[0] + (east / SCALE) as i32,
            CENTER[1] + (north / SCALE) as i32,
        ];
        is_on_map(cell).then_some(cell)
    }

    /// Draw the places. Their labels stand directly right of the glyph or, if there is no
    /// room, left of it, else they are left out. Near places come first.
    fn paint_markers(&self, cells: &mut UiCells, [left, bottom]: [i32; 2]) {
        let mut taken = [false; (WIDTH * HEIGHT) as usize];
        let mut drawn = taken;
        let mut visible: Vec<_> = self
            .markers
            .iter()
            .filter_map(|marker| Some((marker, self.cell(marker.pos[0], marker.pos[1])?)))
            .collect();
        for &(_, cell) in &visible {
            taken[index(cell)] = true;
        }
        for y in CENTER[1] - 1..=CENTER[1] + 1 {
            for x in CENTER[0] - 1..=CENTER[0] + 1 {
                taken[index([x, y])] = true;
            }
        }
        visible.sort_by_key(|(marker, [x, y])| {
            let is_station = matches!(&marker.name[..], b"home_start" | b"numabe_station");
            let [dx, dy] = [x - CENTER[0], y - CENTER[1]];
            (!is_station, dx * dx + dy * dy)
        });
        for (marker, [x, y]) in visible {
            if std::mem::replace(&mut drawn[index([x, y])], true) {
                continue;
            }
            cells.put(left + x, bottom + y, marker.glyph, marker.fg, BLACK);

            let mut label = marker_label(marker);
            // The labels of places with the glyph P repeat it.
            if label.len() > 1 && label[0] == b'P' && marker.glyph == b'P' {
                label.remove(0);
            }
            let label = shorten(label);
            let length = label.len() as i32;
            let is_free = |start: i32| {
                start >= 0
                    && start + length <= WIDTH
                    && (start..start + length).all(|x| !taken[index([x, y])])
            };
            if let Some(start) = [x + 1, x - length].into_iter().find(|&x| is_free(x)) {
                for x in start..start + length {
                    taken[index([x, y])] = true;
                }
                cells.label(left + start, bottom + y, label, marker.fg, BLACK);
            }
        }
    }

    /// Draw the others and the player.
    fn paint_actors(&self, cells: &mut UiCells, [left, bottom]: [i32; 2]) {
        let mut dot = |[x, y]: [i32; 2], gl: u8, fg: u8| {
            if let Some(cell) = cells.cell_mut(left + x, bottom + y) {
                (cell.gl, cell.fg) = (gl, fg);
            }
        };
        let is_player = |actor: &&RemoteActor| actor.kind == ActorKind::Player;
        let creatures = self.actors.iter().filter(|a| !is_player(a));
        let players = self.actors.iter().filter(is_player);
        for actor in creatures.chain(players.filter(|a| a.is_alive)) {
            if let Some(cell) = self.cell(actor.pos[0], actor.pos[1]) {
                match actor.kind {
                    ActorKind::Enemy => dot(cell, b'*', RED),
                    ActorKind::Player | ActorKind::Creature => dot(cell, b'o', TEAL),
                }
            }
        }
        let [x, y] = CENTER;
        let (offset, arrow) = facing(self.local.dir);
        dot([x + offset[0], y + offset[1]], arrow, ARROW);
        cells.put(left + x, bottom + y, b'@', BRIGHT, 0);
    }
}

/// Horizontal place of a vertex in the world.
#[inline(always)]
fn transform(tm: &[f64; 16], v: &AkmVertex) -> [f64; 2] {
    let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
    [0, 1].map(|axis| tm[axis] * x + tm[4 + axis] * y + tm[8 + axis] * z + tm[12 + axis])
}

/// A way from the player in cells, with the middle of the lower left cell at zero.
#[inline(always)]
fn to_cells(way: [f64; 2]) -> [f64; 2] {
    [0, 1].map(|axis| way[axis] / SCALE as f64 + CENTER[axis] as f64 - 0.5)
}

/// The cells of a flat map with their middle inside of world bounds, or slightly beside them.
#[inline(always)]
fn cells_inside(bounds: [[f64; 2]; 2], player: [f32; 3]) -> Area {
    let range = |axis: usize, size: i32| {
        let [first, last] = bounds[axis]
            .map(|side| (side - player[axis] as f64) / SCALE as f64 + CENTER[axis] as f64 - 0.5);
        let first = (first - 1e-3).ceil().max(0.0) as i32;
        let last = (last + 1e-3).floor().min((size - 1) as f64) as i32;
        first..last + 1
    };
    [range(0, WIDTH), range(1, HEIGHT)]
}

vectorized! {
    /// [`Minimap::footprint`] on a flat map.
    fn cover_flat(mesh: &AkmMesh, tm: &[f64; 16], player: [f32; 3], covered: &mut Cells) {
        for (faces, group) in mesh.faces.chunks(FACES_PER_GROUP).zip(&mesh.groups) {
            let bounds = [0, 1].map(|axis| {
                let mut sum = [tm[12 + axis]; 2];
                for (i, sides) in group.bounds.iter().enumerate() {
                    let [a, b] = sides.map(|side| tm[4 * i + axis] * side as f64);
                    sum = [sum[0] + a.min(b), sum[1] + a.max(b)];
                }
                sum
            });
            if count(&cells_inside(bounds, player)) == 0 {
                continue;
            }
            for face in faces {
                let corners = face.indices.map(|i| {
                    let world = transform(tm, &mesh.vertices[i as usize]);
                    to_cells([0, 1].map(|axis| world[axis] - player[axis] as f64))
                });
                cover(corners, covered);
            }
        }
    }
}

/// Mark the cells whose middle is in a triangle.
#[inline(always)]
fn cover(corners: [[f64; 2]; 3], covered: &mut Cells) {
    // Few of the triangles contain the middle of a cell.
    let range = |axis: usize, size: i32| {
        let [a, b, c] = corners.map(|corner| corner[axis]);
        let first = a.min(b).min(c).ceil().max(0.0) as i32;
        let last = a.max(b).max(c).floor().min((size - 1) as f64) as i32;
        first..last + 1
    };
    let columns = range(0, WIDTH);
    if columns.is_empty() {
        return;
    }
    for y in range(1, HEIGHT) {
        for x in columns.clone() {
            if is_in_triangle([x as f64, y as f64], corners) {
                covered[index([x, y])] = true;
            }
        }
    }
}

#[inline(always)]
fn count([columns, rows]: &Area) -> usize {
    columns.len() * rows.len()
}

fn add(all: &mut Cells, more: &Cells) {
    for (all, more) in all.iter_mut().zip(more) {
        *all |= more;
    }
}

#[inline(always)]
fn index([x, y]: [i32; 2]) -> usize {
    (y * WIDTH + x) as usize
}

fn is_on_map([x, y]: [i32; 2]) -> bool {
    (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y)
}

/// Nearest color of the color cube.
fn color(rgb: [u8; 3]) -> u8 {
    let [r, g, b] = rgb.map(|v| ((v as u32 + 25) / 51) as u8);
    16 + 36 * r + 6 * g + b
}

#[inline(always)]
fn is_in_triangle([px, py]: [f64; 2], [a, b, c]: [[f64; 2]; 3]) -> bool {
    let side = |p: [f64; 2], q: [f64; 2]| (px - q[0]) * (p[1] - q[1]) - (p[0] - q[0]) * (py - q[1]);
    let sides = [side(a, b), side(b, c), side(c, a)];
    !(sides.iter().any(|&s| s < 0.0) && sides.iter().any(|&s| s > 0.0))
}

/// Glyph and colors of a building: its outline and a plain inside.
fn building(footprints: &Cells, [x, y]: [i32; 2]) -> Option<(u8, u8, u8)> {
    let is_covered = |cell: [i32; 2]| is_on_map(cell) && footprints[index(cell)];
    if !is_covered([x, y]) {
        return None;
    }
    let is_level = is_covered([x - 1, y]) && is_covered([x + 1, y]);
    let is_upright = is_covered([x, y - 1]) && is_covered([x, y + 1]);
    let gl = match (is_upright, is_level) {
        (true, true) => return Some((b' ', color([110, 70, 25]), color([72, 45, 15]))),
        (false, false) => b'+',
        (false, true) => b'-',
        (true, false) => b'|',
    };
    Some((gl, color([220; 3]), color([20; 3])))
}

fn paint_border(cells: &mut UiCells, [left, bottom]: [i32; 2]) {
    let mut line = |x: i32, y: i32, gl: u8| {
        if let Some(cell) = cells.cell_mut(x, y) {
            (cell.gl, cell.fg) = (gl, GREY);
        }
    };
    for x in left - 1..=left + WIDTH {
        line(x, bottom - 1, b'-');
        line(x, bottom + HEIGHT, b'-');
    }
    for y in bottom..bottom + HEIGHT {
        line(left - 1, y, b'|');
        line(left + WIDTH, y, b'|');
    }
}

/// Where the arrow for a direction stands relative to the player, and its glyph.
fn facing(dir: f32) -> ([i32; 2], u8) {
    let (sin, cos) = dir.to_radians().sin_cos();
    let offset = [(sin * 2.0).round() as i32, -cos.round() as i32];
    let glyph = match offset {
        [x, y] if x.abs() > y.abs() => b"<>"[(x > 0) as usize],
        [_, y] => b"v^"[(y > 0) as usize],
    };
    (offset, glyph)
}

/// The text of a place: its label or else its name. Numbered buildings have none.
fn marker_label(marker: &MapMarker) -> Vec<u8> {
    const BUILDING: u8 = 1;
    let mut name = &marker.name[..];
    // Copies of an object are called `name.001`.
    if let Some(dot) = name.len().checked_sub(4)
        && name[dot] == b'.'
        && name[dot + 1..].iter().all(u8::is_ascii_digit)
    {
        name = &name[..dot];
    }
    let number = name.strip_prefix(b"Building_").unwrap_or_default();
    let is_numbered = !number.is_empty() && number.iter().all(u8::is_ascii_digit);
    if marker.kind == BUILDING && is_numbered {
        return Vec::new();
    }
    if !marker.label.is_empty() {
        return marker.label.clone();
    }
    let words = name.split(|c| b"_- \t\n\r".contains(c));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(&b' ')
}

/// Cut a label that is wider than the map.
fn shorten(mut label: Vec<u8>) -> Vec<u8> {
    if label.len() > WIDTH as usize {
        label.truncate(WIDTH as usize - 3);
        label.extend(b"...");
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_points_where_the_player_looks() {
        assert_eq!(facing(0.0), ([0, -1], b'v'));
        assert_eq!(facing(20.0), ([1, -1], b'v'));
        assert_eq!(facing(45.0), ([1, -1], b'v'));
        assert_eq!(facing(90.0), ([2, 0], b'>'));
        assert_eq!(facing(170.0), ([0, 1], b'^'));
        assert_eq!(facing(270.0), ([-2, 0], b'<'));
    }

    #[test]
    fn places_are_named_by_label_or_name() {
        let label = |name: &str, label: &str, kind| {
            let marker = MapMarker {
                name: name.into(),
                label: label.into(),
                kind,
                ..default()
            };
            String::from_utf8(marker_label(&marker)).unwrap()
        };
        assert_eq!(label("Building_12.001", "Shop", 1), "");
        assert_eq!(label("Building_12", "", 0), "Building 12");
        assert_eq!(label("Old__mill-east.002", "", 1), "Old mill east");
        assert_eq!(label("a.0012", "", 0), "a.0012");
        assert_eq!(label("mill", "Mill", 1), "Mill");
    }
}
