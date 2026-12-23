//! Snow around the player. Port of `weather.cpp`.

use bevy::prelude::*;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::input::Action;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::physics::PhysicsIO;
use crate::render::camera::GameCamera;
use crate::render::perlin::noise;
use crate::render::pipeline::project_world_to_screen;
use crate::render::resolve_bridge::XTERM_256_PALETTE;

/// The oldest flakes make room for new ones.
const CAPACITY: usize = 512;
/// How fast the intensity changes, per second.
const TRANSITION: f32 = 0.1;

const WHITE: u8 = 231;
const LIGHT_BLUE: u8 = 16 + 36 * 3 + 6 * 4 + 5;

/// How much it snows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Snowfall {
    #[default]
    Clear,
    Light,
    Heavy,
    Blizzard,
}

impl Snowfall {
    pub fn next(self) -> Self {
        match self {
            Self::Clear => Self::Light,
            Self::Light => Self::Heavy,
            Self::Heavy => Self::Blizzard,
            Self::Blizzard => Self::Clear,
        }
    }

    fn intensity(self) -> f32 {
        match self {
            Self::Clear => 0.0,
            Self::Light => 0.3,
            Self::Heavy => 0.7,
            Self::Blizzard => 1.0,
        }
    }

    /// New flakes per second at full intensity.
    fn rate(self) -> f32 {
        match self {
            Self::Clear => 0.0,
            Self::Light => 10.0,
            Self::Heavy => 30.0,
            Self::Blizzard => 60.0,
        }
    }
}

/// Heights are raw, times are microseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Flake {
    pos: [f32; 3],
    vel: [f32; 3],
    birth: u64,
    lifetime: u64,
    glyph: u8,
    /// Index into the xterm palette.
    color: u8,
}

/// The generator of `fast_rand.h`: 15 bits per call.
#[derive(Debug)]
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(214013).wrapping_add(2531011);
        (self.0 >> 16) & 0x7FFF
    }

    /// Between 0 and 1, both included.
    fn fraction(&mut self) -> f32 {
        self.next() as f32 / 0x7FFF as f32
    }
}

#[derive(Resource, Debug)]
pub struct Weather {
    /// Set this to change the weather, which then follows slowly.
    pub snowfall: Snowfall,
    intensity: f32,
    wind: [f32; 2],
    wind_time: f64,
    time: u64,
    flakes: Vec<Flake>,
    /// The flake to replace next once there are `CAPACITY` of them.
    oldest: usize,
    random: Random,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            snowfall: Snowfall::Clear,
            intensity: 0.0,
            wind: [0.0; 2],
            wind_time: 0.0,
            time: 0,
            flakes: Vec::new(),
            oldest: 0,
            random: Random(0x5765_4321),
        }
    }
}

impl Weather {
    /// Let it snow around `player` until `time`.
    fn update(&mut self, time: u64, player: [f32; 3]) {
        let passed = if self.time > 0 {
            time.saturating_sub(self.time)
        } else {
            0
        };
        self.time = time;
        let dt = passed as f32 * 0.000001;
        if dt <= 0.0 || dt > 1.0 {
            return;
        }

        let missing = self.snowfall.intensity() - self.intensity;
        if missing.abs() > 0.001 && missing.abs() >= TRANSITION * dt {
            self.intensity += (TRANSITION * dt).copysign(missing);
        } else {
            self.intensity = self.snowfall.intensity();
        }

        self.wind_time += dt as f64 * 0.3;
        let gust = self.wind_time * 0.7;
        self.wind = [[gust, 0.0, 0.0], [0.0, gust, 0.0]]
            .map(|point| noise(point) as f32 * 2.0 * self.intensity);

        let wanted = self.snowfall.rate() * dt * self.intensity;
        let extra = self.random.fraction() < wanted.fract();
        for _ in 0..wanted as u32 + extra as u32 {
            self.spawn(player);
        }

        for flake in &mut self.flakes {
            if time - flake.birth <= flake.lifetime {
                // The wind counts twice for flakes, once as of their birth.
                flake.pos[0] += (flake.vel[0] + self.wind[0]) * dt;
                flake.pos[1] += (flake.vel[1] + self.wind[1]) * dt;
                flake.pos[2] += flake.vel[2] * dt;
            }
        }
    }

    fn spawn(&mut self, player: [f32; 3]) {
        let random = &mut self.random;
        let offset = [
            (random.fraction() - 0.5) * 100.0,
            (random.fraction() - 0.5) * 100.0,
            50.0 + random.fraction() * 150.0,
        ];
        let lifetime = 5_000_000 + random.next() as u64;
        let (glyph, fall) =
            [(b'*', 15.0), (b'+', 12.0), (b'.', 9.0), (b',', 6.0)][random.next() as usize & 3];
        let color = if random.next() & 1 != 0 {
            WHITE
        } else {
            LIGHT_BLUE
        };
        let flake = Flake {
            pos: [0, 1, 2].map(|i| player[i] + offset[i]),
            vel: [self.wind[0], self.wind[1], -fall],
            birth: self.time,
            lifetime,
            glyph,
            color,
        };
        if self.flakes.len() < CAPACITY {
            self.flakes.push(flake);
        } else {
            self.flakes[self.oldest] = flake;
            self.oldest = (self.oldest + 1) % CAPACITY;
        }
    }

    fn visible_flakes(&self) -> impl Iterator<Item = &Flake> {
        let is_snowing = self.intensity >= 0.01;
        self.flakes
            .iter()
            .filter(move |flake| is_snowing && self.time - flake.birth <= flake.lifetime)
    }
}

pub fn change_weather(mut actions: MessageReader<Action>, mut weather: ResMut<Weather>) {
    for action in actions.read() {
        if *action == Action::NextWeather {
            weather.snowfall = weather.snowfall.next();
        }
    }
}

pub fn update_weather(mut weather: ResMut<Weather>, time: Res<Time>, player: Res<PhysicsIO>) {
    let [x, y, z] = player.pos;
    let time = time.elapsed().as_micros() as u64;
    weather.update(time, [x, y, z * HEIGHT_SCALE as f32]);
}

/// Draws the flakes over everything in the world.
pub fn draw_weather(
    weather: Res<Weather>,
    mut grid: ResMut<AsciiCellGrid>,
    camera: Res<GameCamera>,
) {
    for flake in weather.visible_flakes() {
        let Some((x, y)) = project_world_to_screen(&flake.pos, &camera) else {
            continue;
        };
        if x < 0 || y < 0 || x >= grid.width as i32 || y >= grid.height as i32 {
            continue;
        }
        let (x, y) = (x as u32, y as u32);
        let (_, _, background) = grid.cell_at(x, y);
        let [r, g, b] = XTERM_256_PALETTE[flake.color as usize];
        grid.set_cell(x, y, flake.glyph as u16, [r, g, b, 255], background);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_goes_through_all_levels() {
        let mut level = Snowfall::Clear;
        let levels = [(); 4].map(|_| {
            level = level.next();
            level
        });
        let expected = [
            Snowfall::Light,
            Snowfall::Heavy,
            Snowfall::Blizzard,
            Snowfall::Clear,
        ];
        assert_eq!(levels, expected);
    }

    /// See scripts/cp437_reference/record_input.cpp.
    #[test]
    fn snow_matches_the_cp437_runtime() {
        let recording = include_str!("../../tests/golden/cp437_input/weather.txt");
        let mut weather = Weather::default();
        let mut compared = 0;
        let mut most = 0;
        for line in recording.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split(' ');
            let kind = fields.next().unwrap();
            let expected: Vec<f64> = fields.map(|field| field.parse().unwrap()).collect();
            let close = |values: &[f32], expected: &[f64]| {
                let near =
                    |(&value, &expected): (&f32, &f64)| (value as f64 - expected).abs() < 2e-3;
                assert!(
                    values.len() == expected.len() && values.iter().zip(expected).all(near),
                    "{line}: {values:?}"
                );
            };
            match kind {
                "update" => {
                    weather.snowfall = match expected[1] as i32 {
                        0 => Snowfall::Clear,
                        1 => Snowfall::Light,
                        2 => Snowfall::Heavy,
                        _ => Snowfall::Blizzard,
                    };
                    let player = [2, 3, 4].map(|i| expected[i] as f32);
                    weather.update(expected[0] as u64, player);
                }
                "state" => {
                    let [wind_x, wind_y] = weather.wind;
                    close(&[weather.intensity, wind_x, wind_y], &expected[..3]);
                    assert_eq!(weather.flakes.len(), expected[3] as usize);
                    most = most.max(weather.flakes.len());
                }
                _ => {
                    let flake = weather.flakes[expected[0] as usize];
                    close(&flake.pos, &expected[1..4]);
                    close(&flake.vel, &expected[4..7]);
                    let times = [flake.birth, flake.lifetime].map(|time| time as f64);
                    assert_eq!(times, expected[7..9], "{line}");
                    assert_eq!(flake.glyph as f64, expected[9]);
                    let color = if expected[10] == 255.0 {
                        WHITE
                    } else {
                        LIGHT_BLUE
                    };
                    assert_eq!(flake.color, color);
                    compared += 1;
                }
            }
        }
        assert_eq!(most, CAPACITY);
        assert!(compared > 200, "{compared}");
    }

    #[test]
    fn a_flake_keeps_the_background() {
        let mut weather = Weather::default();
        let mut camera = GameCamera::default();
        camera.update(484.0, 274.0);
        weather.intensity = 1.0;
        weather.flakes.push(Flake {
            pos: camera.pos,
            vel: [0.0; 3],
            birth: 0,
            lifetime: 1,
            glyph: b'*',
            color: LIGHT_BLUE,
        });
        let mut grid = AsciiCellGrid::new(240, 135);
        for cell in 0..240 * 135 {
            grid.set_cell(cell % 240, cell / 240, 1, [0; 4], [7, 8, 9, 255]);
        }
        let mut app = App::new();
        app.insert_resource(weather)
            .insert_resource(grid)
            .insert_resource(camera)
            .add_systems(Update, draw_weather);
        app.update();
        let grid = app.world().resource::<AsciiCellGrid>();
        let flakes: Vec<_> = (0..240 * 135)
            .map(|cell| grid.cell_at(cell % 240, cell / 240))
            .filter(|cell| cell.0 != 1)
            .collect();
        assert_eq!(flakes, [(0x2A, [153, 204, 255, 255], [7, 8, 9, 255])]);
    }
}
