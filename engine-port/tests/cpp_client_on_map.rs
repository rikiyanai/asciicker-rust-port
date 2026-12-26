//! The real C++ game plays on the map of the port against the Rust server: it walks over the
//! terrain and fights an enemy of the map. Build it as for `crates/sim/tests/cpp_client.rs`, with
//! all meshes of the map in `assets/meshes` beside `client.exe`, and run this with
//! `ASCIICKER_CPP_SERVER=<folder of client.exe> cargo test
//! --test cpp_client_on_map -- --ignored --test-threads 1`.

#[path = "../crates/sim/tests/common/cpp_client.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_sim::a3d::{Instance, Map};
use asciicker_sim::map_data::{EnemyGenerator, MapData, MapItem, PlayerStart};
use asciicker_sim::movement::{Mount, MoveInput, MoveState, StepWorld, Surroundings, step};
use asciicker_sim::protocol::*;
use asciicker_sim::server::WATER;
use asciicker_sim::transport::Limits;
use common::*;

const SWORD: u16 = 409;
const MAP: &str = "port.a3d";
/// The enemies of the map come first, the companions after them.
const ENEMY: u16 = NPC_ID_BASE;

/// The C++ game Ann and the Rust client Bob on a server of their own.
struct Game {
    host: Host,
    ann: CppClient,
    bob: RustClient,
}

impl Game {
    fn start(data: MapData, land: Arc<dyn Surroundings>) -> Self {
        Self::on(Host::start(4, Limits::default(), data, land))
    }

    fn on(mut host: Host) -> Self {
        let mut ann = CppClient::start(&host, "Ann", "adventurer", MAP);
        let clients = &mut [&mut ann];
        play_until(&mut host, clients, None, 90, "Ann joins", |cpp, _| {
            cpp[0].is_playing()
        });
        let mut bob = RustClient::join(&host, "Bob");
        let both = |cpp: &[&mut CppClient], bob: Option<&RustClient>| {
            let world = bob.unwrap().session.world();
            world.actor(0).is_some() && cpp[0].report.players.contains_key(&1)
        };
        play_until(&mut host, clients, Some(&mut bob), 10, "Bob joins", both);
        Self { host, ann, bob }
    }

    fn play(&mut self, time: Duration, mut look: impl FnMut(&Report, &RustClient)) {
        let begin = Instant::now();
        let clients = &mut [&mut self.ann];
        let bob = Some(&mut self.bob);
        play_until(&mut self.host, clients, bob, 60, "playing", |cpp, bob| {
            look(&cpp[0].report, bob.unwrap());
            begin.elapsed() > time
        });
    }

    /// Where Ann is, once both games show her at rest in the same place.
    fn place_of_ann(&mut self) -> [f32; 3] {
        self.play(Duration::from_millis(1500), |_, _| ());
        let theirs = self.ann.report.pos;
        let ours = self.bob.session.world().actor(0).unwrap().state.pos;
        assert!(
            distance(theirs, ours) < 0.5 && (theirs[2] - ours[2]).abs() < 2.0,
            "{theirs:?} is {ours:?}"
        );
        theirs
    }

    /// Who is this creature, as long as nobody rides it.
    fn creature(&self, definition: u16) -> u16 {
        let mut items = self.bob.session.world().items();
        let item = items.find(|item| item.definition == definition);
        item.expect("a creature").owner
    }

    /// Ann walks toward somebody, as far as she sees them, and around what is in the way.
    fn walk_to(&mut self, whom: u16, is_there: impl Fn(&Report) -> bool) {
        let [x, y] = [57.4f32.to_radians().sin(), 57.4f32.to_radians().cos()];
        // The view of the map is turned.
        let ways = [
            ("w", [x, y]),
            ("d", [y, -x]),
            ("s", [-x, -y]),
            ("a", [-y, x]),
        ];
        let mut turns = 0;
        for _ in 0..80 {
            let (from, to) = (self.ann.report.pos, self.ann.report.npcs[&whom].1);
            let along = |way: [f32; 2]| way[0] * (to[0] - from[0]) + way[1] * (to[1] - from[1]);
            let best = (0..4).max_by(|&a, &b| along(ways[a].1).total_cmp(&along(ways[b].1)));
            let (key, _) = ways[(best.unwrap() + turns) % 4];
            // The last steps are short.
            let time = (distance(from, to) * 15.0).clamp(60.0, 500.0) as u64;
            self.ann.tell(&format!("down {key}"));
            self.play(Duration::from_millis(time), |_, _| ());
            self.ann.tell(&format!("up {key}"));
            self.play(Duration::from_millis(100), |_, _| ());
            if is_there(&self.ann.report) {
                return;
            }
            let is_held = time == 500 && distance(self.ann.report.pos, from) < 3.0;
            turns = if is_held { turns + 1 } else { 0 };
        }
        panic!("she does not get there: {:?}", self.ann.report);
    }
}

/// Returns the heights at which she rested.
fn walks((mut data, land): (MapData, Arc<dyn Surroundings>)) -> Vec<f32> {
    // They would shoot at her.
    data.enemy_generators.clear();
    let start = data.player_start.unwrap().pos;
    let mut game = Game::start(data, land);
    let mut last = game.place_of_ann();
    assert!(distance(last, start) < 0.5, "{last:?} is {start:?}");
    let mut heights = vec![last[2]];
    let mut blocked = Vec::new();
    for key in ["w", "d", "s", "a"] {
        game.ann.tell(&format!("down {key}"));
        game.play(Duration::from_secs(4), |_, _| ());
        game.ann.press("space");
        game.play(Duration::from_secs(1), |_, _| ());
        game.ann.tell(&format!("up {key}"));
        let pos = game.place_of_ann();
        println!("{key}: {last:?} to {pos:?}");
        if distance(last, pos) <= 10.0 {
            blocked.push(key);
        }
        last = pos;
        heights.push(pos[2]);
    }
    // A rock can be in her way, depending on when exactly she jumps.
    assert!(blocked.len() <= 1, "she is stuck: {blocked:?}");
    heights.sort_by(f32::total_cmp);
    heights
}

/// Enemies of the map, and the place 10 units from them with the least difference in height, both
/// on the way and where they may appear.
fn place_to_fight(data: &MapData, land: &dyn Surroundings) -> (EnemyGenerator, [f32; 3]) {
    // Where somebody stands who falls down there, on a mesh or on the ground.
    let standing = |x: f32, y: f32| {
        let ground = land.ground_below(x.into(), y.into())?;
        let mut state = MoveState::standing([x, y, ground + 1.0]);
        for i in 1..=200 {
            let around = StepWorld {
                map: land,
                blocks: &[],
                sphere: None,
                water: WATER,
                time_us: i * 15_000,
            };
            state = step(&state, &MoveInput::default(), Mount::None, &around).0;
        }
        Some(state.pos)
    };
    let places = data.enemy_generators.iter().flat_map(|enemies| {
        [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].map(|way| (enemies, way))
    });
    let places = places.filter_map(|(enemies, (dx, dy))| {
        let [x, y, _] = enemies.pos;
        let way = [10.0, 7.5, 5.0, 2.5, 0.0].map(|far| (dx * far, dy * far));
        let around = [(-5.0, -5.0), (-5.0, 4.0), (4.0, -5.0), (4.0, 4.0)];
        let stands = way.iter().chain(&around);
        let stands = stands.map(|(dx, dy)| standing(x + dx, y + dy));
        let stands: Vec<[f32; 3]> = stands.collect::<Option<_>>()?;
        let heights = || stands.iter().map(|pos| pos[2]);
        let lowest = heights().fold(f32::MAX, f32::min);
        let range = heights().fold(f32::MIN, f32::max) - lowest;
        (lowest > WATER).then_some((range, *enemies, stands[0]))
    });
    let best = places.min_by(|a, b| a.0.total_cmp(&b.0));
    let (range, enemies, pos) = best.expect("enemies on dry land");
    assert!(range < 10.0, "no level ground: {range}");
    (enemies, pos)
}

/// Whoever wins, both games must have seen the same fight.
fn fights(data: MapData, land: Arc<dyn Surroundings>) {
    let mut game = Game::start(data, land);
    // Of Ann and the enemy, as the C++ game and as the Rust client show it.
    let mut health: [[Vec<i64>; 2]; 2] = Default::default();
    let begin = Instant::now();
    let is_over = |health: &[Vec<i64>; 2]| health.iter().any(|health| health.last() == Some(&0));
    while !health.iter().all(is_over) {
        assert!(begin.elapsed().as_secs() < 60, "nobody won: {health:?}");
        let report = &game.ann.report;
        let enemy = report.npcs.get(&ENEMY);
        if enemy.is_some_and(|(_, pos)| distance(*pos, report.pos) < 3.4) {
            game.ann.press("enter");
        }
        game.play(Duration::from_millis(100), |report, bob| {
            let world = bob.session.world();
            let ours = [0, ENEMY].map(|id| world.actor(id).map(|actor| actor.state.hp.into()));
            let theirs = [
                Some(report.me[3]),
                report.npcs.get(&ENEMY).map(|(state, _)| state[1]),
            ];
            for (health, now) in health.iter_mut().zip([theirs, ours]) {
                for (health, now) in health.iter_mut().zip(now) {
                    if let Some(now) = now.filter(|now| health.last() != Some(now)) {
                        health.push(now);
                    }
                }
            }
        });
    }
    println!("health of Ann and the enemy: {:?}", health[0]);
    let items = &game.ann.report.items;
    assert!(items.values().any(|item| item[0] == SWORD));
    assert!(health[0][1].len() > 1, "Ann never hit: {health:?}");
    // The enemy may strike before both games have shown the beginning.
    for (theirs, ours) in health[0].iter().zip(&health[1]) {
        assert!(
            theirs.len().abs_diff(ours.len()) <= 1
                && (theirs.ends_with(ours) || ours.ends_with(theirs)),
            "{health:?}"
        );
    }

    let is_back = |cpp: &[&mut CppClient], _: Option<&RustClient>| {
        let report = &cpp[0].report;
        cpp[0].is_playing()
            && report
                .npcs
                .get(&ENEMY)
                .is_some_and(|(state, _)| state[1] > 0)
    };
    let clients = &mut [&mut game.ann];
    let bob = Some(&mut game.bob);
    play_until(&mut game.host, clients, bob, 30, "coming back", is_back);
}

/// A map, by default that of the port, also as a file for the C++ game.
fn load(map: Option<&str>) -> (MapData, Arc<dyn Surroundings>) {
    let choice = MapChoice {
        map: map.map(str::to_string),
        ..MapChoice::default()
    };
    let loaded = load_map(&choice, &Progress::default()).expect("map");
    // The C++ game refuses the items of old maps. It gets all items from the server.
    let mut file = Map::read(&std::fs::read(&loaded.map.path).unwrap()).unwrap();
    file.instances
        .retain(|instance| !matches!(instance, Instance::Item { .. }));
    let path = folder().join("assets/a3d").join(MAP);
    std::fs::write(path, file.write().unwrap()).unwrap();
    let land = MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes);
    (loaded.map.data, Arc::new(land))
}

/// The map with one enemy, and with a sword where the players start beside it.
fn with_one_enemy(data: &MapData, land: &dyn Surroundings) -> MapData {
    let (mut enemies, pos) = place_to_fight(data, land);
    println!(
        "the fight begins at {pos:?}, the enemy at {:?}",
        enemies.pos
    );
    // Ann does not run after those who shoot.
    enemies.crossbow = 0;
    enemies.alive_max = 1;
    // 8 seconds, as a power of two. The map can let the test wait for longer than it does.
    (enemies.revive_min, enemies.revive_max) = (3, 3);
    let start = PlayerStart {
        pos,
        yaw: 0.0,
        dir: 0.0,
    };
    let sword = MapItem {
        definition: SWORD,
        style: 0,
        pos,
        story_id: -1,
    };
    MapData {
        enemy_generators: vec![enemies],
        player_start: Some(start),
        // While it loads the map, the C++ game forgets what comes after the first 32 messages.
        items: vec![sword],
    }
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_walks_on_the_map_of_the_port() {
    let heights = walks(load(None));
    assert!(heights[4] - heights[0] > 20.0, "level ground: {heights:?}");
}

/// `scripts/fetch_assets.sh` gets this map.
#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_walks_on_the_fresh_map() {
    walks(load(Some("a3d/numabe/fresh_map.a3d")));
}

/// The C++ game does not know the creatures of Y92. It shows them all, does not take one by itself,
/// and is hunted by the wild one.
#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_visits_the_creatures_of_the_map() {
    let (mut data, land) = load(None);
    data.enemy_generators.clear();
    // She would take the bee, and riders are not hunted.
    data.items.clear();
    let mut host = Host::start(4, Limits::default(), data, land);
    host.settle("original_game_map_y8");
    let mut game = Game::on(host);
    let [silver, wild] = [432, 433];
    let ids: Vec<u16> = (430..=433).map(|kind| game.creature(kind)).collect();
    let is_there = |id| game.ann.report.npcs[id].0[0] == i64::from(life::ALIVE);
    assert!(ids.iter().all(is_there), "{:?}", game.ann.report.npcs);

    let spider = game.creature(silver);
    let is_beside = |report: &Report| distance(report.npcs[&spider].1, report.pos) < 1.5;
    game.walk_to(spider, is_beside);
    game.play(Duration::from_secs(1), |_, _| ());
    let place = game.bob.session.world().actor(spider).unwrap().state.pos;
    assert!(distance(place, game.ann.report.npcs[&spider].1) < 0.5);
    assert_eq!(game.creature(silver), spider, "it is still free");
    assert_eq!(game.ann.report.me[3], 100);

    let spider = game.creature(wild);
    game.walk_to(spider, |report| report.me[3] < 100);
    game.play(Duration::from_secs(1), |_, _| ());
    assert!(game.ann.is_playing() && game.ann.end.is_none());
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_fights_on_the_map_of_the_port() {
    let (data, land) = load(None);
    fights(with_one_enemy(&data, &*land), land);
}
