//! Main menu, menu within the game and loading screen. Port of C++ `mainmenu.cpp` and
//! `Game::PaintMenu`.
//!
//! The menus start games, but do not play them: they write [`Session`] and enter
//! [`GameState::Loading`].

pub mod navigation;
pub mod screen;
pub mod tree;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process;

use asciicker_sim::transport::ServerAddress;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowMode};

use crate::game::state::GameState;
use crate::input::{Action, Gamepad, Switch, UiState};
use crate::maps::{MapChoice, MapEntry, MapStatus, available_maps};
use crate::settings::{MAX_NAME, Settings};
use crate::system_sets::CharacterSet;
use crate::window::DisplayCommand;

use super::background::Background;
use super::gamepad_map::GamepadScreen;
use super::keyboard::KeyboardPainter;
use super::{Font1, UiCells, UiSet, color};
use navigation::{Level, Menu, Reaction, Style};
use screen::{Dissolve, EntryEnd, Logo, TextEntry, paint_loading};
use tree::{Command, Facts, Field, Item, game_menu, main_menu};

/// Which game to play. Entering [`GameState::Loading`] starts it, always anew.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub enum Session {
    /// Alone, on a server within this process.
    #[default]
    Single,
    /// The same, but open to others.
    Host {
        address: SocketAddr,
        max_players: u8,
    },
    /// On the server at this address, see `asciicker_sim::transport::ServerAddress`.
    Join { address: String },
}

/// Whether there is a game to go back to from the main menu.
#[derive(Resource, Debug, Default)]
pub struct HasGame(pub bool);

/// A line at the bottom of the main menu, such as why a game has ended.
#[derive(Resource, Debug, Default)]
pub struct MenuNotice(pub String);

const MAX_ADDRESS: usize = 100;
const MAX_PLAYERS: u8 = 50;
/// Steps in which another level and another screen appear.
const LEVEL_STEPS: u32 = 20;
const SCREEN_STEPS: u32 = 40;

#[derive(Resource)]
struct Menus {
    main: Menu,
    game: Menu,
    entry: Option<TextEntry>,
    dissolve: Dissolve,
}

impl Default for Menus {
    fn default() -> Self {
        Self {
            main: Menu::new(Style::Main, true),
            game: Menu::new(Style::Game, true),
            entry: None,
            dissolve: Dissolve::default(),
        }
    }
}

/// The maps to choose from.
#[derive(Resource)]
struct Maps {
    entries: Vec<MapEntry>,
    titles: Vec<String>,
    /// Loaded when the next game begins.
    chosen: Option<usize>,
}

impl Default for Maps {
    fn default() -> Self {
        let entries = available_maps();
        Self {
            titles: entries.iter().map(|entry| entry.title.clone()).collect(),
            entries,
            chosen: None,
        }
    }
}

impl Maps {
    /// The entry to mark, or one behind the last if the map comes from the command line.
    fn chosen(&self, choice: &MapChoice) -> usize {
        let is_loaded = |entry: &MapEntry| entry.map == choice.map;
        let loaded = || self.entries.iter().position(is_loaded);
        self.chosen.or_else(loaded).unwrap_or(self.entries.len())
    }
}

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Session>()
            .init_resource::<HasGame>()
            .init_resource::<MenuNotice>()
            .init_resource::<Settings>()
            .init_resource::<Menus>()
            .init_resource::<Maps>()
            .init_resource::<MapChoice>()
            .init_resource::<MapStatus>()
            .init_resource::<Background>()
            .init_resource::<KeyboardPainter>()
            .init_resource::<Logo>()
            .init_resource::<GamepadScreen>()
            .init_resource::<UiState>()
            .init_resource::<Gamepad>()
            .add_message::<Action>()
            .add_message::<DisplayCommand>()
            .add_systems(OnEnter(GameState::MainMenu), show_main_menu)
            .add_systems(
                OnEnter(GameState::Loading),
                |mut game: ResMut<HasGame>, mut notice: ResMut<MenuNotice>| {
                    game.0 = false;
                    notice.0.clear();
                },
            )
            .add_systems(OnEnter(GameState::Playing), |mut game: ResMut<HasGame>| {
                game.0 = true;
            })
            .add_systems(OnEnter(GameState::Loading), take_map)
            .add_systems(PreUpdate, lead_input.before(CharacterSet::PreUpdateInput))
            .add_systems(
                Update,
                (
                    // Another list of entries.
                    show_main_menu
                        .run_if(resource_changed::<HasGame>.and(in_state(GameState::MainMenu))),
                    read_input,
                )
                    .chain(),
            )
            .add_systems(PostUpdate, paint.in_set(UiSet::Menu));
    }
}

/// The new game is on the chosen map.
fn take_map(mut maps: ResMut<Maps>, mut choice: ResMut<MapChoice>) {
    let Some(chosen) = maps.chosen.take() else {
        return;
    };
    let map = &maps.entries[chosen].map;
    if choice.map != *map {
        choice.map = map.clone();
    }
}

fn show_main_menu(mut menus: ResMut<Menus>) {
    menus.main = Menu::new(Style::Main, true);
    menus.entry = None;
    menus.dissolve.start(SCREEN_STEPS);
}

fn lead_input(state: Res<State<GameState>>, mut ui: ResMut<UiState>) {
    ui.main_menu = *state.get() != GameState::Playing;
}

/// What the entries depend on.
#[derive(SystemParam)]
struct Entries<'w, 's> {
    state: Res<'w, State<GameState>>,
    has_game: Res<'w, HasGame>,
    settings: ResMut<'w, Settings>,
    maps: ResMut<'w, Maps>,
    choice: Res<'w, MapChoice>,
    ui: ResMut<'w, UiState>,
    window: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

impl Entries<'_, '_> {
    fn list(&self) -> Vec<Item> {
        let window = self.window.single();
        let facts = Facts {
            has_game: self.has_game.0,
            maps: &self.maps.titles,
            map: self.maps.chosen(&self.choice),
            is_fullscreen: window.is_ok_and(|window| window.mode != WindowMode::Windowed),
            is_first_person: self.ui.first_person,
            settings: &self.settings,
        };
        match self.state.get() {
            GameState::Playing => game_menu(&facts),
            _ => main_menu(&facts),
        }
    }
}

/// What the entries do.
#[derive(SystemParam)]
struct Effects<'w> {
    next_state: ResMut<'w, NextState<GameState>>,
    session: ResMut<'w, Session>,
    notice: ResMut<'w, MenuNotice>,
    display: MessageWriter<'w, DisplayCommand>,
    exit: MessageWriter<'w, AppExit>,
}

impl Effects<'_> {
    fn play(&mut self, session: Session) {
        *self.session = session;
        self.next_state.set(GameState::Loading);
    }

    /// Start a program that lies beside this one.
    fn start_tool(&mut self, name: &str, argument: &str) {
        let result = std::env::current_exe().and_then(|own| {
            let file = own
                .with_file_name(name)
                .with_extension(std::env::consts::EXE_EXTENSION);
            // The console would start, and only then fail.
            file.metadata()?;
            in_console(&file, argument).spawn()
        });
        if let Err(error) = result {
            warn!("{name}: {error}");
            self.notice.0 = format!("{name}: {error}");
        }
    }
}

/// The tools talk to the user in a console, which a game in a window does not have.
#[cfg(windows)]
fn in_console(program: &Path, argument: &str) -> process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = process::Command::new("cmd");
    let program = program.display();
    command
        .raw_arg(format!("/C start \"asciicker\" \"{program}\" {argument}"))
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// The tools talk to the user in the terminal the game was started from.
#[cfg(not(windows))]
fn in_console(program: &Path, argument: &str) -> process::Command {
    let mut command = process::Command::new(program);
    command.args(argument.split_whitespace());
    command
}

#[allow(clippy::too_many_arguments)]
fn read_input(
    mut messages: ResMut<Messages<Action>>,
    mut cursor: Local<bevy::ecs::message::MessageCursor<Action>>,
    mut menus: ResMut<Menus>,
    mut entries: Entries,
    mut effects: Effects,
    mut pad_screen: ResMut<GamepadScreen>,
    mut pad: ResMut<Gamepad>,
    keyboard: Res<KeyboardPainter>,
    cells: Res<UiCells>,
) {
    let menus = &mut *menus;
    let size = [cells.width(), cells.height()];
    let mut switched = Vec::new();
    for action in cursor.read(&messages) {
        let input = match action {
            Action::MenuOpened { highlight } => {
                menus.game = Menu::new(Style::Game, *highlight);
                continue;
            }
            Action::Screen(input) => *input,
            _ => continue,
        };
        if entries.ui.gamepad_screen {
            if pad_screen.input(&mut pad.mapping, input) {
                entries.ui.gamepad_screen = false;
                menus.dissolve.start(LEVEL_STEPS);
                if pad.connected() {
                    entries.settings.keep_gamepad(&pad);
                }
            }
            continue;
        }
        let menu = match entries.state.get() {
            GameState::MainMenu => &mut menus.main,
            GameState::Playing if entries.ui.menu => &mut menus.game,
            _ => continue,
        };
        let list = entries.list();
        if let Some(entry) = &mut menus.entry
            && let Level::Text(field) = menu.level(&list).1
        {
            let (is_taken, end) = entry.input(&keyboard, size[0], input);
            if end == Some(EntryEnd::Accepted) {
                accept(
                    field,
                    entry.text.trim(),
                    &mut entries.settings,
                    &mut effects,
                );
            }
            if end.is_some() {
                menu.back();
                menus.entry = None;
                menus.dissolve.start(LEVEL_STEPS);
            }
            if is_taken {
                continue;
            }
        }
        match menu.input(&list, size, input) {
            Some(Reaction::Changed) => {
                menus.dissolve.start(LEVEL_STEPS);
                menus.entry = match menu.level(&list).1 {
                    Level::Text(field) => Some(entry(field, &entries.settings)),
                    _ => None,
                };
            }
            Some(Reaction::Close) => entries.ui.menu = false,
            Some(Reaction::Do(command)) => {
                switched.extend(obey(command, &mut entries, &mut effects));
                match command {
                    Command::Fullscreen => menus.dissolve.start(SCREEN_STEPS),
                    Command::ZoomIn | Command::ZoomOut => menus.dissolve.start(LEVEL_STEPS),
                    Command::GamepadScreen => {
                        menus.dissolve.start(LEVEL_STEPS);
                        pad_screen.open();
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }
    messages.write_batch(switched);
}

/// The text of a field as it is now.
fn entry(field: Field, settings: &Settings) -> TextEntry {
    match field {
        Field::Name => TextEntry::new(settings.name.clone(), MAX_NAME),
        Field::Server => TextEntry::new(settings.server.clone(), MAX_ADDRESS),
        Field::Port => TextEntry::new(settings.port.to_string(), 5),
        Field::MaxPlayers => TextEntry::new(settings.max_players.to_string(), 2),
    }
}

/// What makes no sense changes nothing.
fn accept(field: Field, text: &str, settings: &mut Settings, effects: &mut Effects) {
    if text.is_empty() {
        return;
    }
    match field {
        Field::Name => settings.name = text.into(),
        Field::Server => match text.parse::<ServerAddress>() {
            Ok(_) => {
                settings.server = text.into();
                effects.play(Session::Join {
                    address: text.into(),
                });
            }
            Err(error) => effects.notice.0 = error.to_string(),
        },
        Field::Port => settings.port = text.parse().unwrap_or(settings.port).max(1),
        Field::MaxPlayers => {
            let count = text.parse().unwrap_or(settings.max_players);
            settings.max_players = count.clamp(1, MAX_PLAYERS);
        }
    }
}

/// Carry out what does not concern the menu itself. Returns what to tell others.
fn obey(command: Command, entries: &mut Entries, effects: &mut Effects) -> Option<Action> {
    let settings = &mut entries.settings;
    match command {
        Command::Continue => effects.next_state.set(GameState::Playing),
        Command::NewGame => effects.play(Session::Single),
        Command::Host => effects.play(Session::Host {
            address: (Ipv4Addr::UNSPECIFIED, settings.port).into(),
            max_players: settings.max_players,
        }),
        Command::MainMenu => {
            entries.ui.menu = false;
            effects.next_state.set(GameState::MainMenu);
        }
        Command::ChooseMap(map) => entries.maps.chosen = Some(map),
        Command::ChangeMap => {
            entries.ui.menu = false;
            #[cfg(target_arch = "wasm32")]
            crate::web::choose_map();
        }
        Command::ChooseSkin(skin) => settings.skin = skin.into(),
        Command::ZoomIn => {
            effects.display.write(DisplayCommand::ZoomIn);
        }
        Command::ZoomOut => {
            effects.display.write(DisplayCommand::ZoomOut);
        }
        Command::Fullscreen => {
            effects.display.write(DisplayCommand::ToggleFullscreen);
        }
        Command::Perspective => settings.perspective = !settings.perspective,
        Command::FirstPerson => {
            let ui = &mut entries.ui;
            ui.first_person = !ui.first_person;
            return Some(Action::Switched(Switch::FirstPerson, ui.first_person));
        }
        Command::Blood => settings.blood = !settings.blood,
        Command::Mute => settings.mute = !settings.mute,
        Command::AutoAttack => settings.auto_attack = !settings.auto_attack,
        Command::AutoPickup => settings.auto_pickup = !settings.auto_pickup,
        Command::BreakBlocks => settings.breakable_blocks = !settings.breakable_blocks,
        Command::GamepadScreen => {
            entries.ui.menu = false;
            entries.ui.gamepad_screen = true;
        }
        Command::MapEditor => effects.start_tool("asciiid", ""),
        #[cfg(not(target_arch = "wasm32"))]
        Command::TownEditor => {
            if crate::commands::has_town() {
                effects.start_tool("asciicker", "editor");
            } else {
                effects.notice.0 = "THE TOWN IS NOT INSTALLED".into();
            }
        }
        #[cfg(target_arch = "wasm32")]
        Command::TownEditor => {}
        Command::ContractViewer => effects.start_tool("source_layer_contract_viewer", ""),
        Command::SpriteEditor => effects.start_tool("xp_sprite_editor", ""),
        // Its console closes with it, and with that the last message would be gone.
        Command::AssetGenerator => effects.start_tool("asset_generator", "--wait"),
        Command::Exit => {
            effects.exit.write(AppExit::Success);
        }
        // Menus go back themselves.
        Command::Back => {}
    }
    None
}

#[derive(SystemParam)]
struct Painters<'w> {
    font: Res<'w, Font1>,
    background: ResMut<'w, Background>,
    logo: Res<'w, Logo>,
    keyboard: Res<'w, KeyboardPainter>,
    pad_screen: ResMut<'w, GamepadScreen>,
    pad: Res<'w, Gamepad>,
}

fn paint(
    mut cells: ResMut<UiCells>,
    mut menus: ResMut<Menus>,
    mut painters: Painters,
    entries: Entries,
    notice: Res<MenuNotice>,
    map: Res<MapStatus>,
    time: Res<Time<Real>>,
) {
    let menus = &mut *menus;
    menus.dissolve.advance(time.delta());
    let dither = menus.dissolve.dither();
    let state = entries.state.get();
    if *state != GameState::Playing {
        painters.background.paint(&mut cells);
    }
    if entries.ui.gamepad_screen {
        let screen = &mut painters.pad_screen;
        screen.paint(&mut cells, &painters.pad.mapping, time.elapsed(), dither);
    }
    match state {
        GameState::Playing => {
            if entries.ui.menu {
                menus
                    .game
                    .paint(&mut cells, &painters.font, &entries.list(), 0);
            }
        }
        GameState::MainMenu => {
            if !entries.ui.gamepad_screen {
                let list = entries.list();
                menus.main.paint(&mut cells, &painters.font, &list, dither);
                if let Some(entry) = &menus.entry {
                    let is_cursor_on = time.elapsed().as_millis() % 1000 < 500;
                    entry.paint(&mut cells, &painters.keyboard, is_cursor_on);
                }
            }
            painters.logo.paint(&mut cells);
            cells.label(1, 0, &notice.0, color::WHITE, color::BLACK);
        }
        GameState::Loading => {
            painters.logo.paint(&mut cells);
            paint_loading(&mut cells, &painters.font, map.progress());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{ScreenInput, ScreenKey};
    use ScreenKey::*;

    fn app(state: GameState) -> App {
        let mut app = crate::ui::tests::app(state);
        app.update();
        app
    }

    fn press(app: &mut App, keys: &[ScreenKey]) {
        for &key in keys {
            let input = ScreenInput::Key(key);
            app.world_mut().write_message(Action::Screen(input));
        }
        // The state changes with the next frame.
        app.update();
        app.update();
    }

    fn type_text(app: &mut App, text: &str) {
        let inputs = text.bytes().map(ScreenInput::Char).map(Action::Screen);
        app.world_mut().write_message_batch(inputs);
        app.update();
    }

    fn state(app: &App) -> GameState {
        *app.world().resource::<State<GameState>>().get()
    }

    fn go_to(app: &mut App, state: GameState) {
        let mut next = app.world_mut().resource_mut::<NextState<GameState>>();
        next.set(state);
        app.update();
    }

    #[test]
    fn games_are_started_alone_and_for_others() {
        let mut app = app(GameState::MainMenu);
        press(&mut app, &[Enter]);
        assert_eq!(state(&app), GameState::Loading);
        assert_eq!(*app.world().resource::<Session>(), Session::Single);

        go_to(&mut app, GameState::MainMenu);
        // MULTIPLAYER, HOST GAME
        press(&mut app, &[Down, Down, Enter, Down, Enter]);
        assert_eq!(state(&app), GameState::Loading);
        let expected = Session::Host {
            address: (Ipv4Addr::UNSPECIFIED, 8080).into(),
            max_players: 5,
        };
        assert_eq!(*app.world().resource::<Session>(), expected);
    }

    #[test]
    fn a_chosen_map_is_loaded_with_the_next_game() {
        let mut app = app(GameState::MainMenu);
        let entry = |title: &str, map: Option<&str>| MapEntry {
            title: title.into(),
            map: map.map(String::from),
        };
        app.insert_resource(Maps {
            entries: vec![entry("ONE", None), entry("TWO", Some("two.a3d"))],
            titles: vec!["ONE".into(), "TWO".into()],
            chosen: None,
        });
        // MAP, TWO
        press(&mut app, &[Down, Enter, Down, Enter]);
        assert_eq!(app.world().resource::<MapChoice>().map, None);
        press(&mut app, &[Escape, Up, Enter]);
        assert_eq!(state(&app), GameState::Loading);
        let map = app.world().resource::<MapChoice>().map.as_deref();
        assert_eq!(map, Some("two.a3d"));
    }

    #[test]
    fn a_server_is_joined_by_its_address() {
        let mut app = app(GameState::MainMenu);
        press(&mut app, &[Down, Down, Enter, Enter]);
        type_text(&mut app, "wss://secret");
        press(&mut app, &[Enter]);
        assert_eq!(state(&app), GameState::MainMenu);
        let notice = &app.world().resource::<MenuNotice>().0;
        assert!(notice.contains("wss"), "{notice}");

        press(&mut app, &[Enter]);
        type_text(&mut app, "me@example.com");
        press(&mut app, &[Enter]);
        assert_eq!(state(&app), GameState::Loading);
        let expected = Session::Join {
            address: "me@example.com".into(),
        };
        assert_eq!(*app.world().resource::<Session>(), expected);
        assert_eq!(app.world().resource::<Settings>().server, "me@example.com");
        assert_eq!(app.world().resource::<MenuNotice>().0, "");
    }

    #[test]
    fn numbers_are_kept_within_their_limits() {
        let mut app = app(GameState::MainMenu);
        // MULTIPLAYER, PLAYERS 5
        press(&mut app, &[Down, Down, Enter, Down, Down, Down, Enter]);
        press(&mut app, &[Backspace]);
        type_text(&mut app, "99");
        press(&mut app, &[Enter]);
        assert_eq!(app.world().resource::<Settings>().max_players, 50);
        press(&mut app, &[Up, Enter]);
        type_text(&mut app, "x");
        press(&mut app, &[Enter]);
        assert_eq!(app.world().resource::<Settings>().port, 8080);
    }

    #[test]
    fn the_game_goes_on_after_the_main_menu() {
        let mut app = app(GameState::MainMenu);
        press(&mut app, &[Enter]);
        assert!(!app.world().resource::<HasGame>().0);
        go_to(&mut app, GameState::Playing);
        app.world_mut().resource_mut::<UiState>().open_menu();
        let opened = Action::MenuOpened { highlight: true };
        app.world_mut().write_message(opened);
        // MAIN MENU
        press(&mut app, &[Down, Down, Down, Enter]);
        assert_eq!(state(&app), GameState::MainMenu);
        assert!(!app.world().resource::<UiState>().menu);
        // CONTINUE
        press(&mut app, &[Enter]);
        assert_eq!(state(&app), GameState::Playing);
        assert!(app.world().resource::<HasGame>().0);
    }

    #[test]
    fn the_gamepad_screen_returns_to_where_it_was_opened() {
        for from in [GameState::MainMenu, GameState::Playing] {
            let mut app = app(from);
            let mut keys = vec![Down, Down, Down, Down, Down];
            if from == GameState::Playing {
                app.world_mut().resource_mut::<UiState>().open_menu();
                keys = vec![Down, Down];
            }
            keys.extend([Enter, Down, Down, Down, Enter]);
            press(&mut app, &keys);
            let ui = app.world().resource::<UiState>();
            assert!(ui.gamepad_screen && !ui.menu, "{from:?}");
            press(&mut app, &[Escape]);
            let ui = app.world().resource::<UiState>();
            assert!(!ui.gamepad_screen && !ui.menu, "{from:?}");
            assert_eq!(state(&app), from);
        }
    }
}
