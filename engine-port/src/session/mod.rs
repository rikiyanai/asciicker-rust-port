//! The game that is being played: a connection to a server, which may run in this process.
//!
//! Once per frame it sends what the player wants, lets the own server work, takes in what
//! servers tell, and hands that to actors, interface, sound and input.

mod control;
#[cfg(not(target_arch = "wasm32"))]
pub mod hosting;
#[cfg(not(target_arch = "wasm32"))]
mod question;
pub mod rules;
mod view;

use std::sync::Arc;
use std::time::Duration;

use asciicker_sim::a3d::Geometry;
use asciicker_sim::client::{ClientSession, Connect, Ending, News, Phase};
use asciicker_sim::protocol::{Contract, RefuseReason};
use asciicker_sim::server::Server;
use asciicker_sim::transport::{Closed, MemoryServer, ServerAddress, WsClient};
use bevy::ecs::system::SystemParam;
use bevy::platform::cell::SyncCell;
use bevy::prelude::*;

use crate::cli::{LaunchOptions, WorldGeometry};
use crate::game::state::GameState;
use crate::maps::{CurrentMap, MapChoice, MapStatus, is_ready};
use crate::physics::environment::MapSurroundings;
use crate::render::assembly::MeshRegistry;
use crate::settings::Settings;
use crate::terrain::RuntimeTerrain;
use crate::ui::UiSet;
use crate::ui::menu::{HasGame, MenuNotice, Session};
use crate::world::RuntimeWorld;
use rules::Rules;
pub(crate) use view::map_markers;

/// `Update`: everything that happens between input and the picture.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionSet;

/// Where a game starts, once it is known on which map.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct StartSet;

pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        // In a browser the page asks.
        #[cfg(not(target_arch = "wasm32"))]
        app.add_plugins(question::QuestionPlugin);
        app.init_resource::<Game>()
            .init_resource::<LaunchOptions>()
            .add_systems(OnEnter(GameState::Loading), stop)
            .add_systems(
                Update,
                (
                    stop_without_map.run_if(in_state(GameState::Loading)),
                    start
                        .run_if(in_state(GameState::Loading).and(is_ready))
                        .in_set(StartSet),
                    control::send,
                    update,
                    follow_phase,
                    (
                        view::show_actors,
                        (view::report_news, view::turn_camera).chain(),
                        view::show_items,
                        view::show_vitals,
                        control::describe_situation,
                    ),
                )
                    .chain()
                    .in_set(SessionSet),
            )
            .add_systems(
                Update,
                view::show_markers.run_if(resource_exists_and_changed::<CurrentMap>),
            )
            .add_systems(
                PostUpdate,
                view::mark_preview
                    .after(UiSet::PickupStrip)
                    .before(UiSet::InventoryList)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

/// The game being played, from loading until another one starts or the server ends it.
#[derive(Resource, Default)]
pub struct Game(Option<Running>);

struct Running {
    /// `None` if the server runs elsewhere.
    server: Option<SyncCell<Server>>,
    requires_skis: bool,
    client: ClientSession,
    /// What the client itself has to know of the land.
    surroundings: Arc<MapSurroundings>,
    /// What happened in this frame.
    news: Vec<News>,
    /// Raw height added to blocks that are placed.
    lift: f32,
    /// Whether the server is known to follow that.
    may_lift: bool,
    /// Which block goes into the hand next.
    hand: control::Hand,
    /// Blood was painted on the terrain.
    is_stained: bool,
    /// When the player last wanted to jump, since the start of the program.
    jumped: Option<Duration>,
}

impl Game {
    pub fn client(&self) -> Option<&ClientSession> {
        self.0.as_ref().map(|running| &running.client)
    }

    /// How much higher than it fits a block is placed, if the server allows that.
    fn lift(&self) -> f32 {
        let running = self.0.as_ref().filter(|running| running.may_lift);
        running.map_or(0.0, |running| running.lift)
    }

    /// The land as characters feel it.
    pub fn surroundings(&self) -> Option<&MapSurroundings> {
        self.0.as_ref().map(|running| &*running.surroundings)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.client.leave();
        if let Some(server) = &mut self.server {
            server.get().shutdown();
        }
    }
}

/// What the player asked for in menus and on the command line.
#[derive(SystemParam)]
struct Wishes<'w> {
    session: ResMut<'w, Session>,
    settings: Res<'w, Settings>,
    options: Res<'w, LaunchOptions>,
}

#[derive(SystemParam)]
struct Map<'w> {
    choice: Res<'w, MapChoice>,
    current: Res<'w, CurrentMap>,
    terrain: Res<'w, RuntimeTerrain>,
    world: Res<'w, RuntimeWorld>,
    meshes: Res<'w, MeshRegistry>,
}

/// Ends the old game before a new one starts. Blood on the map goes with it.
fn stop(mut game: ResMut<Game>, mut choice: ResMut<MapChoice>) {
    if game.0.take().is_some_and(|running| running.is_stained) {
        choice.set_changed();
    }
}

fn stop_without_map(status: Res<MapStatus>, mut exit: Exit) {
    if let MapStatus::Failed(error) = &*status {
        exit.show_menu(error.clone());
    }
}

fn start(mut game: ResMut<Game>, wishes: Wishes, map: Map, mut exit: Exit) {
    // A changed choice is loaded in the next frame.
    if game.0.is_some() || map.choice.is_changed() {
        return;
    }
    if wishes.options.world_geometry == WorldGeometry::Spherical
        && map.current.geometry == Geometry::Flat
    {
        return exit.show_menu("This map is not spherical.".to_string());
    }
    let surroundings = Arc::new(MapSurroundings::new(&map.terrain, &map.world, &map.meshes));
    match wishes.open(&map, &surroundings) {
        Ok((server, client)) => {
            game.0 = Some(Running {
                may_lift: server.is_some() && wishes.options.fly,
                requires_skis: server.as_ref().is_some_and(|s| s.snow_run),
                server: server.map(SyncCell::new),
                client,
                surroundings,
                news: Vec::new(),
                lift: 0.0,
                hand: control::Hand::default(),
                is_stained: false,
                jumped: None,
            });
        }
        Err(reason) => exit.show_menu(reason),
    }
}

impl Wishes<'_> {
    /// Opens a server, if it is to run here, and connects to it or to the one far away.
    fn open(
        &self,
        map: &Map,
        surroundings: &Arc<MapSurroundings>,
    ) -> Result<(Option<Server>, ClientSession), String> {
        let serve = |max_players, transport| {
            let rules = Rules::new(
                max_players,
                self.options.fly,
                map.current.geometry,
                &map.terrain,
            );
            Some(rules.serve(&map.current, surroundings.clone(), transport))
        };
        match &*self.session {
            Session::Single => {
                let transport = MemoryServer::new(1);
                let connector = transport.connector();
                let connect = Box::new(move || Box::new(connector.connect()) as _);
                let client = self.client(connect, Contract::numabe());
                let mut solo = serve(1, Box::new(transport));
                if let Some(server) = &mut solo {
                    server.companion_spacing = true;
                    server.snow_run = true;
                }
                Ok((solo, client))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Session::Host {
                address,
                max_players,
            } => {
                let transport = hosting::listen(*address, *max_players, self.options.web.clone())?;
                transport.announce_map(&crate::maps::shared_name(&map.current.path));
                let address = hosting::own_address(&transport);
                let client = self.client(connect_to(address), Contract::numabe());
                Ok((serve(*max_players, Box::new(transport)), client))
            }
            #[cfg(target_arch = "wasm32")]
            Session::Host { .. } => Err("Nobody can join a game in a browser.".to_string()),
            Session::Join { address } => Ok((None, self.join(address, Contract::numabe())?)),
        }
    }

    fn client(&self, connect: Connect, contract: Contract) -> ClientSession {
        let Settings { name, skin, .. } = &*self.settings;
        ClientSession::new(connect, contract, name, skin)
    }

    fn join(&self, address: &str, contract: Contract) -> Result<ClientSession, String> {
        let address: ServerAddress = address.parse().map_err(|error| format!("{error}"))?;
        let Settings { name, skin, .. } = &*self.settings;
        let name = address.user.clone().unwrap_or_else(|| name.clone());
        let connect = connect_to(address);
        Ok(ClientSession::new(connect, contract, &name, skin))
    }

    fn is_from_command_line(&self) -> bool {
        matches!(&*self.session, Session::Join { address }
            if self.options.server.as_ref() == Some(address))
    }
}

fn connect_to(address: ServerAddress) -> Connect {
    Box::new(move || Box::new(WsClient::connect(&address)))
}

fn update(
    mut game: ResMut<Game>,
    time: Res<Time<Real>>,
    settings: Res<Settings>,
    options: Res<LaunchOptions>,
) {
    let Some(running) = &mut game.0 else {
        return;
    };
    if let Some(server) = &mut running.server {
        let server = server.get();
        server.break_blocks = settings.breakable_blocks && !options.keep_blocks;
        server.update(time.delta());
    }
    running.client.update(time.elapsed().as_micros() as u64);
    running.news = running.client.take_news();
}

/// Ways out of a game.
#[derive(SystemParam)]
struct Exit<'w> {
    next_state: ResMut<'w, NextState<GameState>>,
    has_game: ResMut<'w, HasGame>,
    notice: ResMut<'w, MenuNotice>,
}

impl Exit<'_> {
    fn show_menu(&mut self, reason: String) {
        info!("{reason}");
        self.has_game.0 = false;
        self.notice.0 = reason;
        self.next_state.set(GameState::MainMenu);
    }
}

/// Begins to play when the server has let the player in, and stops when it says so.
fn follow_phase(
    mut game: ResMut<Game>,
    state: Res<State<GameState>>,
    map: Option<Res<CurrentMap>>,
    mut wishes: Wishes,
    mut exit: Exit,
    mut is_older_contract_tried: Local<bool>,
) {
    let (Some(running), Some(map)) = (&mut game.0, map) else {
        return;
    };
    // There are servers of two C++ programs.
    if !*is_older_contract_tried
        && is_wrong_contract(running.client.phase())
        && let Session::Join { address } = &*wishes.session
        && let Ok(client) = wishes.join(address, Contract::root())
    {
        *is_older_contract_tried = true;
        running.client = client;
        return;
    }
    let ending = match running.client.phase() {
        Phase::Joined | Phase::Playing if !has_same_geometry(&running.client, map.geometry) => {
            "The world of this server is curved in another way.".to_string()
        }
        Phase::Playing => {
            *is_older_contract_tried = false;
            if *state.get() == GameState::Loading {
                exit.next_state.set(GameState::Playing);
            }
            return;
        }
        Phase::Connecting | Phase::Joined | Phase::Reconnecting(_) => return,
        Phase::Ended(Ending::Closed(Closed::Unreachable(error)))
            if wishes.is_from_command_line() =>
        {
            warn!("{error}: starting solo");
            *wishes.session = Session::Single;
            game.0 = None;
            return;
        }
        Phase::Ended(ending) => ending.to_string(),
    };
    *is_older_contract_tried = false;
    game.0 = None;
    exit.show_menu(ending);
}

fn is_wrong_contract(phase: &Phase) -> bool {
    matches!(phase, Phase::Ended(Ending::Refused { reason, .. })
        if *reason == RefuseReason::ContractVersion as u8)
}

fn has_same_geometry(client: &ClientSession, geometry: Geometry) -> bool {
    let curvature = client.joined().and_then(|joined| joined.curvature.as_ref());
    let is_spherical = curvature.is_some_and(|curvature| curvature.kind != 0);
    is_spherical == (geometry == Geometry::Spherical)
}
