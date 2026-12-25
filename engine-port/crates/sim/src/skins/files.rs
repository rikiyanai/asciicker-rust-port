//! The files that say what skins, poses and gear look like, as they are written.

use std::collections::BTreeMap;

use serde::Deserialize;

/// `gear/gear.json`: what all skins share.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gear {
    pub families: BTreeMap<String, Family>,
    /// The first one that fits counts.
    pub poses: Vec<Pose>,
}

/// Sheets with the same frames, which can be laid over each other.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Family {
    /// Without this no cells can be named.
    pub crown: Option<Crown>,
    pub mount: Option<Mount>,
    /// From the lowest to the highest.
    pub layers: Vec<Layer>,
}

/// The cell of the body in which the head ends, the same in every frame of an angle. For the
/// dying it is that of the last frame, in which they still stand.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crown {
    /// From the upper edge, and in reflections from the lower one.
    pub row: i32,
    /// One for each view angle.
    pub columns: Vec<i32>,
}

/// What it hides of a rider is cut out of the bodies and of the gear.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    /// Lies below the rider.
    pub rear: String,
    /// Lies over the body, such as ears that have no ground of their own.
    pub front: Option<String>,
    /// Shows only this animation, again and again, instead of the same one as the rider.
    pub animation: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Names of items. The layer shows if all of them are worn. One with several items mends
    /// the places where these meet.
    pub with: Vec<String>,
    pub sheet: String,
    /// Brightens what is below instead of covering it.
    #[serde(default)]
    pub is_swoosh: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub kind: String,
    /// Name of the item, `none` or `any`.
    pub mount: String,
    /// Name of the item, `none` or `any`.
    pub weapon: String,
    pub family: String,
    pub playback: Playback,
    /// Whether the second animation shows while the actor moves.
    #[serde(default)]
    pub walks: bool,
    /// The mount of the family is not drawn, because what they ride is drawn in another way.
    #[serde(default)]
    pub hides_mount: bool,
    pub swoosh: Option<Swoosh>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Playback {
    Loop,
    Clamp,
    ReverseClamp,
}

/// Only the swoosh of another family, over one animation of this one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swoosh {
    pub family: String,
    pub animation: usize,
}

/// `skins/<name>/profile.json`
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub skin: u16,
    pub profile: u16,
    /// Name of the profile, sent to clients.
    pub slug: String,
    /// The name by which players ask for the skin. Nobody can choose one without.
    pub alias: Option<String>,
    /// What the actor is ever seen doing.
    pub kinds: Vec<String>,
    /// Bodies by family, without gear and mount. Those in the folder of the skin have the names of
    /// their families and are found without being named here.
    #[serde(default)]
    pub bodies: BTreeMap<String, String>,
    /// Without this the skin uses no gear and no mounts.
    pub gear: Option<Fit>,
    pub drawn: Option<Drawn>,
}

/// How gear looks on this body.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    /// The body that wears the gear in the sheets which the gear was taken from. It moves its arms
    /// as it does there.
    #[serde(default)]
    pub is_model: bool,
    #[serde(default)]
    pub adjust: Vec<Adjustment>,
}

/// A change for one item. Everything that fits a frame counts. Cells are `[row, column]` from the
/// crown of the head; in reflections up is down.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adjustment {
    pub item: String,
    /// All without this, and so on.
    pub families: Option<Vec<String>>,
    pub angles: Option<Vec<usize>>,
    /// Counted through all animations.
    pub frames: Option<Vec<usize>>,
    /// Moves the item this many cells to the right and up.
    #[serde(default)]
    pub offset: [i32; 2],
    /// Where the item is not drawn.
    #[serde(default)]
    pub mask: Vec<[i32; 2]>,
    /// Where the body is not drawn, such as hair that would stand out beside a helmet.
    #[serde(default)]
    pub covers: Vec<[i32; 2]>,
    /// Where the item has its color also in the half of the cell that it leaves free.
    #[serde(default)]
    pub fill: Vec<[i32; 2]>,
    /// The body is not drawn in any cell that the item touches.
    #[serde(default)]
    pub hides_body: bool,
    /// The body goes over the item.
    #[serde(default)]
    pub is_behind: bool,
}

/// Whole pictures of the body with gear and mount, which are used before anything is put
/// together. The name of a sheet is that of the family, followed by one digit for each place.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawn {
    /// The digits of the items that share a place; 0 if none of them is worn.
    pub places: Vec<BTreeMap<String, u8>>,
    pub families: BTreeMap<String, String>,
}
