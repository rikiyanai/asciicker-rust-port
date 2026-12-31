//! Draws the world into the sample buffer: the terrain, the meshes, the shadow of the player and
//! what the water mirrors.
//!
//! Everything is projected first. Then every band of rows is drawn from start to end, in the
//! order of the C++ engine, so the result does not depend on the threads. The mirrored world
//! follows in a second round, because it is only needed where water can be seen.

use std::time::Duration;

use bevy::platform::time::Instant;

use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use crate::render::assembly::MeshRegistry;
use crate::render::camera::GameCamera;
use crate::render::material::Material;
use crate::render::math::mat4_mul_vec4;
use crate::render::mesh_shader::{MeshInstance, MeshTask, ProjectedMesh};
use crate::render::parallel::{band_rows, par_each};
use crate::render::quantize::rgb888_to_rgb555;
use crate::render::sample_buffer::{Sample, SampleBuffer, spare_bits};
use crate::render::simd::vectorized;
use crate::render::terrain_shader::ProjectedPatch;
use crate::terrain::RuntimeTerrain;
use crate::terrain::patch_runtime::RuntimePatch;
use crate::world::RuntimeWorld;
use crate::world::instance::RuntimeInstance;

/// Patches that a thread projects at once.
const PATCHES: usize = 64;

/// What there is to draw.
pub struct Scene<'a> {
    pub camera: &'a GameCamera,
    /// Where the shadow of the player is. The same camera, unless the picture glides.
    pub shadow: &'a GameCamera,
    pub terrain: &'a RuntimeTerrain,
    pub world: &'a RuntimeWorld,
    pub mesh_registry: &'a MeshRegistry,
    /// Meshes that do not belong to the map.
    pub placed: &'a [MeshInstance<'a>],
    /// Without them the player has no shadow.
    pub materials: Option<&'a [Material]>,
    /// Water surface height, or -inf without water.
    pub water: f32,
}

/// How long the parts of a frame or a band took.
#[derive(Default)]
pub struct SceneTiming {
    pub project: Duration,
    pub clear: Duration,
    pub terrain: Duration,
    pub meshes: Duration,
    pub shadow: Duration,
    /// On a sphere, the water itself.
    pub reflection: Duration,
}

impl SceneTiming {
    /// A frame whose bands were drawn side by side in the time `raster`. Each part counts by its
    /// share of that.
    pub fn of_bands(project: Duration, raster: Duration, bands: &[Band]) -> Self {
        let parts = |t: &Self| [t.clear, t.terrain, t.meshes, t.shadow, t.reflection];
        let mut sums = [Duration::ZERO; 5];
        for band in bands {
            for (sum, part) in sums.iter_mut().zip(parts(&band.timing)) {
                *sum += part;
            }
        }
        let all = sums.iter().sum::<Duration>().as_secs_f64().max(1e-9);
        let [clear, terrain, meshes, shadow, reflection] =
            sums.map(|sum| raster.mul_f64(sum.as_secs_f64() / all));
        Self {
            project,
            clear,
            terrain,
            meshes,
            shadow,
            reflection,
        }
    }
}

pub(super) fn scenery(name: &str) -> bool {
    name.contains("tree") || name.contains("canopy") || name.ends_with("toy_rocket_ship.akm")
}

// Sample coordinates relative to the camera target at the player's feet.
pub(super) fn aperture(x: i32, y: i32) -> bool {
    x * x * 2 + (y - 10) * (y - 10) <= 225
}

#[cfg(test)]
#[test]
fn opening_covers_body_but_preserves_surroundings() {
    assert!(scenery("legacy-x1-tree.xp") && scenery("toy_rocket_ship.akm"));
    assert!(!scenery("stone-wall.akm") && !scenery("block.xp"));
    assert!(aperture(0, 0) && aperture(5, 20));
    assert!(!aperture(12, 10) && !aperture(0, -6));
}

// Keep the block outline and its tap target while exposing the player.
// Coordinates are in samples (two per cell), relative to the feet.
pub(super) fn body_opening(x: i32, y: i32) -> bool {
    (-2..=18).contains(&y) && x.abs() <= if y >= 13 { 4 } else { 6 }
}

#[test]
fn block_window_exposes_feet_and_head_but_keeps_the_outline() {
    assert!(body_opening(0, 0) && body_opening(-4, 16));
    assert!(body_opening(6, 10) && !body_opening(7, 10));
    assert!(!body_opening(0, -3) && !body_opening(0, 19));
}

/// Memory that the next frame uses again.
#[derive(Default)]
pub struct SceneMemory {
    patches: [Vec<Option<ProjectedPatch<'static>>>; 2],
    meshes: [Vec<ProjectedMesh>; 2],
}

/// The world as one camera sees it.
struct View<'a> {
    camera: &'a GameCamera,
    /// Whether the camera is mirrored by the water.
    is_reflection: bool,
    visible_patches: Vec<&'a RuntimePatch>,
    cutaways: Vec<usize>,
    visible_meshes: Vec<MeshInstance<'a>>,
    patches: Vec<Option<ProjectedPatch<'a>>>,
    /// The first ones belong to `visible_meshes`.
    meshes: Vec<ProjectedMesh>,
}

impl<'a> View<'a> {
    /// With `only_lines`, the meshes that have lines and nothing else.
    fn find_visible(&mut self, scene: &Scene<'a>, only_lines: bool) {
        let planes = self.camera.planes_above_water(scene.water);
        let patches = &mut self.visible_patches;
        if !only_lines {
            scene
                .terrain
                .query_visible(&planes, |patch| patches.push(patch));
        }
        for instance in scene.world.query_visible(&planes) {
            if let RuntimeInstance::Mesh { mesh_id, tm, .. } = instance
                && let Some(mesh) = scene.mesh_registry.loaded.get(mesh_id)
            {
                if !self.is_reflection && scenery(mesh_id) {
                    self.cutaways.push(self.visible_meshes.len());
                }
                self.visible_meshes.push((mesh, tm));
            }
        }
        self.visible_meshes.extend(scene.placed);
        if only_lines {
            self.visible_meshes
                .retain(|(mesh, _)| !mesh.edges.is_empty());
        }
        self.patches
            .resize_with(self.visible_patches.len(), || None);
        if self.meshes.len() < self.visible_meshes.len() {
            let count = self.visible_meshes.len();
            self.meshes.resize_with(count, ProjectedMesh::default);
        }
    }

    fn project(&mut self, size: [i32; 2]) {
        let (camera, is_reflection) = (self.camera, self.is_reflection);
        let patches = self.visible_patches.chunks(PATCHES);
        let patches = patches.zip(self.patches.chunks_mut(PATCHES));
        let mut tasks: Vec<_> = patches
            .map(|(patches, out)| Projection::Patches(patches, out))
            .collect();
        let mut mesh_tasks = Vec::new();
        for (&mesh, out) in self.visible_meshes.iter().zip(&mut self.meshes) {
            out.first_tasks(mesh, &mut mesh_tasks);
        }
        tasks.extend(mesh_tasks.into_iter().map(Projection::Mesh));
        par_each(&mut tasks, |task| run(task, camera, size, is_reflection));
        drop(tasks);

        let mut mesh_tasks = Vec::new();
        for (&mesh, out) in self.visible_meshes.iter().zip(&mut self.meshes) {
            out.last_tasks(mesh, &mut mesh_tasks);
        }
        let mut tasks: Vec<_> = mesh_tasks.into_iter().map(Projection::Mesh).collect();
        par_each(&mut tasks, |task| run(task, camera, size, is_reflection));
    }
}

/// Something to project to the screen.
enum Projection<'v, 'a> {
    Patches(&'v [&'a RuntimePatch], &'v mut [Option<ProjectedPatch<'a>>]),
    Mesh(MeshTask<'v, 'a>),
}

vectorized! {
    fn run(
        task: &mut Projection<'_, '_>,
        camera: &GameCamera,
        size: [i32; 2],
        is_reflection: bool,
    ) {
        match task {
            Projection::Patches(patches, out) => {
                for (&patch, out) in patches.iter().zip(out.iter_mut()) {
                    *out = ProjectedPatch::new(patch, camera, size[0], size[1]);
                }
            }
            Projection::Mesh(task) => task.run(camera, size, is_reflection),
        }
    }
}

/// Rows of the sample buffer that one thread draws.
pub struct Band<'a> {
    pub first_row: i32,
    pub samples: &'a mut [Sample],
    pub timing: SceneTiming,
    /// Where the band shows water.
    water: Strips,
}

impl<'a> Band<'a> {
    pub fn split(buffer: &'a mut SampleBuffer) -> Vec<Self> {
        let rows = band_rows(buffer.height as usize, 16);
        let bands = buffer.samples.chunks_mut(rows * buffer.width as usize);
        bands
            .enumerate()
            .map(|(i, samples)| Self {
                first_row: (i * rows) as i32,
                samples,
                timing: SceneTiming::default(),
                water: Strips::none(buffer.width as i32),
            })
            .collect()
    }
}

/// Draw the scene on `buffer`, whatever is there. For spheres, `spherical::draw` does this.
pub fn draw(scene: &Scene, buffer: &mut SampleBuffer, memory: &mut SceneMemory) -> SceneTiming {
    let size = [buffer.width as i32, buffer.height as i32];
    let has_water = scene.water > f32::NEG_INFINITY;
    let mirrored = has_water.then(|| scene.camera.reflected(scene.water));
    let mut bands = Band::split(buffer);
    let (mut project, mut raster) = (Duration::ZERO, Duration::ZERO);
    for (i, camera) in [Some(scene.camera), mirrored.as_ref()]
        .into_iter()
        .flatten()
        .enumerate()
    {
        let start = Instant::now();
        let is_reflection = i == 1;
        let mut view = View {
            camera,
            is_reflection,
            visible_patches: Vec::new(),
            cutaways: Vec::new(),
            visible_meshes: Vec::new(),
            patches: emptied(std::mem::take(&mut memory.patches[i])),
            meshes: std::mem::take(&mut memory.meshes[i]),
        };
        // Lines of meshes are mirrored even where there is no water.
        let only_lines = is_reflection && bands.iter().all(|band| band.water.are_closed());
        view.find_visible(scene, only_lines);
        view.project(size);
        project += start.elapsed();

        let start = Instant::now();
        if !(only_lines && view.visible_meshes.is_empty()) {
            par_each(&mut bands, |band| draw_band(scene, &view, size[0], band));
        }
        raster += start.elapsed();
        memory.patches[i] = emptied(view.patches);
        memory.meshes[i] = view.meshes;
    }
    SceneTiming::of_bands(project, raster, &bands)
}

vectorized! {
    fn draw_band(scene: &Scene<'_>, view: &View<'_>, buf_w: i32, band: &mut Band<'_>) {
        let rows = band.first_row..band.first_row + band.samples.len() as i32 / buf_w;
        let mut start = Instant::now();
        let mut lap = |time: &mut Duration| {
            let now = Instant::now();
            *time += now - start;
            start = now;
        };
        if !view.is_reflection {
            band.samples.fill(Sample::clear_state());
            lap(&mut band.timing.clear);
        }
        let all = Strips::all(buf_w);
        let strips = if view.is_reflection { &band.water } else { &all };
        for patch in view.patches.iter().flatten() {
            if strips.touch(&patch.columns) {
                patch.draw_rows(
                    band.samples,
                    buf_w,
                    rows.clone(),
                    scene.water,
                    view.is_reflection,
                );
            }
        }
        if !view.is_reflection {
            lap(&mut band.timing.terrain);
        }
        // Save the player window only under decorations and player blocks.
        // The appended meshes are placed blocks and the live preview.
        let first_block = view.visible_meshes.len().saturating_sub(scene.placed.len());
        let mut cutaways = view.cutaways.iter().copied().peekable();
        let mut under = Vec::new();
        for (index, mesh) in view.meshes[..view.visible_meshes.len()].iter().enumerate() {
            let block = !view.is_reflection && index >= first_block;
            if block || cutaways.next_if_eq(&index).is_some() {
                let [cx, cy] = view.camera.view_ofs.map(|v| v as i32);
                for y in rows.start.max(cy - 5)..rows.end.min(cy + 26) {
                    for x in (cx - 11).max(0)..(cx + 12).min(buf_w) {
                        let open = if block { body_opening } else { aperture };
                        if open(x - cx, y - cy) {
                            let i = ((y - rows.start) * buf_w + x) as usize;
                            under.push((i, band.samples[i]));
                        }
                    }
                }
            }
            mesh.draw_rows(
                band.samples,
                buf_w,
                rows.clone(),
                scene.water,
                view.is_reflection,
                strips,
            );
            for (i, behind) in under.drain(..) {
                if band.samples[i].height > view.camera.pos[2] {
                    band.samples[i] = behind;
                }
            }
        }
        if view.is_reflection {
            lap(&mut band.timing.reflection);
            return;
        }
        lap(&mut band.timing.meshes);
        if let Some(materials) = scene.materials {
            draw_player_shadow(band.samples, buf_w, band.first_row, scene.shadow, materials);
        }
        lap(&mut band.timing.shadow);
        if scene.water > f32::NEG_INFINITY {
            let shore = scene.water + HEIGHT_SCALE as f32 / 8.0;
            band.water = Strips::below(band.samples, buf_w, shore);
            lap(&mut band.timing.reflection);
        }
    }
}

/// Upright strips of a band, and which of them can still change.
pub(super) struct Strips {
    width: i32,
    open: u64,
}

impl Strips {
    pub fn all(buf_w: i32) -> Self {
        Self {
            width: (buf_w + 63) / 64,
            open: u64::MAX,
        }
    }

    pub fn none(buf_w: i32) -> Self {
        Self {
            open: 0,
            ..Self::all(buf_w)
        }
    }

    /// The strips that have samples below `height`.
    #[inline(always)]
    pub fn below(samples: &[Sample], buf_w: i32, height: f32) -> Self {
        let mut strips = Self::none(buf_w);
        for row in samples.chunks_exact(buf_w as usize) {
            for (i, strip) in row.chunks(strips.width as usize).enumerate() {
                if strips.open >> i & 1 == 0 && strip.iter().any(|s| s.height < height) {
                    strips.open |= 1 << i;
                }
            }
        }
        strips
    }

    pub fn are_closed(&self) -> bool {
        self.open == 0
    }

    /// Whether something in these screen columns touches an open strip.
    #[inline(always)]
    pub fn touch(&self, columns: &std::ops::Range<i32>) -> bool {
        let first = (columns.start.max(0) / self.width).min(63);
        let last = ((columns.end - 1).max(0) / self.width).min(63);
        self.open & (u64::MAX << first) & (u64::MAX >> (63 - last)) != 0
    }
}

/// Darken the ground below the player. `samples` begin at `first_row`.
///
/// Port of stage 4 of the C++ renderer.
#[inline(always)]
fn draw_player_shadow(
    samples: &mut [Sample],
    buf_w: i32,
    first_row: i32,
    camera: &GameCamera,
    materials: &[Material],
) {
    let center = (buf_w - 4) / 2 + 1 + camera.scene_shift[0] * 2;
    // Up to a cell beside the middle if the picture glides.
    let reach = if camera.glides { 7 } else { 5 };
    let left = (center - reach).max(0);
    let right = (center + reach).min(buf_w - 1);
    let player_z = camera.pos[2];
    let hc = HEIGHT_CELLS as f64;

    for (y, row) in (first_row..).zip(samples.chunks_exact_mut(buf_w as usize)) {
        for x in left..=right {
            let sample = &mut row[x as usize];
            if (sample.height - player_z).abs() > 64.0 {
                continue;
            }

            let world = mat4_mul_vec4(
                &camera.inv_tm,
                [x as f64, y as f64, sample.height as f64, 1.0],
            );
            let dx = world[0] / hc - camera.pos[0] as f64;
            let dy = world[1] / hc - camera.pos[1] as f64;
            let sq_xy = dx * dx + dy * dy;
            if sq_xy > 2.0 {
                continue;
            }

            let mut dz = (2.0 * (player_z as f64 - sample.height as f64) + 2.0 * sq_xy) as i32;
            if dz < 180 {
                dz = 180;
            }
            if dz > 180 {
                dz = 255;
            }

            if sample.is_mesh() {
                sample.diffuse = ((sample.diffuse as u16 * dz as u16) / 255) as u8;
                continue;
            }

            let Some(material) = materials.get((sample.visual & 0x00FF) as usize) else {
                continue;
            };
            // C++ takes the shade from the material word, not from the light.
            let shade = ((sample.visual >> 8) & 0x7F).min(15) as usize;
            let [r, g, b] = material.shade[1][shade].bg;
            sample.visual = rgb888_to_rgb555(r, g, b);
            sample.spare |= spare_bits::MESH_FLAG;
            sample.spare &= !(spare_bits::GRID | spare_bits::WIREFRAME);
            sample.diffuse = dz as u8;
        }
    }
}

/// An empty vector with the memory of `used`, for items that borrow something else.
fn emptied<T, U>(mut used: Vec<T>) -> Vec<U> {
    used.clear();
    used.into_iter().map(|_| -> U { unreachable!() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::material::test_materials;

    /// The shadow on one sample at the feet of the player.
    fn shade(sample: Sample) -> Sample {
        let mut buf = SampleBuffer::new(10, 8);
        let mut camera = GameCamera::default();
        camera.update(buf.width as f64, buf.height as f64);
        let (x, y) = (11, buf.height / 2);
        *buf.sample_at_mut(x, y) = Sample {
            height: camera.pos[2],
            ..sample
        };
        draw_player_shadow(
            &mut buf.samples,
            buf.width as i32,
            0,
            &camera,
            &test_materials(),
        );
        *buf.sample_at(x, y)
    }

    #[test]
    fn the_player_darkens_meshes() {
        let sample = shade(Sample {
            visual: 0x7FFF,
            diffuse: 255,
            spare: spare_bits::MESH_FLAG,
            height: 0.0,
        });
        assert!(sample.diffuse < 255);
    }

    #[test]
    fn shadow_on_terrain_has_a_color_instead_of_a_material() {
        let sample = shade(Sample {
            visual: 1,
            diffuse: 200,
            spare: spare_bits::GRID | spare_bits::WIREFRAME,
            height: 0.0,
        });
        assert_ne!(sample.visual, 1);
        assert!(sample.is_mesh());
        assert_eq!(sample.spare & (spare_bits::GRID | spare_bits::WIREFRAME), 0);
    }

    #[test]
    fn strips_are_open_where_something_is_low() {
        let buf_w = 964;
        let mut samples = vec![Sample::clear_state(); 2 * buf_w];
        for sample in &mut samples {
            sample.height = 100.0;
        }
        assert!(!Strips::below(&samples, buf_w as i32, 57.0).touch(&(0..964)));
        samples[buf_w + 500].height = 55.0;
        let strips = Strips::below(&samples, buf_w as i32, 57.0);
        for (columns, expected) in [
            (0..964, true),
            (500..501, true),
            (-50..501, true),
            (400..450, false),
            (520..2000, false),
        ] {
            assert_eq!(strips.touch(&columns), expected, "{columns:?}");
        }
        assert!(Strips::all(buf_w as i32).touch(&(0..1)));
    }

    #[test]
    fn emptied_vectors_keep_their_memory() {
        let used: Vec<u64> = Vec::with_capacity(1000);
        let empty: Vec<i64> = emptied(used);
        assert!(empty.is_empty() && empty.capacity() >= 1000);
    }
}
