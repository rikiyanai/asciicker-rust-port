//! What input tells the rest of the game.

use bevy::prelude::{Message, Resource};

/// Something the player wants to happen. Whoever is responsible carries it out.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Swing the weapon. One is equipped and the cooldown is over.
    Attack,
    /// Take the item with this id.
    PickUp(u16),
    /// Put the inventory focus on a row.
    SelectRow(usize),
    /// Move the inventory focus by so many rows.
    MoveFocus(i32),
    UseFocused,
    DropFocused,
    PlaceFocused,
    /// Place the block that is held, or hold one if there is none in the hand.
    PlaceHeld,
    /// Raise or lower where the held item is placed by one height step.
    PlacementHeight(i32),
    NextSkin,
    NextWeather,
    /// Say a stored phrase, 0 to 3.
    Say(usize),
    /// Store what is in the talk box as a phrase.
    StorePhrase(usize),
    /// Put a stored phrase into the talk box.
    RecallPhrase(usize),
    /// A character for the talk box; 8 is Backspace, 127 Delete.
    Type(u8),
    Cursor(Cursor),
    SendTalk,
    /// Input has opened, closed, turned on or turned off something.
    Switched(Switch, bool),
    /// The in-game menu has been opened. Keys and gamepad need its first entry
    /// highlighted.
    MenuOpened {
        highlight: bool,
    },
    /// Input for the main menu, the in-game menu or the gamepad screen.
    Screen(ScreenInput),
    Screenshot,
    FullScreen,
    GlyphSize(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Talk,
    Inventory,
    Minimap,
    CleanView,
    FirstPerson,
    Fly,
    Ski,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenInput {
    /// Key repeats are included.
    Key(ScreenKey),
    /// 32 to 126.
    Char(u8),
    Pointer {
        /// 0 is the left mouse button, 1 to 3 are fingers.
        id: usize,
        phase: Phase,
        cell: [i32; 2],
    },
    /// +1 is up.
    Wheel(i32),
    /// An output of the gamepad mapping.
    PadButton {
        button: usize,
        down: bool,
    },
    PadMounted(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Begin,
    Move,
    End,
    Cancel,
}

/// How the player wants to move, renewed every frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    /// To the right, forward and up, each -1 to 1 in steps of 1/127. The first two are
    /// relative to `yaw`.
    pub force: [f32; 3],
    /// Where the player looks, -180 to 180 degrees in steps of 0.01.
    pub yaw: f32,
    /// Stays set until somebody takes it.
    pub jump: bool,
    pub fly: bool,
    /// Wears skis. They do nothing for those who ride.
    pub ski: bool,
    /// What a script adds to the first two forces, and the share it takes away from them.
    pub scripted: [f32; 3],
}

impl Intent {
    pub fn take_jump(&mut self) -> bool {
        std::mem::take(&mut self.jump)
    }

    /// The force in the plane, relative to the world.
    pub fn world_force(&self) -> [f32; 2] {
        let [x, y, _] = self.force;
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        [x * cos - y * sin, x * sin + y * cos]
    }
}
