//! Plays the game without a window: from the keys through session and server to what the
//! screen shows.

use std::f32::consts::PI;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::time::Duration;

use asciicker_engine::actors::items::{HeldPreview, WorldItems};
use asciicker_engine::actors::{Actor, ActorsPlugin, LocalPlayer};
use asciicker_engine::asset_loader::a3d_terrain::{A3dTerrain, TerrainPatch};
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::audio::ActorSound;
use asciicker_engine::game::GamePlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::input::{InputPlugin, Intent, Screen, Situation, UiAreas, UiState, UiTarget};
use asciicker_engine::maps::{CurrentMap, MapChoice, MapStatus, available_maps, shared_name};
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::WaterConfig;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::camera::{GameCamera, camera_update_system};
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::PlacedMeshes;
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::SpriteQueue;
use asciicker_engine::script::ScriptPlugin;
use asciicker_engine::session::{Game, SessionPlugin, SessionSet};
use asciicker_engine::settings::{Settings, SettingsPlugin};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::ui::UiPlugin;
use asciicker_engine::ui::data::{
    ActorKind, ConnectionState, LocalVitals, OwnedItems, PickupItems, RemoteActors, SpeechFeed,
};
use asciicker_engine::ui::menu::{HasGame, MenuNotice, Session};
use asciicker_engine::ui::talk::SayText;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::a3d::Geometry;
use asciicker_sim::appearance::Life;
use asciicker_sim::map_data::{EnemyGenerator, MapData, MapItem, PlayerStart};
use asciicker_sim::protocol::TICK_US;
use asciicker_sim::transport::{Health, Limits, ServerTransport, WsServer, WsServerConfig};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::MouseMotion;
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowEvent;

const GROUND: f32 = 100.0;
const SWORD: u16 = 409;
const CROSSBOW: u16 = 417;
const BLOCK: u16 = 420;
const STEPS: u16 = 422;
const WILD_SPIDER: u16 = 433;
/// The finger that walks.
const THUMB: u64 = 7;

/// A player at the keyboard.
struct Player(App);

fn item(definition: u16, x: f32, y: f32) -> MapItem {
    MapItem {
        definition,
        style: 0,
        pos: [x, y, 0.0],
        story_id: -1,
    }
}

fn enemies(count: i32, x: f32, y: f32) -> EnemyGenerator {
    EnemyGenerator {
        pos: [x, y, GROUND],
        alive_max: count,
        revive_min: 20,
        revive_max: 20,
        ..EnemyGenerator::default()
    }
}

/// Level ground of 320 x 320 with these things on it. Players start in the middle.
fn meadow(items: Vec<MapItem>, enemy_generators: Vec<EnemyGenerator>) -> (A3dTerrain, CurrentMap) {
    let patch = |x, y| TerrainPatch {
        x,
        y,
        height: [[GROUND as u16; 5]; 5],
        visual: [[0; 8]; 8],
        diag: 0,
    };
    let patches = (-20..20).flat_map(|y| (-20..20).map(move |x| patch(x, y)));
    let start = PlayerStart {
        pos: [0.0, 0.0, GROUND],
        yaw: 0.0,
        dir: 0.0,
    };
    let map = CurrentMap {
        path: "meadow.a3d".into(),
        geometry: Geometry::Flat,
        start,
        water: 55.0,
        markers: Vec::new(),
        data: MapData {
            items,
            enemy_generators,
            player_start: Some(start),
        },
    };
    let terrain = A3dTerrain {
        patches: patches.collect(),
    };
    (terrain, map)
}

impl Player {
    fn new(session: Session, (terrain, map): (A3dTerrain, CurrentMap)) -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_micros(
                TICK_US,
            )))
            .insert_resource(AsciiCellGrid::new(100, 80))
            .insert_resource(RenderConfig {
                ascii_width: 100,
                ascii_height: 80,
            })
            .insert_resource(WaterConfig {
                water_z: 0.0,
                ripple_time: 0.0,
            })
            .insert_resource(RuntimeTerrain::build_from_parsed(&terrain))
            .insert_resource(map)
            .insert_resource(MapStatus::Ready)
            .insert_resource(session)
            .init_resource::<MapChoice>()
            .init_resource::<RuntimeWorld>()
            .init_resource::<MeshRegistry>()
            .init_resource::<SpriteRegistry>()
            .init_resource::<SpriteQueue>()
            .init_resource::<GameCamera>()
            .add_message::<ActorSound>()
            .add_plugins((
                InputPlugin,
                UiPlugin,
                ActorsPlugin,
                GamePlugin,
                SessionPlugin,
                ScriptPlugin,
                SettingsPlugin { is_saved: false },
            ))
            // Part of the renderer. Only what is on the screen can be picked up.
            .add_systems(Update, camera_update_system.after(SessionSet));
        let mut player = Self(app);
        player.0.update();
        player.start();
        player
    }

    fn start(&mut self) {
        self.set_state(GameState::Loading);
    }

    fn set_state(&mut self, state: GameState) {
        let mut next = self.0.world_mut().resource_mut::<NextState<GameState>>();
        next.set(state);
    }

    fn get<R: Resource>(&self) -> &R {
        self.0.world().resource::<R>()
    }

    fn state(&self) -> GameState {
        *self.get::<State<GameState>>().get()
    }

    fn body(&mut self) -> Option<Actor> {
        let world = self.0.world_mut();
        let mut bodies = world.query_filtered::<&Actor, With<LocalPlayer>>();
        bodies.single(world).ok().cloned()
    }

    fn pos(&self) -> [f32; 3] {
        self.get::<LocalVitals>().pos
    }

    /// Plays on until something is true, at most for some seconds of the game.
    fn wait(&mut self, what: &str, seconds: u32, mut is_true: impl FnMut(&mut Self) -> bool) {
        for _ in 0..seconds * 30 {
            if is_true(self) {
                return;
            }
            self.0.update();
        }
        panic!("in vain: {what}, at {:?}", self.pos());
    }

    fn begin(&mut self) {
        self.wait("play", 5, |player| {
            player.state() == GameState::Playing && player.body().is_some()
        });
        assert!(self.get::<ConnectionState>().is_online);
    }

    fn key(&mut self, code: KeyCode, text: Option<&str>, state: ButtonState) {
        self.0
            .world_mut()
            .write_message(WindowEvent::KeyboardInput(KeyboardInput {
                key_code: code,
                logical_key: Key::Character(text.unwrap_or_default().into()),
                state,
                text: text.map(Into::into),
                repeat: false,
                window: Entity::PLACEHOLDER,
            }));
    }

    fn hold(&mut self, code: KeyCode) {
        self.key(code, None, ButtonState::Pressed);
    }

    fn release(&mut self, code: KeyCode) {
        self.key(code, None, ButtonState::Released);
    }

    fn tap(&mut self, code: KeyCode, text: &str) {
        self.key(code, Some(text), ButtonState::Pressed);
        self.0.update();
        self.release(code);
        self.0.update();
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, [x, y]: [i32; 2]) {
        self.0
            .world_mut()
            .write_message(WindowEvent::TouchInput(TouchInput {
                phase,
                position: IVec2::new(x, y).as_vec2(),
                window: Entity::PLACEHOLDER,
                force: None,
                id,
            }));
    }

    /// Where something of the interface is.
    fn cell_of(&self, wanted: UiTarget) -> Option<[i32; 2]> {
        let areas = self.get::<UiAreas>();
        let mut cells = (0..80).flat_map(|y| (0..100).map(move |x| [x, y]));
        cells.find(|&cell| areas.hit(cell, |target| target == wanted).is_some())
    }

    /// Touches a cell for a moment, with another finger than the one that walks.
    fn tap_cell(&mut self, [column, row]: [i32; 2]) {
        let place = [6 + column * 8 + 4, 6 + (79 - row) * 8 + 4];
        assert_eq!(self.get::<Screen>().cell(place), [column, row]);
        self.touch(THUMB + 1, TouchPhase::Started, place);
        self.play(1);
        self.touch(THUMB + 1, TouchPhase::Ended, place);
        self.play(1);
    }

    fn play(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.0.update();
        }
    }

    /// Types into the talk box.
    fn say(&mut self, text: &str) {
        self.tap(KeyCode::Tab, "\t");
        for i in 0..text.len() {
            self.tap(KeyCode::KeyA, &text[i..=i]);
        }
        self.tap(KeyCode::Tab, "\t");
        self.tap(KeyCode::Escape, "");
    }

    fn heard(&self) -> Vec<String> {
        let texts = self.get::<SpeechFeed>().0.iter().map(|speech| &speech.text);
        texts
            .map(|text| String::from_utf8_lossy(text).into())
            .collect()
    }

    /// Whether the own jump sounds just now.
    fn is_jump_heard(&self) -> bool {
        let mut sounds = self
            .get::<Messages<ActorSound>>()
            .iter_current_update_messages();
        sounds.any(|sound| {
            matches!(
                sound,
                ActorSound::Seen {
                    own: true,
                    jumping: true,
                    ..
                }
            )
        })
    }

    fn sees_text(&self, text: &str) -> bool {
        let glyphs = &self.get::<AsciiCellGrid>().char_indices;
        let screen: String = glyphs.iter().map(|&gl| gl as u8 as char).collect();
        screen.contains(text)
    }

    /// Looks so that forward leads to a place.
    fn face(&mut self, [x, y]: [f32; 2]) {
        let [from_x, from_y, _] = self.pos();
        let yaw = (y - from_y).atan2(x - from_x) * 180.0 / PI - 90.0;
        self.0.world_mut().resource_mut::<Intent>().yaw = yaw;
    }

    fn distance(&self, [x, y]: [f32; 2]) -> f32 {
        let [from_x, from_y, _] = self.pos();
        (x - from_x).hypot(y - from_y)
    }

    fn walk_to(&mut self, place: [f32; 2], reach: f32) {
        self.hold(KeyCode::KeyW);
        self.wait("arrive", 30, |player| {
            player.face(place);
            player.distance(place) < reach
        });
        self.release(KeyCode::KeyW);
        self.play(60);
    }

    fn owns(&self, label: &str, is_equipped: bool) -> bool {
        let items = &self.get::<OwnedItems>().0;
        items
            .iter()
            .any(|item| item.label.contains(label) && item.is_equipped == is_equipped)
    }
}

#[test]
fn a_player_walks_with_the_keys() {
    let mut player = Player::new(Session::Single, meadow(Vec::new(), Vec::new()));
    player.begin();
    assert!(player.distance([0.0; 2]) < 0.01);

    player.hold(KeyCode::KeyW);
    player.play(60);
    let [x, y, z] = player.pos();
    assert!(x.abs() < 0.01 && y > 20.0, "forward is north, not {x} {y}");
    assert!((z - GROUND).abs() < 1.0);
    player.release(KeyCode::KeyW);
    player.play(60);
    let stop = player.pos();
    player.play(30);
    assert!(player.distance([stop[0], stop[1]]) < 0.1, "still walking");
    let camera = player.get::<GameCamera>().pos;
    assert!(player.distance([camera[0], camera[1]]) < 0.1);

    assert!(!player.is_jump_heard());
    player.tap(KeyCode::Space, " ");
    player.wait("hear the jump", 1, |player| player.is_jump_heard());
    player.play(5);
    assert!(player.pos()[2] > GROUND + 10.0, "in the air");
    player.play(60);
    assert!((player.pos()[2] - GROUND).abs() < 1.0);

    let turned = player.get::<Intent>().yaw;
    player.hold(KeyCode::KeyE);
    player.play(10);
    player.release(KeyCode::KeyE);
    player.play(1);
    assert_ne!(player.get::<Intent>().yaw, turned);
    assert_eq!(player.get::<GameCamera>().yaw, player.get::<Intent>().yaw);
}

/// The picture can take long at any time between two messages to the server. The turn made then is
/// what the player sees, and what the server hears.
#[test]
fn turns_with_keys_and_mouse_survive_slow_frames() {
    let mut player = Player::new(Session::Single, meadow(Vec::new(), Vec::new()));
    player.begin();
    player.tap(KeyCode::KeyV, "v");
    let frames = |player: &mut Player, count, milliseconds| {
        let length = Duration::from_millis(milliseconds);
        player
            .0
            .insert_resource(TimeUpdateStrategy::ManualDuration(length));
        player.play(count);
    };
    for fast_frames in 40..46 {
        for (with_mouse, with_key) in [(true, false), (false, true), (true, true)] {
            frames(&mut player, fast_frames, 7);
            let before = player.get::<Intent>().yaw;
            if with_key {
                player.hold(KeyCode::KeyE);
            }
            if with_mouse {
                player
                    .0
                    .world_mut()
                    .write_message(WindowEvent::MouseMotion(MouseMotion {
                        delta: Vec2::new(100.0, 0.0),
                    }));
            }
            frames(&mut player, 1, 260);
            if with_key {
                player.release(KeyCode::KeyE);
            }
            // As in C++, mouse look takes precedence over a turn key in the same frame.
            let turned = if with_mouse { 15.0 } else { 45.0 };
            frames(&mut player, 60, 7);
            let yaw = player.get::<Intent>().yaw;
            let off = |yaw: f32| (yaw - before - turned + 180.0).rem_euclid(360.0) - 180.0;
            let state = player.get::<Game>().client().unwrap().me().unwrap().state;
            println!(
                "{fast_frames} mouse={with_mouse} key={with_key}: {before} to {yaw}, server {}",
                state.yaw
            );
            assert!(off(yaw).abs() < 0.5, "from {before} to {yaw}");
            assert!(off(state.yaw).abs() < 0.5, "server at {}", state.yaw);
        }
    }
}

#[test]
fn a_script_moves_the_player_instead_of_the_keys() {
    let mut player = Player::new(Session::Single, meadow(Vec::new(), Vec::new()));
    player.begin();
    player.say("\\ak.requestMove([0, 1, 1])");
    player.hold(KeyCode::KeyS);
    player.wait("walk forward", 10, |player| player.pos()[1] > 10.0);
    assert!(player.heard().is_empty(), "scripts are not said");

    // Without a share of its own the script and the key cancel each other out.
    player.say("\\ak.requestMove([0, 1, 0])");
    player.play(60);
    let [x, y, _] = player.pos();
    player.play(30);
    assert!(player.distance([x, y]) < 0.1, "still walking");
    player.say("\\ak.requestMove([0, 0, 0])");
    player.wait("walk back", 10, |player| player.pos()[1] < 5.0);
    player.release(KeyCode::KeyS);

    player.say("\\ak.requestJump()");
    player.wait("jump", 2, |player| player.pos()[2] > GROUND + 10.0);
    player.wait("land", 5, |player| player.pos()[2] < GROUND + 1.0);

    player.say("\\ak.requestMove([0, 1, 1])");
    player.start();
    player.play(1);
    player.begin();
    player.play(30);
    assert!(player.distance([0.0; 2]) < 0.01, "a new game");
}

#[test]
fn a_script_sees_the_game_and_decides_what_is_said() {
    let mut player = Player::new(Session::Single, meadow(Vec::new(), Vec::new()));
    player.begin();
    player.say("\\this.p=[]; ak.getPos(this.p); akPrint('at', this.p.map(Math.round), ak.getName(), ak.getWater())");
    assert!(player.sees_text("at 0,0,100 player 55"));
    player.say("\\this.p=[]; ak.getLight(this.p); akPrint(this.p, ak.isGrounded(), ak.getMount())");
    assert!(player.sees_text("1,0,1,0.5 true 0"));
    player.say("\\nothing");
    assert!(player.sees_text("Exception: ReferenceError: nothing is not defined"));

    player.say("\\ak.onSay(t => t != 'secret')");
    player.say("secret");
    player.say("hello");
    assert_eq!(player.heard(), ["hello"]);
    player.say("\\ak.requestSay('secret')");
    assert_eq!(
        player.heard(),
        ["hello", "secret"],
        "only what is typed is asked for"
    );

    player.say("\\this.n=0; ak.onFrame(() => { if (++this.n == 30) akPrint('thirty frames') })");
    assert!(!player.sees_text("thirty frames"));
    player.play(30);
    assert!(player.sees_text("thirty frames"));
    player.play(300);
    assert!(!player.sees_text("thirty frames"), "old lines go");
}

#[test]
fn the_camera_follows_a_player_around_a_sphere() {
    let (terrain, map) = meadow(Vec::new(), Vec::new());
    let map = CurrentMap {
        geometry: Geometry::Spherical,
        ..map
    };
    let mut player = Player::new(Session::Single, (terrain, map));
    player.begin();
    player.hold(KeyCode::KeyD);
    player.play(90);
    player.release(KeyCode::KeyD);
    player.hold(KeyCode::KeyW);
    player.play(90);
    let corner = player.pos();
    player.play(20);
    let pos = player.pos();

    let camera = player.get::<GameCamera>();
    let planet = camera.planet.expect("a planet");
    let [east, north] = planet.way_to([corner[0], corner[1]]);
    assert!(
        north < -10.0 && east.abs() < 0.01 * -north,
        "who walks straight on has left {corner:?} behind, not at {east} {north}"
    );
    let [column, _] = camera.project_to_cell(pos).expect("in view");
    assert!((column - 50).abs() <= 1, "in the middle, not at {column}");

    assert!(!planet.first_person);
    player.tap(KeyCode::KeyV, "v");
    let planet = player.get::<GameCamera>().planet.expect("a planet");
    assert!(planet.first_person);
}

/// Picks up a sword, stands still, and tells whether the player beats the enemy that comes.
/// `defends` is called before each frame with the place of the enemy. As in the recorded duels of
/// the C++ server the enemy is 40 away. It would not notice somebody at more than 50.
fn wins_a_fight(auto_attack: bool, defends: impl Fn(&mut Player, [f32; 2])) -> bool {
    let map = meadow(vec![item(SWORD, 0.0, 20.0)], vec![enemies(1, 0.0, 60.0)]);
    let mut player = Player::new(Session::Single, map);
    fight(&mut player, auto_attack, defends).is_some()
}

/// Returns where the enemy lies in the end.
fn fight(
    player: &mut Player,
    auto_attack: bool,
    defends: impl Fn(&mut Player, [f32; 2]),
) -> Option<[f32; 2]> {
    player.0.world_mut().resource_mut::<Settings>().auto_attack = auto_attack;
    player.begin();
    player.wait("see the enemy", 5, |player| {
        !player.get::<RemoteActors>().0.is_empty()
    });
    let items = player.get::<WorldItems>().0.len();

    player.hold(KeyCode::KeyW);
    player.wait("find the sword", 10, |player| player.owns("sword", true));
    assert_eq!(player.get::<WorldItems>().0.len(), items - 1);
    player.release(KeyCode::KeyW);

    // At 30 frames per second a player would swing every 16 ticks instead of 15.
    let frame = Duration::from_micros(16_667);
    let time = TimeUpdateStrategy::ManualDuration(frame);
    player.0.insert_resource(time);
    for _ in 0..60 * 60 {
        let all = &player.get::<RemoteActors>().0;
        let mut all = all.iter().filter(|actor| actor.kind == ActorKind::Enemy);
        let enemy = all.next().expect("an enemy");
        let place = [enemy.pos[0], enemy.pos[1]];
        if !enemy.is_alive {
            return Some(place);
        }
        if player.get::<LocalVitals>().hp == 0 {
            return None;
        }
        defends(player, place);
        player.0.update();
        // The server measures the time between two swings with its own clock.
        std::thread::sleep(frame);
    }
    panic!("nobody won");
}

fn press_r(player: &mut Player) {
    player.key(KeyCode::KeyR, Some("r"), ButtonState::Pressed);
    player.release(KeyCode::KeyR);
}

fn swing_in_reach(player: &mut Player, enemy: [f32; 2]) {
    player.face(enemy);
    if player.get::<Situation>().target_in_reach {
        press_r(player);
    }
}

/// The recorded duels of the C++ server that are fought like this (`duel_contact`) are all won.
/// "In reach" is where the enemy is on the server; see `fights_by_the_picture`.
#[test]
fn a_player_wins_who_swings_at_an_enemy_in_reach() {
    assert_wins(false, swing_in_reach);
}

/// The server rolls dice, so that a single fight can be lost by chance.
fn assert_wins(auto_attack: bool, defends: impl Fn(&mut Player, [f32; 2]) + Sync) {
    let won = wins(6, 1, auto_attack, defends);
    assert!(won >= 5, "{won} of 6 fights won");
}

/// How many fights are won by some players at the same time, one after the other by each.
fn wins(
    players: usize,
    fights: usize,
    auto_attack: bool,
    defends: impl Fn(&mut Player, [f32; 2]) + Sync,
) -> usize {
    std::thread::scope(|scope| {
        let fight = || {
            (0..fights)
                .filter(|_| wins_a_fight(auto_attack, &defends))
                .count()
        };
        let threads: Vec<_> = (0..players).map(|_| scope.spawn(fight)).collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .sum()
    })
}

/// The own figure follows the server a little later, in C++ as well. Who swings when the enemy
/// looks near enough misses after a push and loses some fights: 40 of 60 were won on 2026-12-23.
#[test]
#[ignore = "a measurement"]
fn fights_by_the_picture() {
    let won = wins(12, 5, false, |player, enemy| {
        player.face(enemy);
        if player.distance(enemy) < 3.4 {
            press_r(player);
        }
    });
    println!("{won} of 60 fights won");
}

/// Nobody hits companions, and swinging at them would leave no time for enemies.
#[test]
fn the_companion_is_no_target() {
    let map = meadow(vec![item(CROSSBOW, 0.0, 5.0)], Vec::new());
    let mut player = Player::new(Session::Single, map);
    player.begin();
    player.wait("take the crossbow", 10, |player| {
        player.owns("crossbow", true)
    });
    player.play(30);
    let near = &player.get::<RemoteActors>().0;
    let companion = near.iter().find(|actor| actor.kind == ActorKind::Creature);
    let [x, y, _] = companion.expect("a companion").pos;
    assert!(player.distance([x, y]) < 14.0, "the crossbow reaches it");
    assert!(!player.get::<Situation>().target_in_reach);
}

#[test]
fn a_player_with_a_sword_wins_without_a_key() {
    assert!(Settings::default().auto_attack);
    assert_wins(true, |_, _| ());
}

/// A sword reaches a wild spider from farther away than it bites, so the automatic attack has to
/// know that, too.
#[test]
fn a_player_who_stands_still_with_a_sword_beats_a_wild_spider_unhurt() {
    let items = vec![item(SWORD, 0.0, 8.0), item(WILD_SPIDER, 0.0, 45.0)];
    let mut player = Player::new(Session::Single, meadow(items, Vec::new()));
    player.begin();
    player.hold(KeyCode::KeyW);
    player.wait("find the sword", 10, |player| player.owns("sword", true));
    player.release(KeyCode::KeyW);
    let is_hunted = |player: &Player| {
        let all = &player.get::<RemoteActors>().0;
        all.iter().any(|actor| actor.kind == ActorKind::Enemy)
    };
    assert!(is_hunted(&player));
    player.wait("beat the spider", 30, |player| !is_hunted(player));
    assert_eq!(player.get::<LocalVitals>().hp, 100);
}

#[test]
fn a_block_is_placed_and_carries_the_player() {
    let mut player = Player::new(
        Session::Single,
        meadow(vec![item(BLOCK, 0.0, 10.0)], Vec::new()),
    );
    player.begin();
    player.walk_to([0.0, 10.0], 5.0);
    take_the_block(&mut player);
    let place = player.get::<HeldPreview>().0.expect("a preview").pos;
    assert!(player.sees_text("P:PLACE"));
    player.tap(KeyCode::KeyP, "p");
    player.wait("see the block", 2, |player| {
        player
            .get::<WorldItems>()
            .0
            .iter()
            .any(|item| item.is_placed)
    });
    let block = player.get::<WorldItems>().0[0];
    assert_eq!(block.pos, place, "it stands where the preview was");
    assert!(player.get::<OwnedItems>().0.is_empty());

    let place = [block.pos[0], block.pos[1]];
    player.face(place);
    player.hold(KeyCode::KeyW);
    player.wait("stand on the block", 10, |player| {
        if player.distance(place) < 6.0 {
            player.key(KeyCode::Space, Some(" "), ButtonState::Pressed);
            player.release(KeyCode::Space);
        }
        player.face(place);
        player.distance(place) < 1.0
    });
    player.release(KeyCode::KeyW);
    player.play(60);
    let height = player.pos()[2] - GROUND;
    assert!((height - 16.0).abs() < 1.0, "{height} above the ground");
    // It was put there on purpose and is not picked up again by itself.
    assert!(player.get::<WorldItems>().0[0].is_placed);
}

/// Only what has a picture is in the strip with the numbers.
fn draw_blocks(player: &mut Player) {
    let sprites = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sprites");
    for sprite in ["legacy-yy-block-angles", "yy-steps-angles"] {
        let sheet = parse_xp(&std::fs::read(format!("{sprites}/{sprite}.xp")).unwrap()).unwrap();
        let mut registry = player.0.world_mut().resource_mut::<SpriteRegistry>();
        let atlas = SpriteAtlas::from_xp(&sheet).unwrap();
        registry.loaded.insert(sprite.to_string(), atlas);
    }
}

/// Takes the block nearby, which goes into the hand.
fn take_the_block(player: &mut Player) {
    draw_blocks(player);
    player.play(30);
    assert!(!player.owns("yy", false), "nobody asked for it");
    player.tap(KeyCode::Digit1, "1");
    player.wait("hold the block", 2, |player| player.owns("yy", true));
    player.play(5);
}

/// `U` puts the block away and takes it in hand again, in the inventory.
#[test]
fn a_block_is_put_away_and_placed_from_the_inventory() {
    let map = meadow(vec![item(BLOCK, 0.0, 10.0)], Vec::new());
    let mut player = Player::new(Session::Single, map);
    player.begin();
    player.walk_to([0.0, 10.0], 5.0);
    take_the_block(&mut player);
    player.tap(KeyCode::KeyI, "i");
    player.tap(KeyCode::KeyU, "u");
    player.wait("put it away", 2, |player| player.owns("yy", false));
    player.play(40);
    assert!(player.owns("yy", false), "it stays there");
    assert!(player.get::<HeldPreview>().0.is_none());
    assert!(!player.sees_text("PLACE"));

    player.tap(KeyCode::KeyP, "p");
    player.wait("hold it", 2, |player| player.owns("yy", true));
    player.tap(KeyCode::KeyP, "p");
    player.wait("place it", 2, |player| {
        player.get::<WorldItems>().0.len() == 1
    });
    assert!(player.get::<WorldItems>().0[0].is_placed);
}

/// Like a visitor who has never seen the inventory: only `1` and `P`, or only fingers.
#[test]
fn a_pile_is_built_up_without_the_inventory() {
    let pile = || meadow((0..3).map(|_| item(BLOCK, 0.0, 10.0)).collect(), Vec::new());
    let placed = |player: &Player| {
        let items = &player.get::<WorldItems>().0;
        items.iter().filter(|item| item.is_placed).count()
    };
    for has_fingers in [false, true] {
        let mut player = Player::new(Session::Single, pile());
        player.0.insert_resource(Screen {
            size: [812, 652],
            cells: [100, 80],
            font: [8, 8],
            origin: [6, 6],
        });
        draw_blocks(&mut player);
        player.begin();
        player.walk_to([0.0, 10.0], 5.0);
        let strip = |player: &Player, slot| player.cell_of(UiTarget::PickupSlot(slot));
        for count in 1..=3 {
            assert!(
                strip(&player, 0).is_some() && strip(&player, 1).is_none(),
                "one for the pile"
            );
            if has_fingers {
                player.tap_cell(strip(&player, 0).unwrap());
            } else {
                player.tap(KeyCode::Digit1, "1");
            }
            player.wait("take one", 2, |player| {
                player.get::<OwnedItems>().0.len() == count
            });
            player.play(5);
        }
        assert!(strip(&player, 0).is_none());
        let is_held = |player: &Player| {
            let items = &player.get::<OwnedItems>().0;
            items.iter().filter(|item| item.is_equipped).count() == 1
        };
        for count in 1..=3 {
            player.wait("hold one", 2, |player| is_held(player));
            player.wait("a place", 2, |player| {
                player.get::<HeldPreview>().0.is_some()
            });
            player.play(1);
            if has_fingers {
                player.tap_cell(
                    player
                        .cell_of(UiTarget::HeldPreview)
                        .expect("a place to tap"),
                );
            } else {
                player.tap(KeyCode::KeyP, "p");
            }
            player.wait("place it", 2, |player| placed(player) == count);
        }
        player.play(30);
        assert!(player.get::<OwnedItems>().0.is_empty());

        // And back, from the same place: a block that is taken goes into the hand again.
        let cell = strip(&player, 0).expect("the nearest one");
        assert!(player.sees_text("PLACED"));
        player.tap_cell(cell);
        player.wait("take it back", 2, |player| placed(player) == 2);
        player.wait("hold it", 2, |player| player.owns("yy", true));
    }
}

/// A player with a phone, who has just walked to a block and sees it in the strip. The thumb is
/// still down.
fn player_with_fingers() -> Player {
    let mut player = Player::new(
        Session::Single,
        meadow(vec![item(BLOCK, 0.0, 20.0)], Vec::new()),
    );
    player.0.insert_resource(Screen {
        size: [812, 652],
        cells: [100, 80],
        font: [8, 8],
        origin: [6, 6],
    });
    draw_blocks(&mut player);
    player.begin();
    player.touch(THUMB, TouchPhase::Started, [500, 500]);
    player.play(1);
    player.touch(THUMB, TouchPhase::Moved, [500, 350]);
    player.wait("see the block in the strip", 5, |player| {
        player.cell_of(UiTarget::PickupSlot(0)).is_some()
    });
    // The server knows only a little later that it is near enough.
    player.play(3);
    player
}

/// Nobody takes blocks and creatures by itself. On a phone one touches them in the strip.
#[test]
fn one_finger_walks_while_another_one_takes_a_block() {
    let mut player = player_with_fingers();
    assert!(!player.owns("yy", false), "nobody asked for it");
    let from = player.pos();
    player.tap_cell(player.cell_of(UiTarget::PickupSlot(0)).unwrap());
    player.wait("take the block", 2, |player| {
        assert!((player.pos()[2] - GROUND).abs() < 1.0, "it does not jump");
        player.owns("yy", true)
    });
    player.play(15);
    assert!(player.pos()[1] > from[1] + 5.0, "it walks on");

    player.touch(THUMB, TouchPhase::Ended, [500, 350]);
    player.play(60);
    let rest = player.pos();
    player.play(15);
    assert_eq!(player.pos(), rest);
}

/// In Y92 an open bag blocked what one did in it, so touching an item did nothing.
#[test]
fn fingers_open_the_bag_and_use_what_is_in_it() {
    const CORNER: [i32; 2] = [2, 77];
    let mut player = player_with_fingers();
    player.touch(THUMB, TouchPhase::Ended, [500, 350]);
    player.tap_cell(player.cell_of(UiTarget::PickupSlot(0)).unwrap());
    player.wait("take the block", 2, |player| player.owns("yy", true));

    player.tap_cell(CORNER);
    assert!(player.get::<UiState>().inventory);
    player.play(2);
    for is_held in [false, true] {
        let mut owned = player.get::<OwnedItems>().0.iter();
        let row = owned.position(|item| item.label.contains("yy")).unwrap();
        let cell = player.cell_of(UiTarget::InventoryRow(row));
        player.tap_cell(cell.expect("the block in the bag"));
        player.wait("put it away, take it", 2, |player| {
            player.owns("yy", is_held)
        });
    }

    player.tap_cell(CORNER);
    assert!(!player.get::<UiState>().inventory);
    player.play(2);
    assert!(player.get::<HeldPreview>().0.is_some());
}

/// Goes to somewhere at this distance or a little less in small steps. After a long way players
/// run on until the server knows that the key is up.
fn approach(player: &mut Player, place: [f32; 2], distance: f32) {
    for _ in 0..100 {
        player.face(place);
        player.hold(KeyCode::KeyW);
        player.play(3);
        player.release(KeyCode::KeyW);
        player.play(15);
        if player.distance(place) <= distance {
            return;
        }
    }
    panic!("not there: {:?}", player.pos());
}

#[test]
fn steps_rise_ahead_of_the_player_and_break_unless_that_is_off() {
    let map = meadow(
        vec![item(STEPS, 0.0, 10.0), item(SWORD, 0.0, 2.0)],
        Vec::new(),
    );
    let mut player = Player::new(Session::Single, map);
    player.begin();
    player.walk_to([0.0, 10.0], 5.0);
    take_the_block(&mut player);
    player.face([100.0, player.pos()[1]]);
    player.hold(KeyCode::KeyW);
    player.play(3);
    player.release(KeyCode::KeyW);
    player.play(30);
    let preview = player.get::<HeldPreview>().0.expect("a preview");
    assert_eq!(preview.turn, 1, "they rise to the east");
    let shown = player.get::<PlacedMeshes>().0.clone();
    assert_eq!(shown[0].0, "yy_steps_mesh.akm");

    player.tap(KeyCode::KeyP, "p");
    player.wait("see the steps", 2, |player| {
        player.get::<HeldPreview>().0.is_none()
    });
    let steps = player.get::<WorldItems>().0[0];
    assert!(steps.is_placed);
    assert_eq!((steps.pos, steps.turn), (preview.pos, preview.turn));
    assert_eq!(player.get::<PlacedMeshes>().0, shown);

    player.face([steps.pos[0], steps.pos[1]]);
    let is_broken = |player: &Player| !player.get::<WorldItems>().0[0].is_placed;
    let swing = |player: &mut Player| {
        press_r(player);
        player.play(16);
        // The server measures the time between two swings with its own clock.
        std::thread::sleep(Duration::from_millis(450));
    };
    player
        .0
        .world_mut()
        .resource_mut::<Settings>()
        .breakable_blocks = false;
    (0..4).for_each(|_| swing(&mut player));
    assert!(!is_broken(&player));

    let [x, y, _] = steps.pos;
    player.hold(KeyCode::KeyW);
    player.wait("walk up", 5, |player| player.pos()[0] > x - 2.5);
    player.release(KeyCode::KeyW);
    player.play(30);
    approach(&mut player, [x + 2.0, y], 1.0);
    let height = player.pos()[2] - GROUND;
    assert!((height - 40.0).abs() < 1.0, "{height} above the ground");

    player.face([x - 10.0, y]);
    player.hold(KeyCode::KeyW);
    player.wait("walk down", 5, |player| player.pos()[0] < x - 5.6);
    player.release(KeyCode::KeyW);
    player.play(30);
    assert!((player.pos()[2] - GROUND).abs() < 1.0);

    approach(&mut player, [x, y], 6.5);
    assert!(Settings::default().breakable_blocks);
    player
        .0
        .world_mut()
        .resource_mut::<Settings>()
        .breakable_blocks = true;
    (0..3).for_each(|_| swing(&mut player));
    assert!(is_broken(&player));
    assert!(player.get::<PlacedMeshes>().0.is_empty());
    // They lie at the feet, to be placed again.
    let lies = player.get::<WorldItems>().0[0].pos;
    assert!(player.distance([lies[0], lies[1]]) < 1.0);
    take_the_block(&mut player);
    assert!(player.get::<HeldPreview>().0.is_some());
}

#[test]
fn blocks_can_be_placed_on_the_dead() {
    // Who wins is a matter of luck.
    let won = (0..20).find_map(|_| {
        let map = meadow(
            vec![item(SWORD, 0.0, 20.0), item(BLOCK, 0.0, 6.0)],
            vec![enemies(1, 0.0, 60.0)],
        );
        let mut player = Player::new(Session::Single, map);
        let body = fight(&mut player, true, |_, _| ())?;
        Some((player, body))
    });
    let (mut player, body) = won.expect("the player wins");
    player.walk_to([0.0, 6.0], 1.0);
    take_the_block(&mut player);
    // The companion may stand on one side.
    let is_over_the_body = [[0.0, -12.0], [12.0, 0.0], [0.0, 12.0], [-12.0, 0.0]].map(|[x, y]| {
        player.walk_to([body[0] + x, body[1] + y], 2.0);
        approach(&mut player, body, 6.5);
        let preview = player.get::<HeldPreview>().0.map(|preview| preview.pos);
        preview.is_some_and(|[x, y, _]| (x - body[0]).hypot(y - body[1]) < 4.0)
    });
    assert!(is_over_the_body.contains(&true));
}

#[test]
fn a_dead_player_rises_and_respawns() {
    let mut player = Player::new(
        Session::Single,
        meadow(Vec::new(), vec![enemies(6, 10.0, 20.0)]),
    );
    player.begin();
    player.wait("die", 120, |player| {
        player.body().is_some_and(|body| body.life == Life::Dead)
    });
    assert_eq!(player.get::<LocalVitals>().hp, 0);
    let grave = player.pos();
    player.wait("rise", 10, |player| player.pos()[2] > GROUND + 20.0);
    assert_eq!(player.state(), GameState::Playing);
    player.wait("live again", 20, |player| {
        player.body().is_some_and(|body| body.life == Life::Alive)
    });
    let vitals = player.get::<LocalVitals>();
    assert_eq!(vitals.hp, vitals.max_hp);
    assert_ne!(vitals.pos, grave);
}

#[test]
fn a_new_game_begins_anew_and_the_menu_keeps_the_old_one() {
    let map = meadow(vec![item(SWORD, 0.0, 10.0)], Vec::new());
    let mut player = Player::new(Session::Single, map);
    player.begin();
    player.walk_to([0.0, 10.0], 5.0);
    assert!(player.owns("sword", true));
    let place = player.pos();

    player.set_state(GameState::MainMenu);
    player.play(30);
    assert!(player.get::<Game>().client().is_some());
    player.set_state(GameState::Playing);
    player.play(5);
    assert!(player.distance([place[0], place[1]]) < 0.1);
    assert!(player.owns("sword", true));

    player.start();
    player.play(1);
    player.begin();
    assert!(player.distance([0.0; 2]) < 0.01);
    assert!(player.get::<OwnedItems>().0.is_empty());
    player.play(10);
    assert!(!player.get::<WorldItems>().0.is_empty() || !player.get::<PickupItems>().0.is_empty());
}

/// Lets several games run in real time until something is true.
fn wait_together(
    players: &mut [Player],
    what: &str,
    mut is_true: impl FnMut(&mut [Player]) -> bool,
) {
    for _ in 0..1000 {
        if is_true(players) {
            return;
        }
        for player in &mut *players {
            player.0.update();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("in vain: {what}");
}

#[test]
fn players_are_taken_to_the_map_of_the_server() {
    let maps = available_maps();
    let other = maps.iter().find_map(|entry| entry.map.clone());
    let other = other.expect("a map besides the original one");
    let join_server_on = |name: &str| {
        let server = WsServer::bind(WsServerConfig {
            addr: (Ipv4Addr::LOCALHOST, 0).into(),
            max_players: 1,
            keepalive: false,
            limits: Limits::default(),
            page: None,
        });
        let mut server = server.expect("a server");
        server.set_health(Health {
            ticking: true,
            connected_players: 0,
        });
        server.announce_map(name);
        let address = server.local_addr().to_string();
        let mut player = [Player::new(
            Session::Join { address },
            meadow(Vec::new(), Vec::new()),
        )];
        wait_together(&mut player, "hear of the map", |player| {
            let is_told = !player[0].get::<MenuNotice>().0.is_empty();
            is_told || player[0].get::<MapChoice>().map.is_some()
        });
        // The map is not the right one yet.
        assert!(player[0].get::<Game>().client().is_none());
        player[0].play(1);
        let [player] = player;
        (player.state(), player.get::<MapChoice>().map.clone())
    };
    let name = shared_name(Path::new(&other));
    let (state, map) = join_server_on(&name);
    assert_eq!(state, GameState::Loading);
    assert_eq!(map, Some(other));
    let (state, map) = join_server_on("assets/a3d/nobody_has_this.a3d");
    assert_eq!(state, GameState::MainMenu);
    assert_eq!(map, None);
}

#[test]
fn two_players_meet_over_the_network() {
    let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let port = free.local_addr().expect("address").port();
    drop(free);
    let named = |name: &str, session| {
        let mut player = Player::new(session, meadow(Vec::new(), Vec::new()));
        player.0.insert_resource(TimeUpdateStrategy::Automatic);
        player.0.insert_resource(MapChoice {
            map: Some("meadow.a3d".into()),
            ..default()
        });
        let mut settings = player.0.world_mut().resource_mut::<Settings>();
        settings.name = name.into();
        settings.phrases[0] = "hello".into();
        player
    };
    let host = named(
        "ann",
        Session::Host {
            address: (Ipv4Addr::LOCALHOST, port).into(),
            max_players: 2,
        },
    );
    let mut players = vec![host];
    wait_together(&mut players, "open the server", |players| {
        players[0].state() == GameState::Playing
    });
    let address = format!("127.0.0.1:{port}");
    players.push(named(
        "bob",
        Session::Join {
            address: address.clone(),
        },
    ));
    let sees = |player: &Player, name: &str| {
        let all = &player.get::<RemoteActors>().0;
        all.iter()
            .find(|actor| actor.kind == ActorKind::Player && actor.name == name.as_bytes())
            .map(|actor| actor.pos)
    };
    // Keys count only once the loading screen is gone.
    wait_together(&mut players, "see each other", |players| {
        players[1].state() == GameState::Playing
            && sees(&players[0], "bob").is_some()
            && sees(&players[1], "ann").is_some()
    });

    players[1].hold(KeyCode::KeyW);
    wait_together(&mut players, "see bob walk", |players| {
        sees(&players[0], "bob").is_some_and(|pos| pos[1] > 10.0)
    });
    players[1].release(KeyCode::KeyW);

    players[1].tap(KeyCode::F5, "");
    wait_together(&mut players, "hear bob", |players| {
        let hears = |player: &Player| !player.get::<SpeechFeed>().0.is_empty();
        players.iter().all(hears)
    });

    // What others say is never run.
    let script = SayText(b"\\ak.requestMove([0, 1, 1])".to_vec());
    players[1].0.world_mut().write_message(script);
    wait_together(&mut players, "hear a script", |players| {
        players[0].heard().iter().any(|text| text.starts_with('\\'))
    });
    assert_eq!(players[0].get::<Intent>().scripted, [0.0; 3]);

    // The third one finds no room.
    let third = named("eve", Session::Join { address });
    players.push(third);
    wait_together(&mut players, "be refused", |players| {
        players[2].state() == GameState::MainMenu && !players[2].get::<MenuNotice>().0.is_empty()
    });
    assert!(!players[2].get::<HasGame>().0);
    players.pop();

    // The server ends with the game of the host.
    players.remove(0);
    wait_together(&mut players, "notice the end", |players| {
        let player = &players[0];
        player.get::<ConnectionState>().is_reconnecting || player.state() == GameState::MainMenu
    });
}
