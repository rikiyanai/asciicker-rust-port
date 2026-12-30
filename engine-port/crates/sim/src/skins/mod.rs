//! What actors look like, read from files: `assets/sprites/skins/<name>/profile.json` says which
//! bodies a skin has, and `assets/sprites/gear/gear.json` how gear and mounts go with a body.
//!
//! What a skin can wear and ride follows from the sheets it has. A look without all its sheets
//! is no look; nothing stands in for it.

mod files;
mod read;
mod sheet;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::LazyLock;

use thiserror::Error;

use crate::appearance::{Appearance, Entry, Look, Playback, Presentation};
use crate::catalog::{self, Item, kind, slot};

pub use files::{Crown, Mount};
pub use sheet::{Layers, Part, Picture, Recipe, Role, Sheet, Swoosh};

include!(concat!(env!("OUT_DIR"), "/skins.rs"));

#[derive(Debug, Error)]
#[error("{0}")]
pub struct SkinError(String);

type Result<T> = std::result::Result<T, SkinError>;

/// Bits of items, in the order of `Skins::items`.
type Items = u32;

#[derive(Debug)]
pub struct Skins {
    items: Vec<&'static Item>,
    families: Vec<Family>,
    poses: Vec<Pose>,
    /// By the ids of their profiles.
    skins: Vec<Skin>,
}

#[derive(Debug)]
struct Family {
    name: String,
    crown: Option<Crown>,
    mount: Option<Mount>,
    layers: Vec<Layer>,
}

#[derive(Debug)]
struct Layer {
    with: Items,
    sheet: String,
    is_swoosh: bool,
}

#[derive(Debug)]
struct Pose {
    kind: u16,
    mount: Wanted,
    weapon: Wanted,
    family: usize,
    playback: Playback,
    walks: bool,
    /// Shows the rider alone.
    hides_mount: bool,
    /// Family and animation.
    swoosh: Option<(usize, usize)>,
}

/// The mount or weapon of a pose.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wanted {
    Any,
    /// 0 for none.
    Only(u16),
}

impl Wanted {
    fn fits(self, id: u16) -> bool {
        self == Self::Any || self == Self::Only(id)
    }
}

/// A skin and the profile that goes with it.
#[derive(Debug)]
pub struct Skin {
    pub id: u16,
    pub profile: u16,
    pub slug: String,
    /// The name by which players ask for it, if they can.
    pub alias: Option<String>,
    kinds: Vec<u16>,
    /// One for each family.
    bodies: Vec<Option<String>>,
    /// Skins without it use no gear and no mounts.
    fit: Option<Fit>,
    drawn: Option<Drawn>,
}

#[derive(Debug)]
struct Fit {
    is_model: bool,
    adjustments: Vec<Adjustment>,
}

/// How an item differs on a skin in some frames.
#[derive(Debug)]
pub struct Adjustment {
    item: Items,
    /// Sets of bits, as the next two.
    families: u64,
    angles: u64,
    frames: u64,
    /// Cells to the right and up.
    pub offset: [i32; 2],
    /// Rows and columns from the crown where the item is not drawn.
    pub mask: Vec<[i32; 2]>,
    /// The same for the body.
    pub covers: Vec<[i32; 2]>,
    /// Where the item has its color also in the half of the cell that it leaves free.
    pub fill: Vec<[i32; 2]>,
    /// The body is not drawn in any cell that the item touches.
    pub hides_body: bool,
    pub is_behind: bool,
}

impl Adjustment {
    /// `frame` counts through all animations.
    pub fn fits(&self, angle: usize, frame: usize) -> bool {
        self.angles >> angle & 1 != 0 && self.frames >> frame & 1 != 0
    }
}

#[derive(Debug)]
struct Drawn {
    places: Vec<Vec<(Items, u8)>>,
    /// One for each family.
    names: Vec<Option<String>>,
}

impl Drawn {
    fn sheet(&self, family: usize, worn: Items) -> Option<String> {
        let mut name = self.names[family].clone()?;
        let mut left = worn;
        for place in &self.places {
            let item = place.iter().find(|(item, _)| worn & item != 0);
            left &= !item.map_or(0, |(item, _)| *item);
            name += &item.map_or(0, |(_, digit)| *digit).to_string();
        }
        (left == 0).then_some(name)
    }
}

impl Skin {
    fn alias(&self) -> Option<&str> {
        self.alias.as_deref()
    }
}

impl Skins {
    /// The skins that this program was built with.
    pub fn built_in() -> &'static Self {
        static BUILT_IN: LazyLock<Skins> = LazyLock::new(|| {
            let skins = Skins::read(GEAR, PROFILES, SHEETS);
            skins.unwrap_or_else(|error| panic!("the files of the skins are wrong: {error}"))
        });
        &BUILT_IN
    }

    /// The same, but as in C++ only the adventurer uses gear and mounts. For what was recorded there.
    pub fn as_in_cpp() -> &'static Self {
        static AS_IN_CPP: LazyLock<Skins> = LazyLock::new(|| {
            let mut skins = Skins::read(GEAR, PROFILES, SHEETS).expect("the files are right");
            for skin in &mut skins.skins {
                skin.fit.take_if(|fit| !fit.is_model);
            }
            skins
        });
        &AS_IN_CPP
    }

    /// Reads `gear/gear.json`, the profiles with the names of their folders, and the names of all
    /// sheets. Refuses what is unknown, has no sheet, or is a sheet of skins or gear for nothing.
    pub fn read(gear: &str, profiles: &[(&str, &str)], sheets: &[&str]) -> Result<Self> {
        let about = |place: &str, error: String| SkinError(format!("{place}: {error}"));
        let gear: files::Gear =
            serde_json::from_str(gear).map_err(|error| about("gear.json", error.to_string()))?;
        let mut skins = read::gear(&gear).map_err(|SkinError(error)| about("gear.json", error))?;
        for (name, text) in profiles {
            let skin = serde_json::from_str(text)
                .map_err(|error| SkinError(error.to_string()))
                .and_then(|file| read::skin(&skins, file, (name, sheets)))
                .map_err(|SkinError(error)| about(name, error))?;
            skins.skins.push(skin);
        }
        skins.skins.sort_by_key(|skin| skin.profile);
        skins.check(sheets)?;
        Ok(skins)
    }

    /// Reads the same from the folder `sprites`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_folder(sprites: &std::path::Path) -> Result<Self> {
        let mut files = Vec::new();
        find(sprites, "", &mut files).map_err(|error| SkinError(error.to_string()))?;
        let text = |name: &str| {
            let text = std::fs::read_to_string(sprites.join(name));
            text.map_err(|error| SkinError(format!("{name}: {error}")))
        };
        let mut profiles = Vec::new();
        for file in &files {
            let folder = file.strip_prefix("skins/");
            if let Some(folder) = folder.and_then(|file| file.strip_suffix("/profile.json")) {
                profiles.push((folder, text(file)?));
            }
        }
        let profiles: Vec<_> = profiles.iter().map(|(name, t)| (*name, &**t)).collect();
        let sheets: Vec<_> = files.iter().filter_map(|f| f.strip_suffix(".xp")).collect();
        Self::read(&text("gear/gear.json")?, &profiles, &sheets)
    }

    fn check(&self, sheets: &[&str]) -> Result<()> {
        for (i, skin) in self.skins.iter().enumerate() {
            for other in &self.skins[..i] {
                let has_same = other.profile == skin.profile
                    || other.id == skin.id
                    || other.slug == skin.slug
                    || skin.alias.is_some() && other.alias == skin.alias;
                if has_same {
                    let (a, b) = (&other.slug, &skin.slug);
                    return Err(SkinError(format!("{a} and {b} share an id or a name")));
                }
            }
            for &kind in &skin.kinds {
                let bare = Appearance {
                    skin: skin.id,
                    ..Appearance::default()
                };
                if self.look(&bare, kind).is_none() {
                    let slug = &skin.slug;
                    return Err(SkinError(format!("{slug} has no body for kind {kind}")));
                }
            }
        }
        if self.choices().next().is_none() {
            return Err(SkinError("there is no skin to choose".into()));
        }
        let used = self.files();
        if let Some(name) = used.iter().find(|name| !sheets.contains(&name.as_str())) {
            return Err(SkinError(format!("the sheet {name} is missing")));
        }
        let is_ours = |name: &str| name.starts_with("skins/") || name.starts_with("gear/");
        match sheets.iter().find(|n| is_ours(n) && !used.contains(**n)) {
            Some(name) => Err(SkinError(format!("nothing uses the sheet {name}"))),
            None => Ok(()),
        }
    }

    /// The names of all sheets that looks are made of.
    pub fn files(&self) -> BTreeSet<String> {
        let mut files = BTreeSet::new();
        // Also what no skin can use yet.
        for family in &self.families {
            let mount = family.mount.iter();
            files.extend(
                mount
                    .flat_map(|m| [Some(m.rear.clone()), m.front.clone()])
                    .flatten(),
            );
            files.extend(family.layers.iter().map(|layer| layer.sheet.clone()));
        }
        for skin in &self.skins {
            files.extend(skin.bodies.iter().flatten().cloned());
        }
        for (_, _, look) in self.all_looks() {
            let recipe = look.sheet.recipe();
            files.extend(recipe.swoosh.map(|swoosh| swoosh.sheet));
            if let Picture::File(file) = recipe.picture {
                files.insert(file);
            }
        }
        files
    }

    fn items_in(&self, items: Items) -> impl Iterator<Item = &'static Item> {
        let all = self.items.iter().enumerate();
        all.filter(move |(i, _)| items >> i & 1 != 0)
            .map(|(_, item)| *item)
    }

    /// The sheet and playback for a look, or `None` for a combination nobody has drawn.
    pub fn look(&self, appearance: &Appearance, presentation_kind: u16) -> Option<Look<'_>> {
        if appearance.variation != 0 || appearance.rig != u16::from(appearance.mount != 0) {
            return None;
        }
        let skin = self.skins.iter().find(|skin| skin.id == appearance.skin)?;
        let (mut worn, mut weapon) = (0, 0);
        for entry in &appearance.entries {
            if matches!(entry.slot, slot::BODY | slot::MOUNT) {
                continue;
            }
            let is_it = |item: &&Item| (item.id, item.slot) == (entry.item, entry.slot);
            let index = self.items.iter().position(is_it)?;
            if entry.style != catalog::STYLE_DEFAULT {
                return None;
            }
            worn |= 1 << index;
            if entry.slot == slot::WEAPON {
                weapon = entry.item;
            }
        }
        let mount = appearance.mount;
        let uses_gear = worn != 0 || mount != 0;
        if !skin.kinds.contains(&presentation_kind)
            || uses_gear && skin.fit.is_none()
            || mount != 0 && catalog::mount(mount).is_none()
        {
            return None;
        }
        let pose = self.poses.iter().find(|pose| {
            pose.kind == presentation_kind && pose.mount.fits(mount) && pose.weapon.fits(weapon)
        })?;
        let sheet = Sheet {
            skins: self,
            skin,
            pose,
            worn,
        };
        let has_picture = || {
            let layers = sheet.family().layers.iter();
            let single = layers.filter(|layer| layer.with.is_power_of_two());
            let shown = single.fold(0, |shown, layer| shown | layer.with);
            sheet.body().is_some() && worn & !shown == 0
        };
        let has_all = (sheet.drawn(pose.family).is_some() || has_picture())
            && (pose.swoosh.is_none() || sheet.swoosh().is_some());
        has_all.then_some(Look {
            sheet,
            playback: pose.playback,
            walks: pose.walks,
        })
    }

    /// Whether there is a picture of everything that somebody does who wears and rides this, in
    /// whatever style. If not, the server lets nobody put it on.
    pub fn is_complete(&self, appearance: &Appearance) -> bool {
        let mut appearance = appearance.clone();
        for entry in &mut appearance.entries {
            entry.style = catalog::STYLE_DEFAULT;
        }
        let swing = appearance.swing_kind();
        let mut kinds = vec![kind::IDLE_WALK, kind::DEATH, swing];
        if appearance.mount == 0 && self.can_ski(&appearance) {
            kinds.extend([kind::SKI, Presentation::on_skis(swing)]);
        }
        let mut kinds = kinds.into_iter();
        kinds.all(|kind| self.look(&appearance, kind).is_some())
    }

    /// Whether the skin of this look has been drawn on skis.
    pub fn can_ski(&self, appearance: &Appearance) -> bool {
        let mut skins = self.skins.iter();
        skins.any(|skin| skin.id == appearance.skin && skin.kinds.contains(&kind::SKI))
    }

    /// Everything that actors can look like, with the kind.
    pub fn all_looks(&self) -> impl Iterator<Item = (Appearance, u16, Look<'_>)> {
        let appearances = self.skins.iter().flat_map(|skin| {
            let bare = Appearance {
                profile: skin.profile,
                skin: skin.id,
                ..Appearance::default()
            };
            let mut all = vec![bare];
            for item in &self.items {
                let slot_is_free = |look: &&Appearance| look.entry(item.slot).is_none();
                let mut more: Vec<_> = all.iter().filter(slot_is_free).cloned().collect();
                for look in &mut more {
                    look.wear(Entry::worn(item));
                }
                all.append(&mut more);
            }
            let mounts = [0].into_iter().chain(catalog::MOUNTS.iter().map(|m| m.id));
            let rides = |mount| {
                let mut all = all.clone();
                all.iter_mut().for_each(|look| look.set_mount(mount));
                all
            };
            mounts.flat_map(rides).collect::<Vec<_>>()
        });
        appearances.flat_map(move |appearance| {
            let kinds = [
                kind::IDLE_WALK,
                kind::ATTACK,
                kind::DEATH,
                kind::SKI,
                kind::SKI_ATTACK,
            ];
            kinds.into_iter().filter_map(move |kind| {
                let look = self.look(&appearance, kind)?;
                Some((appearance.clone(), kind, look))
            })
        })
    }

    pub fn profile(&self, id: u16) -> Option<&Skin> {
        self.skins.iter().find(|skin| skin.profile == id)
    }

    /// The skins that players can choose with their names, in the order in which K steps through
    /// them. The first one is the default.
    pub fn choices(&self) -> impl Iterator<Item = (&str, &Skin)> + Clone {
        let named = |skin| (Skin::alias(skin), skin);
        let choices = self.skins.iter().map(named);
        choices.filter_map(|(alias, skin)| Some((alias?, skin)))
    }

    /// The skin called `alias`, ignoring case. Empty, `default` and unknown names give the
    /// default.
    pub fn requested(&self, alias: &str) -> &Skin {
        let mut choices = self.choices();
        let found = choices.find(|(name, _)| name.eq_ignore_ascii_case(alias));
        let found = found.or_else(|| self.choices().next());
        found.expect("checked when reading").1
    }

    /// The skin after `profile` in the cycle; the first one for profiles that nobody can choose.
    pub fn after(&self, profile: u16) -> &Skin {
        let mut choices = self.choices().map(|(_, skin)| skin);
        choices.find(|skin| skin.profile == profile);
        choices.next().unwrap_or_else(|| self.requested(""))
    }
}

/// The files in `folder` and the folders in it, with `/` between the parts of their names.
#[cfg(not(target_arch = "wasm32"))]
fn find(folder: &std::path::Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            find(&entry.path(), &format!("{name}/"), files)?;
        } else {
            files.push(name);
        }
    }
    Ok(())
}
