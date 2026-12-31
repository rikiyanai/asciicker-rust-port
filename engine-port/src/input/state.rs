//! What input has to know about the interface and the player.

use bevy::prelude::Resource;

/// Columns of the two buttons in the upper corners.
pub const BAR_WIDTH: i32 = 7;
/// Rows of the two buttons in the upper corners.
pub const BAR_HEIGHT: i32 = 6;
/// Columns at either side of the view that turn the player while they are pressed.
pub const TURN_WIDTH: i32 = 8;

/// Who gets the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    MainMenu,
    Menu,
    GamepadScreen,
    World,
}

/// What is open. Input and interface both change it.
#[derive(Resource, Clone, Debug)]
pub struct UiState {
    pub main_menu: bool,
    /// The menu within the game.
    pub menu: bool,
    pub gamepad_screen: bool,
    pub talk: bool,
    /// The interface tells whether there is text in the talk box.
    pub talk_empty: bool,
    pub keyboard: bool,
    pub inventory: bool,
    pub minimap: bool,
    /// A finger has touched the screen, so what has a key needs a place to touch as well.
    pub has_touch: bool,
    pub clean_view: bool,
    /// The list of players, shown while Tab is held.
    pub player_list: bool,
    pub first_person: bool,
    /// Degrees by which the first-person view looks up.
    pub pitch: f32,
    /// Slot of the pickup strip that the gamepad has selected.
    pub pickup_highlight: Option<usize>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            main_menu: false,
            menu: false,
            gamepad_screen: false,
            talk: false,
            talk_empty: true,
            keyboard: false,
            inventory: false,
            minimap: true,
            has_touch: false,
            clean_view: false,
            player_list: false,
            first_person: false,
            pitch: 0.0,
            pickup_highlight: None,
        }
    }
}

impl UiState {
    pub fn layer(&self) -> Layer {
        if self.main_menu {
            Layer::MainMenu
        } else if self.menu {
            Layer::Menu
        } else if self.gamepad_screen {
            Layer::GamepadScreen
        } else {
            Layer::World
        }
    }

    pub fn open_menu(&mut self) {
        self.menu = true;
        self.gamepad_screen = false;
        self.talk = false;
        self.talk_empty = true;
        self.keyboard = false;
        self.inventory = false;
    }
}

/// What the player has and can reach.
#[derive(Resource, Clone, Debug, Default)]
pub struct Situation {
    /// Id of the equipped weapon.
    pub weapon: Option<u16>,
    /// A swing would hit somebody.
    pub target_in_reach: bool,
    /// An item is equipped that can be placed.
    pub placeable: bool,
    /// Such an item is in the hand or in the inventory.
    pub carries_block: bool,
    /// How many of them.
    pub blocks: usize,
    /// The place ahead has room for the one in the hand.
    pub has_room: bool,
    /// The block that is taken first of those in reach, and whether it stands.
    pub block_in_reach: Option<(u16, bool)>,
    /// Items in reach, the nearest first.
    pub pickups: Vec<Pickup>,
    /// How many of them the pickup strip shows.
    pub strip_len: usize,
    /// Sits on something, where skis are of no use.
    pub has_skis: bool,
    pub ski_pickup: Option<u16>,
    pub rides: bool,
    /// Sits on a bee that is not flying, which walks at half speed.
    pub grounded_bee: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pickup {
    pub item: u16,
    /// Never taken automatically.
    pub explicit_only: bool,
}

impl Situation {
    /// The item in a slot of the pickup strip.
    pub(super) fn in_strip(&self, slot: usize) -> Option<u16> {
        let shown = &self.pickups[..self.strip_len.min(self.pickups.len())];
        shown.get(slot).map(|pickup| pickup.item)
    }
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct InputSettings {
    /// Swings by itself, unlike C++ only at somebody in reach: a swing at nobody would
    /// delay the next one of the player.
    pub auto_attack: bool,
    pub auto_pickup: bool,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            auto_attack: true,
            auto_pickup: true,
        }
    }
}

/// Something on the screen that reacts to mouse and fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTarget {
    InventoryPanel,
    InventoryRow(usize),
    /// The pickup strip with its frame.
    PickupStrip,
    /// An item of the strip without its frame.
    PickupSlot(usize),
    HeldPreview,
    /// Shown to fingers while there is a block to place.
    PlaceButton,
    /// Shown to fingers while there is a block to take.
    TakeButton,
    /// Shown to fingers: puts skis on or takes them off.
    SkiButton,
    /// Goes away when a finger wipes over it to either side.
    Minimap,
    /// Brings the minimap back.
    MinimapTab,
    /// A key of the on-screen keyboard; row 0 is the top one.
    KeyCap {
        row: usize,
        column: usize,
    },
    /// The player's sprite and the open talk box.
    Character,
}

/// Where the interface has drawn what, in cells with row 0 at the bottom. It is
/// renewed with every frame drawn.
#[derive(Resource, Clone, Debug, Default)]
pub struct UiAreas {
    /// Columns the inventory covers at the left.
    pub scene_shift: i32,
    areas: Vec<(UiTarget, [i32; 4])>,
}

impl UiAreas {
    pub fn clear(&mut self) {
        self.areas.clear();
    }

    /// Adds a rectangle. A target may consist of several.
    pub fn add(&mut self, target: UiTarget, x: i32, y: i32, width: i32, height: i32) {
        self.areas.push((target, [x, y, width, height]));
    }

    /// The first wanted target at a cell.
    pub fn hit(&self, cell: [i32; 2], wanted: impl Fn(UiTarget) -> bool) -> Option<UiTarget> {
        let covers = |[x, y, width, height]: [i32; 4]| {
            (x..x + width).contains(&cell[0]) && (y..y + height).contains(&cell[1])
        };
        self.areas
            .iter()
            .find(|&&(target, area)| wanted(target) && covers(area))
            .map(|&(target, _)| target)
    }

    /// Whether the inventory panel reaches this row.
    pub(super) fn beside_panel(&self, row: i32) -> bool {
        self.areas.iter().any(|&(target, [_, y, _, height])| {
            target == UiTarget::InventoryPanel && (y..y + height).contains(&row)
        })
    }
}
