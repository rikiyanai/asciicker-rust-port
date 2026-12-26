//! Water that falls down the cliffs of the original map into the sea. Ported from
//! `WaterfallSiteField.gd` and `waterfall_cliff_paint.glslinc` of the Y92 repository.
//!
//! The water is painted on the cells of the ground and of the sea, so it always lies on what is
//! drawn there, and whatever stands before it hides it. Along a fall, `s` is the way past the lip
//! in the downhill direction and `u` the way across.

use std::sync::LazyLock;

use bevy::prelude::*;
use serde::Deserialize;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::render::camera::GameCamera;
use crate::render::quantize::rgb2pal;
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sample_buffer::{Sample, spare_bits};
use crate::render::sprite_blit::Canvas;
use crate::render::types::AnsiCell;
use crate::terrain::RuntimeTerrain;

/// `waterfalls.json`, with places on the original map.
static KNOWN: LazyLock<Vec<Fall>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("waterfalls.json")).expect("waterfalls.json")
});

/// A strand is wider than a cell.
const STRAND_WIDTH: f64 = 0.85;
/// World units per second. Water on rock does not get faster than the second one.
const SPEED: [f64; 2] = [1.5, 8.0];
const GRAVITY: f64 = 28.8;
const BANDS_PER_SECOND: f64 = 1.6;
/// Level ground counts this much in the way of the water, which runs slower there.
const LEVEL_WEIGHT: f64 = 2.0;
/// The foam lies this close to the level of the sea.
const POOL_LIFT: f64 = 0.75;
/// Raw height by which the lip may differ from what was measured.
const TOLERANCE: f64 = 2.0;

const FOAM: Rgb = [0.72, 0.94, 1.0];
const WHITE: Rgb = [1.0; 3];
/// Strokes of a dense strand, one after the other.
const FALLING: [u8; 4] = [179, b'|', b'!', b'|'];
const RIPPLE: u8 = b'~';
const DOT: u8 = 250;

type Rgb = [f64; 3];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fall {
    pub name: String,
    /// Where the water leaves the plateau.
    pub lip: [f64; 2],
    /// Degrees counterclockwise from the east.
    pub downhill: f64,
    /// Raw height of the lip.
    top: f64,
    /// From the lip to the sea.
    run: f64,
    /// Length of the stream before the lip.
    lead: f64,
    /// At the lip and at the foot.
    half_width: [f64; 2],
    seed: f64,
    foam_reach: f64,
}

/// The waterfalls of the map that is loaded.
#[derive(Resource, Debug, Default)]
pub struct Waterfalls(pub Vec<Fall>);

/// Something to be painted over a cell.
struct Paint {
    glyph: u8,
    ink: Rgb,
    paper: Rgb,
    ink_share: f64,
    paper_share: f64,
}

/// They are looked for when a map is loaded or its ground is painted, not in every frame.
pub fn plugin(app: &mut App) {
    let has_changed = resource_exists_and_changed::<RuntimeTerrain>;
    app.init_resource::<Waterfalls>()
        .add_systems(Update, find_waterfalls.run_if(has_changed));
}

fn find_waterfalls(terrain: Res<RuntimeTerrain>, mut falls: ResMut<Waterfalls>) {
    *falls = Waterfalls::of(&terrain);
}

impl Waterfalls {
    /// Those whose cliff is there, as other maps have other ground at the same places.
    pub fn of(terrain: &RuntimeTerrain) -> Self {
        let is_there = |fall: &&Fall| {
            let [x, y] = fall.lip;
            let height = terrain.interpolate_height(x, y);
            height.is_some_and(|z| (z * HEIGHT_SCALE as f64 - fall.top).abs() <= TOLERANCE)
        };
        Self(KNOWN.iter().filter(is_there).cloned().collect())
    }

    /// Paints over the ground and the sea, `time` seconds after the start.
    pub fn paint(&self, canvas: &mut Canvas, camera: &GameCamera, water: f32, time: f32) {
        if camera.sphere_view.is_some() {
            return;
        }
        for fall in &self.0 {
            let Some([[left, bottom], [right, top]]) = fall.area(canvas, camera, water) else {
                continue;
            };
            for y in bottom..=top {
                for x in left..=right {
                    let Some((point, is_sea)) = seen(canvas, camera, water, [x, y]) else {
                        continue;
                    };
                    if let Some(paint) = fall.paint(point, is_sea, water.into(), time.into()) {
                        let cell = paint.over(canvas.cell([x, y]));
                        canvas.set([x, y], cell);
                    }
                }
            }
        }
    }
}

/// The place that a cell shows, and whether that is the surface of the sea. `None` for everything
/// but the ground and the sea.
fn seen(
    canvas: &Canvas,
    camera: &GameCamera,
    water: f32,
    cell: [i32; 2],
) -> Option<([f64; 3], bool)> {
    let samples = canvas.quadrants(cell).map(|i| canvas.samples.samples[i]);
    let is_sea = samples.iter().all(|sample| sample.height < water);
    let is_ground = |sample: &Sample| {
        sample.height > Sample::CLEAR_HEIGHT && sample.spare & spare_bits::MESH_FLAG == 0
    };
    let point = if is_sea {
        camera.unproject_cell(cell, water)?
    } else if samples.iter().all(is_ground) {
        let height = canvas.samples.height_at_cell(cell)?;
        camera.unproject_seen(cell, height)?
    } else {
        return None;
    };
    Some((point.map(f64::from), is_sea))
}

impl Fall {
    fn direction(&self) -> [f64; 2] {
        let (sin, cos) = self.downhill.to_radians().sin_cos();
        [cos, sin]
    }

    /// The place `s` past the lip and `u` across.
    fn place(&self, [s, u]: [f64; 2]) -> [f64; 2] {
        let [dx, dy] = self.direction();
        [self.lip[0] + s * dx - u * dy, self.lip[1] + s * dy + u * dx]
    }

    /// First and last cell in which it can be, if any are in the picture.
    fn area(&self, canvas: &Canvas, camera: &GameCamera, water: f32) -> Option<[[i32; 2]; 2]> {
        let side = self.half_width[1] + self.foam_reach;
        let (mut first, mut last) = ([i32::MAX; 2], [i32::MIN; 2]);
        for s in [-self.lead, self.run + self.foam_reach] {
            for u in [-side, side] {
                for z in [water, self.top as f32 + HEIGHT_SCALE as f32] {
                    let [x, y] = self.place([s, u]).map(|v| v as f32);
                    let cell = camera.project_to_cell([x, y, z])?;
                    first = std::array::from_fn(|i| first[i].min(cell[i] - 1));
                    last = std::array::from_fn(|i| last[i].max(cell[i] + 1));
                }
            }
        }
        let size = canvas.size();
        let first = first.map(|v| v.max(0));
        let last = [0, 1].map(|i| last[i].min(size[i] - 1));
        (0..2).all(|i| first[i] <= last[i]).then_some([first, last])
    }

    fn paint(&self, [x, y, z]: [f64; 3], is_sea: bool, water: f64, time: f64) -> Option<Paint> {
        let [dx, dy] = self.direction();
        let (x, y) = (x - self.lip[0], y - self.lip[1]);
        let (s, u) = (x * dx + y * dy, y * dx - x * dy);
        let [at_lip, at_foot] = self.half_width;
        if s < -self.lead || s > self.run + self.foam_reach || u.abs() > at_foot + self.foam_reach {
            return None;
        }
        let scale = HEIGHT_SCALE as f64;
        let drop = ((self.top - z) / scale).max(0.0);
        let above_sea = (z - water) / scale;
        let half_width = if s < 0.0 {
            at_lip * mix(0.35, 1.0, smoothstep(-self.lead, 0.0, s))
        } else {
            let height = (self.top - water) / scale;
            mix(at_lip, at_foot, (drop / height).clamp(0.0, 1.0))
        };
        let way = drop + (s + self.lead) * LEVEL_WEIGHT;
        // Both sides are ragged.
        let side = if u < 0.0 { 1.0 } else { 2.0 };
        let bite = 0.2 * hash([(way * 0.7).floor(), side + self.seed]);
        let across = u.abs() / half_width;
        if !is_sea && s < self.run + 1.0 && across < 1.0 - bite {
            let strand = (u / half_width * at_lip / STRAND_WIDTH).floor();
            let strand = hash([strand, self.seed + 3.0]);
            return Some(self.stream([s, drop, above_sea], [way, across], strand, time));
        }
        self.foam([x + self.lip[0], y + self.lip[1]], [s, u], above_sea, time)
    }

    /// Water that runs or falls. Every strand keeps its color for the whole way.
    fn stream(
        &self,
        [s, drop, above_sea]: [f64; 3],
        [way, across]: [f64; 2],
        strand: f64,
        time: f64,
    ) -> Paint {
        let travel = (time - flight_time(way)) * BANDS_PER_SECOND + strand;
        let cycle = fract(travel);
        // White where it leaves the lip and where it lands.
        let at_lip = if s < -0.8 {
            0.0
        } else {
            1.0 - smoothstep(0.3, 2.2, drop)
        };
        let foam = (at_lip * 0.8).max(1.0 - smoothstep(0.2, 2.4, above_sea));
        let is_broken = fract(travel + strand * 3.7) < mix(0.08, 0.26, strand);
        let density = mix(0.66, 1.0, strand)
            * if is_broken { 0.55 } else { 1.0 }
            * (1.0 - 0.35 * smoothstep(0.7, 1.0, across));
        let density = density.max(foam * 0.95);
        let glyph = match density {
            _ if s < 0.0 && cycle > 0.62 => DOT,
            _ if s < 0.0 => RIPPLE,
            _ if density > 0.76 => FALLING[(cycle * 4.0) as usize % 4],
            _ if density > 0.52 => b'|',
            _ => b':',
        };
        let crest = 0.5 + 0.5 * (std::f64::consts::TAU * cycle).cos();
        let ink = blend([0.52, 0.78, 0.86], [0.9, 0.98, 1.0], crest);
        let paper = match strand {
            _ if strand < 0.34 => [0.13, 0.38, 0.56],
            _ if strand < 0.7 => [0.24, 0.54, 0.7],
            _ => [0.44, 0.74, 0.86],
        };
        let paper = blend(paper, [0.52, 0.8, 0.9], crest * 0.18);
        Paint {
            glyph,
            ink: blend(ink, WHITE, foam * 0.7),
            paper: blend(paper, FOAM, foam * 0.75),
            ink_share: 0.96,
            paper_share: mix(0.78, 0.95, density),
        }
    }

    /// Around the foot, on the sea and on the wet shore.
    fn foam(&self, place: [f64; 2], [s, u]: [f64; 2], above_sea: f64, time: f64) -> Option<Paint> {
        if above_sea.abs() > POOL_LIFT {
            return None;
        }
        let aside = (u.abs() - self.half_width[1] * 0.7).max(0.0);
        let distance = (s - self.run).hypot(aside);
        let strength = 1.0 - distance / self.foam_reach;
        let churn = hash(place.map(|v| (v / 0.7).floor() + self.seed));
        // The rim dissolves.
        if strength <= 0.0 || strength < 0.45 * churn {
            return None;
        }
        let ring = fract(time * 0.9 - distance * 0.45 + churn * 0.3);
        let is_spray = ring > mix(0.8, 0.35, strength);
        let share = if is_spray { strength } else { strength * 0.55 };
        Some(Paint {
            glyph: if is_spray { DOT } else { RIPPLE },
            ink: FOAM,
            paper: blend([0.24, 0.54, 0.7], FOAM, share),
            ink_share: (0.45 + 0.55 * strength).min(1.0),
            paper_share: (strength * 1.15).min(0.9),
        })
    }
}

impl Paint {
    fn over(&self, cell: AnsiCell) -> AnsiCell {
        let mixed = |below: u8, color: Rgb, share: f64| {
            let below = XTERM_256_PALETTE[usize::from(below)].map(|v| f64::from(v) / 255.0);
            rgb2pal(blend(below, color, share).map(|v| (v * 255.0 + 0.5) as u8))
        };
        AnsiCell {
            fg: mixed(cell.fg, self.ink, self.ink_share),
            bk: mixed(cell.bk, self.paper, self.paper_share),
            gl: self.glyph,
            ..cell
        }
    }
}

/// Seconds that the water needs for a way, gaining speed until it has the greatest.
fn flight_time(way: f64) -> f64 {
    let [slow, fast] = SPEED;
    let knee = (fast * fast - slow * slow) / (2.0 * GRAVITY);
    if way <= knee {
        ((slow * slow + 2.0 * GRAVITY * way).sqrt() - slow) / GRAVITY
    } else {
        (fast - slow) / GRAVITY + (way - knee) / fast
    }
}

fn hash([x, y]: [f64; 2]) -> f64 {
    fract((x * 12.9898 + y * 78.233).sin() * 43758.5453)
}

fn fract(v: f64) -> f64 {
    v - v.floor()
}

fn mix(a: f64, b: f64, share: f64) -> f64 {
    a + (b - a) * share
}

fn blend(a: Rgb, b: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| mix(a[i], b[i], share))
}

fn smoothstep(from: f64, to: f64, v: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::MapChoice;
    use crate::maps::load::{Progress, load_map};

    const WATER: f32 = 55.0;

    #[test]
    fn the_original_map_has_all_of_them() {
        let map = load_map(&MapChoice::default(), &Progress::default()).expect("the map");
        let falls = Waterfalls::of(&map.terrain);
        let names: Vec<_> = falls.0.iter().map(|fall| fall.name.as_str()).collect();
        assert_eq!(names.len(), KNOWN.len(), "only {names:?}");
        for fall in &falls.0 {
            let height = |s: f64| {
                let [x, y] = fall.place([s, 0.0]);
                map.terrain.interpolate_height(x, y).unwrap_or(0.0) * HEIGHT_SCALE as f64
            };
            assert!(height(fall.run) <= WATER as f64 + 4.0, "{}", fall.name);
            assert!(height(fall.run - 1.0) > WATER as f64, "{}", fall.name);
        }
    }

    #[test]
    fn they_are_looked_for_once_and_go_with_the_map() {
        let original = || {
            let map = load_map(&MapChoice::default(), &Progress::default());
            map.expect("the map").terrain
        };
        let mut app = App::new();
        app.add_plugins(plugin);
        // How many there are after a frame, and whether that was looked up in it.
        let mut frame = |terrain: Option<RuntimeTerrain>| {
            if let Some(terrain) = terrain {
                app.insert_resource(terrain);
            }
            let last_changed = |app: &App| app.world().resource_ref::<Waterfalls>().last_changed();
            let before = last_changed(&app);
            app.update();
            let falls = app.world().resource::<Waterfalls>().0.len();
            (falls, last_changed(&app) != before)
        };
        let all = KNOWN.len();
        assert_eq!(frame(None).0, 0, "no map yet");
        assert_eq!(frame(Some(original())), (all, true));
        assert_eq!(frame(None), (all, false));
        assert_eq!(frame(None), (all, false));
        assert_eq!(frame(Some(RuntimeTerrain::default())), (0, true));
        assert_eq!(frame(None), (0, false));
        assert_eq!(frame(Some(original())), (all, true));
    }

    #[test]
    fn water_falls_and_foams_at_the_foot() {
        let fall = &KNOWN[0];
        let paint = |s: f64, u: f64, z: f64, is_sea: bool, time: f64| {
            let [x, y] = fall.place([s, u]);
            fall.paint([x, y, z], is_sea, WATER.into(), time)
        };
        let middle = |time: f64| paint(2.0, 0.0, 200.0, false, time).expect("water");
        assert!((0..20).any(|i| middle(i as f64 / 10.0).glyph != middle(0.0).glyph));
        let stream = paint(-1.0, 0.0, fall.top, false, 0.0).expect("a stream");
        assert!([RIPPLE, DOT].contains(&stream.glyph));
        let foam = paint(fall.run + 0.5, 0.0, WATER.into(), true, 0.0).expect("foam");
        assert!([RIPPLE, DOT].contains(&foam.glyph));
        assert!(
            paint(2.0, 0.0, 200.0, true, 0.0).is_none(),
            "no sea up there"
        );
        assert!(paint(2.0, 20.0, 200.0, false, 0.0).is_none(), "beside it");
        assert!(
            paint(-9.0, 0.0, fall.top, false, 0.0).is_none(),
            "behind it"
        );
    }

    #[test]
    fn water_gets_faster_up_to_a_limit() {
        let times: Vec<f64> = (0..20).map(|way| flight_time(way.into())).collect();
        let steps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(steps[0] > steps[5]);
        assert!((steps[18] - 1.0 / SPEED[1]).abs() < 1e-9);
    }
}
