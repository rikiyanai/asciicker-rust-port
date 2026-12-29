//! Trains that run by a timetable, from the file `<map>.trains.json`.
//!
//! They are only drawn: nothing collides with them. Port of `classic_train.cpp` of the
//! `numabe` engine.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::log::{info, warn};
use bevy::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use super::load::read_mesh;
use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::files;
use crate::render::assembly::MeshRegistry;
use crate::world::RuntimeWorld;
use crate::world::instance::{INST_VISIBLE, RuntimeInstance};

const MAX_ROUTES: usize = 8;
const MAX_CARS: usize = 8;
const MAX_POINTS: usize = 4096;
/// Metres between the middle of a car and each of its two bogies.
const BOGIE: f64 = 6.3;
/// Raw heights per unit of the map.
const HEIGHTS: f64 = HEIGHT_SCALE as f64;

#[derive(Deserialize)]
struct RouteFile {
    #[serde(default = "default_mesh")]
    mesh: String,
    routes: Vec<RouteEntry>,
}

fn default_mesh() -> String {
    "tokyu_7000_3car.akm".to_string()
}

#[derive(Deserialize)]
struct RouteEntry {
    id: String,
    polyline: Vec<[f64; 3]>,
    length_m: Option<f64>,
    stop_s_m: Option<f64>,
    units_per_metre: Option<f64>,
    direction: Option<f64>,
    #[serde(default)]
    timetable: TimetableEntry,
}

#[derive(Deserialize, Default)]
struct TimetableEntry {
    period_s: Option<f64>,
    phase_s: Option<f64>,
    dwell_s: Option<f64>,
    cruise_mps: Option<f64>,
    accel_mps2: Option<f64>,
}

/// `<mesh>.json`: the cars of the train.
#[derive(Deserialize, Default)]
struct Consist {
    #[serde(default)]
    consist: Vec<ConsistCar>,
}

#[derive(Deserialize)]
struct ConsistCar {
    mesh: String,
    length_m: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
struct Car {
    mesh: String,
    /// In metres.
    length: f64,
    /// Metres from the middle of the train to that of the car, positive ahead.
    offset: f64,
}

/// One train on its track. Lengths in metres, times in seconds.
#[derive(Debug, Clone, PartialEq)]
struct Route {
    id: String,
    /// Track in units of the map, with raw heights.
    points: Vec<[f64; 3]>,
    /// Length of the track up to each point, in units of the map.
    along: Vec<f64>,
    units_per_metre: f64,
    length: f64,
    is_reversed: bool,
    cars: Vec<Car>,
    timetable: Timetable,
}

/// The way of the middle of a train: enter, cruise, brake, stop, accelerate, leave.
#[derive(Debug, Clone, PartialEq)]
struct Timetable {
    period: f64,
    phase: f64,
    acceleration: f64,
    enter: f64,
    stop: f64,
    exit: f64,
    speed_in: f64,
    cruise_in: f64,
    brake: f64,
    dwell: f64,
    accelerate: f64,
    cruise_out: f64,
    speed_out: f64,
}

/// The trains of the current map.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Trains {
    routes: Vec<Route>,
    /// Seconds on the timetable when the map appears.
    time_offset: f64,
    started: Option<Duration>,
    /// Seconds on the timetable now.
    clock: f64,
}

/// Where trains come from, if not from the map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrainOptions {
    /// Instead of `<map>.trains.json`.
    pub routes: Option<PathBuf>,
    pub time_offset_s: f64,
}

impl Trains {
    /// Read the routes and put the meshes of the cars in `meshes`. No file, no trains.
    pub(super) fn load(
        options: &TrainOptions,
        map: &Path,
        mesh_folders: &[PathBuf],
        world: &RuntimeWorld,
        meshes: &mut HashMap<String, AkmMesh>,
    ) -> Self {
        let path = match &options.routes {
            Some(path) => path.clone(),
            None => map.with_extension("trains.json"),
        };
        let mut trains = Self {
            time_offset: options.time_offset_s,
            ..Self::default()
        };
        if options.routes.is_none() && !files::is_file(&path) {
            return trains;
        }
        let file: RouteFile = match read_json(&path) {
            Ok(file) => file,
            Err(error) => {
                warn!("No trains, {} is not usable: {error}", path.display());
                return trains;
            }
        };
        let folders: Vec<_> = mesh_folders
            .iter()
            .cloned()
            .chain(mesh_folders.last().map(|folder| folder.join("tokyu")))
            // A town in a checkout of the runtime: `numabe/.run/.../<map>.trains.json`.
            .chain(path.ancestors().map(|dir| dir.join("assets/meshes/tokyu")))
            .collect();
        let routes = file.routes.into_iter();
        let routes = routes.filter(|route| (2..=MAX_POINTS).contains(&route.polyline.len()));
        for mut entry in routes.take(MAX_ROUTES) {
            let units_per_metre = entry.units_per_metre.unwrap_or(3.421334928531115);
            let cars = load_cars(&file.mesh, &folders, units_per_metre, meshes);
            if cars.is_empty() {
                warn!("No trains, the mesh {} is missing", file.mesh);
                break;
            }
            put_on_rails(
                &mut entry.polyline,
                units_per_metre * HEIGHTS,
                world,
                meshes,
            );
            trains.routes.push(Route::new(entry, units_per_metre, cars));
        }
        info!("{} trains from {}", trains.routes.len(), path.display());
        trains
    }

    /// The cars that are on their tracks `clock` seconds after the start of the timetable:
    /// their meshes and places.
    pub fn cars_at(&self, clock: f64) -> Vec<(&str, [f64; 16])> {
        let mut cars = Vec::new();
        for route in &self.routes {
            cars.extend(route.cars_at(&route.timetable.run_at(clock)));
        }
        cars
    }

    /// What the trains do now, for the files beside a picture.
    pub fn states(&self) -> Value {
        let states = self.routes.iter().map(|route| {
            let run = route.timetable.run_at(self.clock);
            let on_track = route.cars_at(&run).count();
            let front = &route.cars[0];
            let front = route.car_matrix(front, run.middle + front.offset);
            let yaw = front.map_or(0.0, |tm| tm[1].atan2(tm[0]).to_degrees());
            let from_start = if route.is_reversed {
                route.length - run.middle
            } else {
                run.middle
            };
            json!({
                "route_id": route.id,
                "clock_s": self.clock,
                "s_m": from_start,
                "u_m": run.middle,
                "speed_mps": run.speed,
                "phase": run.phase,
                "visible": on_track > 0,
                "cars": route.cars.len(),
                "cars_visible": on_track,
                "centre_map": route.point_at(run.middle),
                "yaw_deg": yaw,
            })
        });
        Value::Array(states.collect())
    }

    /// Put the cars in the world where they are `clock` seconds after the start of the timetable.
    pub fn place(&self, clock: f64, meshes: &MeshRegistry, world: &mut RuntimeWorld) {
        let cars = self.cars_at(clock).into_iter();
        let cars = cars.filter_map(|(mesh_id, tm)| {
            let mut car = RuntimeInstance::Mesh {
                mesh_id: mesh_id.to_string(),
                inst_name: String::new(),
                tm,
                bbox: [0.0; 6],
                flags: INST_VISIBLE,
            };
            car.fit_bbox(meshes.loaded.get(mesh_id)?);
            Some(car)
        });
        world.trains = cars.collect();
    }
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> std::io::Result<T> {
    Ok(serde_json::from_slice(&files::read(path)?)?)
}

/// The cars listed in `<mesh>.json`, or else the mesh as a single car.
fn load_cars(
    mesh: &str,
    folders: &[PathBuf],
    units_per_metre: f64,
    meshes: &mut HashMap<String, AkmMesh>,
) -> Vec<Car> {
    let find = |name: &str| {
        let paths = folders.iter().map(|folder| folder.join(name));
        paths.into_iter().find(|path| files::is_file(path))
    };
    let mut load = |name: &str| -> bool {
        if !meshes.contains_key(name)
            && let Some(Ok(mesh)) = find(name).map(|path| read_mesh(&path))
        {
            meshes.insert(name.to_string(), mesh);
        }
        meshes.contains_key(name)
    };
    // In browser packs the joined mesh may not be read on the native packer's
    // path: its sidecar and individual car meshes are all the player needs.
    let sidecar = find(mesh)
        .map(|path| path.with_extension("json"))
        .or_else(|| {
            let name = Path::new(mesh).with_extension("json");
            folders
                .iter()
                .map(|folder| folder.join(&name))
                .find(|path| files::is_file(path))
        });
    let consist = sidecar.and_then(|path| read_json(&path).ok());
    let Consist { consist } = consist.unwrap_or_default();
    let mut cars: Vec<_> = consist
        .into_iter()
        .filter(|car| load(&car.mesh))
        .take(MAX_CARS)
        .map(|car| Car {
            mesh: car.mesh,
            length: car.length_m.unwrap_or(18.0),
            offset: 0.0,
        })
        .collect();
    if cars.is_empty() && load(mesh) {
        let along = meshes[mesh].vertices.iter().map(|vertex| vertex.x as f64);
        let ends = along.fold([f64::MAX, f64::MIN], |[min, max], x| {
            [min.min(x), max.max(x)]
        });
        cars.push(Car {
            mesh: mesh.to_string(),
            length: (ends[1] - ends[0]) / units_per_metre,
            offset: 0.0,
        });
    }
    let mut ahead = cars.iter().map(|car| car.length).sum::<f64>() * 0.5;
    for car in &mut cars {
        car.offset = ahead - car.length * 0.5;
        ahead -= car.length;
    }
    cars
}

/// The heights of a track are those of the ground. Lift each point onto the rails, the
/// first surface below 1.5 m above it, if they are at most 0.6 m below or 1 m above.
fn put_on_rails(
    points: &mut [[f64; 3]],
    heights_per_metre: f64,
    world: &RuntimeWorld,
    meshes: &HashMap<String, AkmMesh>,
) {
    for point in points {
        let probe = [point[0], point[1], point[2] + 1.5 * heights_per_metre];
        let above = surface_below(probe, world, meshes).map(|height| height - point[2]);
        if let Some(above) = above
            && (-0.6 * heights_per_metre..=heights_per_metre).contains(&above)
        {
            point[2] += above;
        }
    }
}

/// Height of the first mesh below a point.
fn surface_below(
    [x, y, z]: [f64; 3],
    world: &RuntimeWorld,
    meshes: &HashMap<String, AkmMesh>,
) -> Option<f64> {
    const EPSILON: f64 = 1e-7;
    let column = [
        [1.0, 0.0, 0.0, 1e-3 - x],
        [-1.0, 0.0, 0.0, 1e-3 + x],
        [0.0, 1.0, 0.0, 1e-3 - y],
        [0.0, -1.0, 0.0, 1e-3 + y],
        [0.0, 0.0, -1.0, 1e-3 + z],
    ];
    let mut highest: Option<f64> = None;
    for instance in world.query_visible(&column) {
        let RuntimeInstance::Mesh { mesh_id, tm, .. } = instance else {
            continue;
        };
        let Some(mesh) = meshes.get(mesh_id) else {
            continue;
        };
        for face in &mesh.faces {
            let [a, b, c] = face.indices.map(|i| {
                let v = &mesh.vertices[i as usize];
                let v = [v.x as f64, v.y as f64, v.z as f64];
                [0, 1, 2].map(|i| tm[i] * v[0] + tm[4 + i] * v[1] + tm[8 + i] * v[2] + tm[12 + i])
            });
            let edge = |to: [f64; 3]| [to[0] - a[0], to[1] - a[1], to[2] - a[2]];
            let (ab, ac) = (edge(b), edge(c));
            let area = ab[0] * ac[1] - ab[1] * ac[0];
            if area.abs() < EPSILON {
                continue;
            }
            let to = [x - a[0], y - a[1]];
            let u = (to[0] * ac[1] - to[1] * ac[0]) / area;
            let v = (ab[0] * to[1] - ab[1] * to[0]) / area;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let height = a[2] + u * ab[2] + v * ac[2];
            if height <= z && highest.is_none_or(|highest| height > highest) {
                highest = Some(height);
            }
        }
    }
    highest
}

impl Route {
    fn new(entry: RouteEntry, units_per_metre: f64, cars: Vec<Car>) -> Self {
        let mut along = vec![0.0];
        for pair in entry.polyline.windows(2) {
            let [dx, dy] = [0, 1].map(|i| pair[1][i] - pair[0][i]);
            along.push(along[along.len() - 1] + (dx * dx + dy * dy).sqrt());
        }
        let length = entry
            .length_m
            .unwrap_or(along[along.len() - 1] / units_per_metre);
        let is_reversed = entry.direction.unwrap_or(1.0) < 0.0;
        let stop = entry.stop_s_m.unwrap_or(length * 0.5);
        let stop = if is_reversed { length - stop } else { stop };
        let train = cars.iter().map(|car| car.length).sum();
        Self {
            timetable: Timetable::new(&entry.timetable, length, stop, train),
            id: entry.id,
            points: entry.polyline,
            along,
            units_per_metre,
            length,
            is_reversed,
            cars,
        }
    }

    /// The point of the track that a train reaches after `metres`. Before and after the
    /// track, on the line of its first or last piece.
    fn point_at(&self, metres: f64) -> [f64; 3] {
        let from_start = if self.is_reversed {
            self.length - metres
        } else {
            metres
        };
        let along = from_start * self.units_per_metre;
        let after = self.along.partition_point(|&a| a <= along);
        let piece = after.clamp(1, self.points.len() - 1) - 1;
        let (from, to) = (self.points[piece], self.points[piece + 1]);
        let length = self.along[piece + 1] - self.along[piece];
        let part = if length > 1e-9 {
            (along - self.along[piece]) / length
        } else {
            0.0
        };
        [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * part)
    }

    /// The meshes and places of the cars that are on the track.
    fn cars_at(&self, run: &Run) -> impl Iterator<Item = (&str, [f64; 16])> {
        let cars = match run.phase {
            BETWEEN_TRAINS => &[],
            _ => self.cars.as_slice(),
        };
        let middle = run.middle;
        cars.iter().filter_map(move |car| {
            let place = self.car_matrix(car, middle + car.offset)?;
            Some((car.mesh.as_str(), place))
        })
    }

    /// A car stands on its two bogies, which are on the track.
    fn car_matrix(&self, car: &Car, middle: f64) -> Option<[f64; 16]> {
        if !(0.0..=self.length).contains(&middle) {
            return None;
        }
        let bogie = if car.length > 2.0 * BOGIE {
            BOGIE
        } else {
            car.length * 0.35
        };
        let front = self.point_at(middle + bogie);
        let rear = self.point_at(middle - bogie);
        let [dx, dy, dz] = [0, 1, 2].map(|i| front[i] - rear[i]);
        let dz = dz / HEIGHTS;
        let flat = (dx * dx + dy * dy).sqrt();
        if flat < 1e-6 {
            return None;
        }
        let (fx, fy) = (dx / flat, dy / flat);
        let length = (flat * flat + dz * dz).sqrt();
        let (cos, sin) = (flat / length, dz / length);
        let [x, y, z] = [0, 1, 2].map(|i| (front[i] + rear[i]) * 0.5);
        #[rustfmt::skip]
        let matrix = [
            fx * cos, fy * cos, sin * HEIGHTS, 0.0,
            -fy, fx, 0.0, 0.0,
            -fx * sin, -fy * sin, cos * HEIGHTS, 0.0,
            x, y, z, 1.0,
        ];
        Some(matrix)
    }
}

impl Timetable {
    fn new(entry: &TimetableEntry, length: f64, stop: f64, train: f64) -> Self {
        let or_default = |value: Option<f64>, min: f64, default: f64| {
            value.filter(|&value| value > min).unwrap_or(default)
        };
        let speed = or_default(entry.cruise_mps, 0.1, 12.0);
        let acceleration = or_default(entry.accel_mps2, 0.05, 0.8);
        let dwell = entry.dwell_s.unwrap_or(20.0);
        let (enter, exit) = (-train * 0.5, length + train * 0.5);
        let to_speed = speed * speed / (2.0 * acceleration);

        let way_in = stop - enter;
        let (speed_in, braking) = if way_in < to_speed {
            let way_in = way_in.max(0.0);
            ((2.0 * acceleration * way_in).sqrt(), way_in)
        } else {
            (speed, to_speed)
        };
        let cruise_in = if speed_in > 1e-6 {
            (way_in - braking) / speed_in
        } else {
            0.0
        };
        let brake = speed_in / acceleration;

        let way_out = exit - stop;
        let (accelerate, speed_out, cruise_out) = if way_out < to_speed {
            let time = (2.0 * way_out.max(0.0) / acceleration).sqrt();
            (time, acceleration * time, 0.0)
        } else {
            (speed / acceleration, speed, (way_out - to_speed) / speed)
        };
        let run = cruise_in + brake + dwell + accelerate + cruise_out;
        Self {
            period: entry.period_s.unwrap_or(150.0).max(run),
            phase: entry.phase_s.unwrap_or(0.0),
            acceleration,
            enter,
            stop,
            exit,
            speed_in,
            cruise_in,
            brake,
            dwell,
            accelerate,
            cruise_out,
            speed_out,
        }
    }

    fn run_at(&self, clock: f64) -> Run {
        let run = |phase, middle, speed| Run {
            phase,
            middle,
            speed,
        };
        let mut time = (clock - self.phase).rem_euclid(self.period);
        if time < self.cruise_in {
            let middle = self.enter + self.speed_in * time;
            return run("approach", middle, self.speed_in);
        }
        time -= self.cruise_in;
        if time < self.brake {
            let left = self.brake - time;
            let middle = self.stop - 0.5 * self.acceleration * left * left;
            return run("brake", middle, self.acceleration * left);
        }
        time -= self.brake;
        if time < self.dwell {
            return run("dwell", self.stop, 0.0);
        }
        time -= self.dwell;
        if time < self.accelerate {
            let middle = self.stop + 0.5 * self.acceleration * time * time;
            return run("depart", middle, self.acceleration * time);
        }
        time -= self.accelerate;
        if time < self.cruise_out {
            let at_speed = self.stop + 0.5 * self.acceleration * self.accelerate * self.accelerate;
            let middle = (at_speed + self.speed_out * time).min(self.exit);
            return run("depart", middle, self.speed_out);
        }
        run(BETWEEN_TRAINS, self.exit, 0.0)
    }
}

const BETWEEN_TRAINS: &str = "hidden";

/// What a train does at some time.
struct Run {
    phase: &'static str,
    /// Metres from the start of the track to the middle of the train.
    middle: f64,
    speed: f64,
}

/// Put the trains where they are by now.
pub(super) fn move_trains(
    time: Res<Time>,
    mut trains: ResMut<Trains>,
    meshes: Res<MeshRegistry>,
    mut world: ResMut<RuntimeWorld>,
) {
    let started = *trains.started.get_or_insert(time.elapsed());
    trains.clock = (time.elapsed() - started).as_secs_f64() + trains.time_offset;
    // Whoever waits for a change of the world waits for a new map.
    trains.place(trains.clock, &meshes, world.bypass_change_detection());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consist_loads_when_only_sidecar_and_car_mesh_are_present() {
        let folder = tempfile::tempdir().unwrap();
        let car = folder.path().join("car.akm");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/meshes/old-tree-1.akm");
        std::fs::copy(sample, car).unwrap();
        std::fs::write(
            folder.path().join("train.json"),
            r#"{"consist":[{"mesh":"car.akm","length_m":18.0}]}"#,
        )
        .unwrap();
        assert!(!folder.path().join("train.akm").exists());
        let mut meshes = HashMap::new();
        let cars = load_cars("train.akm", &[folder.path().into()], 1.0, &mut meshes);
        assert_eq!(cars.len(), 1);
        assert_eq!(cars[0].mesh, "car.akm");
        assert!(meshes.contains_key("car.akm"));
    }
}
