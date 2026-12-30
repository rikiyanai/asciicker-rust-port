//! What the two menus offer.

use asciicker_sim::skins::Skins;

use crate::settings::Settings;

/// A page cannot start programs, listen for players or close itself.
const IN_BROWSER: bool = cfg!(target_arch = "wasm32");

/// An entry of a menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// In the letters of the large font: A-Z, 0-9, space, `.` and `?`.
    pub label: String,
    pub kind: ItemKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Menu(Vec<Item>),
    Action(Command),
    /// The same with a box that is on or off.
    Switch(bool, Command),
    /// A list of keys to read.
    Keys(&'static [(&'static str, &'static str)]),
    /// Something to type.
    Text(Field),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Continue,
    NewGame,
    Host,
    MainMenu,
    /// By its number in the list.
    ChooseMap(usize),
    /// The page around the game shows the maps.
    ChangeMap,
    ChooseSkin(&'static str),
    ZoomIn,
    ZoomOut,
    Fullscreen,
    Perspective,
    FirstPerson,
    Blood,
    Mute,
    AutoAttack,
    AutoPickup,
    BreakBlocks,
    GamepadScreen,
    MapEditor,
    TownEditor,
    ContractViewer,
    SpriteEditor,
    AssetGenerator,
    /// To the level above.
    Back,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    /// Of the server to join, which happens when it is entered.
    Server,
    Port,
    MaxPlayers,
}

/// What the menus have to know.
pub struct Facts<'a> {
    /// There is a game to go back to.
    pub has_game: bool,
    /// Titles of the maps, and which of them is chosen.
    pub maps: &'a [String],
    pub map: usize,
    pub is_fullscreen: bool,
    pub is_first_person: bool,
    pub settings: &'a Settings,
}

pub fn main_menu(facts: &Facts) -> Vec<Item> {
    let settings = facts.settings;
    let maps = facts.maps.iter().enumerate();
    let maps = maps.map(|(i, title)| switch(title, i == facts.map, Command::ChooseMap(i)));
    let skins = Skins::built_in();
    let chosen = skins.requested(&settings.skin).profile;
    let skins = skins.choices().map(|(alias, skin)| {
        // The letters of the menu have no underscore.
        let label = alias.to_uppercase().replace('_', " ");
        switch(&label, skin.profile == chosen, Command::ChooseSkin(alias))
    });
    let mut multiplayer = vec![text("JOIN SERVER", Field::Server)];
    if !IN_BROWSER {
        multiplayer.extend([
            action("HOST GAME", Command::Host),
            text(&format!("PORT {}", settings.port), Field::Port),
            text(
                &format!("PLAYERS {}", settings.max_players),
                Field::MaxPlayers,
            ),
        ]);
    }
    let mut items = vec![
        action("NEW GAME", Command::NewGame),
        match IN_BROWSER {
            true => action("MAP", Command::ChangeMap),
            false => menu("MAP", maps.collect()),
        },
        menu("MULTIPLAYER", multiplayer),
        menu(
            "PLAYER",
            [text("NAME", Field::Name)]
                .into_iter()
                .chain(skins)
                .collect(),
        ),
        menu("VIDEO", video(facts)),
        menu("CONTROLS", controls(facts)),
        switch("MUTE SOUND", settings.mute, Command::Mute),
    ];
    if !IN_BROWSER {
        let tools = vec![
            action("MAP EDITOR", Command::MapEditor),
            action("TOWN EDITOR", Command::TownEditor),
            action("CONTRACT VIEWER", Command::ContractViewer),
            action("XP SPRITE EDITOR", Command::SpriteEditor),
            action("ASSET GENERATOR", Command::AssetGenerator),
        ];
        items.insert(items.len() - 1, menu("TOOLS", tools));
        items.push(exit());
    }
    if facts.has_game {
        items.insert(0, action("CONTINUE", Command::Continue));
    }
    items
}

/// The menu within the game.
pub fn game_menu(facts: &Facts) -> Vec<Item> {
    let mut video = video(facts);
    video.push(switch(
        "FIRST PERSON",
        facts.is_first_person,
        Command::FirstPerson,
    ));
    let mut items = vec![
        menu("VIDEO", video),
        switch("MUTE SOUND", facts.settings.mute, Command::Mute),
        menu("CONTROLS", controls(facts)),
        action("MAIN MENU", Command::MainMenu),
    ];
    match IN_BROWSER {
        true => items.insert(0, action("CHANGE MAP", Command::ChangeMap)),
        false => items.push(exit()),
    }
    items
}

fn video(facts: &Facts) -> Vec<Item> {
    let settings = facts.settings;
    vec![
        action("ZOOM IN", Command::ZoomIn),
        action("ZOOM OUT", Command::ZoomOut),
        switch("FULL SCREEN", facts.is_fullscreen, Command::Fullscreen),
        switch("PERSPECTIVE", settings.perspective, Command::Perspective),
        switch("SHOW BLOOD", settings.blood, Command::Blood),
    ]
}

fn controls(facts: &Facts) -> Vec<Item> {
    let settings = facts.settings;
    let keys = |label, keys| Item {
        label: String::from(label),
        kind: ItemKind::Keys(keys),
    };
    vec![
        keys("KEYBOARD", KEYBOARD),
        keys("MOUSE", MOUSE),
        keys("TOUCH", TOUCH),
        action("GAMEPAD", Command::GamepadScreen),
        switch("AUTO ATTACK", settings.auto_attack, Command::AutoAttack),
        switch("AUTO PICKUP", settings.auto_pickup, Command::AutoPickup),
        switch(
            "BREAK BLOCKS",
            settings.breakable_blocks,
            Command::BreakBlocks,
        ),
    ]
}

fn exit() -> Item {
    menu(
        "EXIT?",
        vec![action("NO", Command::Back), action("YES", Command::Exit)],
    )
}

fn menu(label: &str, items: Vec<Item>) -> Item {
    Item {
        label: label.into(),
        kind: ItemKind::Menu(items),
    }
}

fn action(label: &str, command: Command) -> Item {
    Item {
        label: label.into(),
        kind: ItemKind::Action(command),
    }
}

fn switch(label: &str, is_on: bool, command: Command) -> Item {
    Item {
        label: label.into(),
        kind: ItemKind::Switch(is_on, command),
    }
}

fn text(label: &str, field: Field) -> Item {
    Item {
        label: label.into(),
        kind: ItemKind::Text(field),
    }
}

const KEYBOARD: &[(&str, &str)] = &[
    ("W A S D, arrows", "walk"),
    ("Shift", "walk slowly"),
    ("Q E, Del Ins", "turn"),
    ("Space", "jump"),
    ("R", "attack"),
    ("1 to 9", "take item"),
    ("I, B", "inventory"),
    ("U", "use item"),
    ("0, Y", "drop item"),
    ("P", "place item"),
    ("[ ]", "placement height"),
    ("K", "next skin"),
    ("F, then Space X", "fly on a bee"),
    ("J", "skis on or off"),
    ("Tab", "talk, send"),
    ("Tab held", "players"),
    ("F5 to F8", "say phrase"),
    ("  while talking", "store phrase"),
    ("  with Shift", "edit phrase"),
    ("M", "minimap"),
    ("V, F4", "first person"),
    ("T G H L", "look around"),
    ("F3, `", "weather"),
    ("F9", "hide interface"),
    ("F10", "screenshot"),
    ("F11", "full screen"),
    ("Ctrl + and -", "zoom"),
    ("\\", "menu"),
    ("Esc", "close"),
];

const MOUSE: &[(&str, &str)] = &[
    ("Left button", "walk there"),
    ("  near the edge", "turn"),
    ("  on an item", "take it"),
    ("  on yourself", "talk"),
    ("  twice", "place item"),
    ("Right button", "turn"),
    ("  and left", "attack"),
    ("In the inventory:", ""),
    ("Left button", "use item"),
    ("Right button", "drop item"),
];

const TOUCH: &[(&str, &str)] = &[
    ("Drag", "walk"),
    ("Second finger", "jump"),
    ("Left, right edge", "turn"),
    ("Touch an item", "take it"),
    ("Touch yourself", "talk"),
    ("  twice", "place item"),
    ("In the inventory:", ""),
    ("Touch an item", "use it"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_can_be_written_in_the_large_font() {
        fn check(items: &[Item]) {
            for Item { label, kind } in items {
                let has_letter =
                    |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || " .?".contains(c);
                assert!(label.chars().all(has_letter), "{label}");
                if let ItemKind::Menu(items) = kind {
                    check(items);
                }
            }
        }
        let facts = Facts {
            has_game: true,
            maps: &[],
            map: 0,
            is_fullscreen: false,
            is_first_person: false,
            settings: &Settings::default(),
        };
        check(&main_menu(&facts));
        check(&game_menu(&facts));
    }
}
