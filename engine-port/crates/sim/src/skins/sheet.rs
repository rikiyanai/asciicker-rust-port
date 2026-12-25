//! How to come by the picture of a look.

use super::files::{Crown, Mount};
use super::{Adjustment, Family, Items, Pose, Skin, Skins};

/// The sheet of a look. It is drawn, or has to be put together.
#[derive(Debug, Clone, Copy)]
pub struct Sheet<'a> {
    pub(super) skins: &'a Skins,
    pub(super) skin: &'a Skin,
    pub(super) pose: &'a Pose,
    pub(super) worn: Items,
}

/// How to come by a sheet.
#[derive(Debug)]
pub struct Recipe<'a> {
    pub picture: Picture<'a>,
    /// Goes over an animation of the picture, frame by frame.
    pub swoosh: Option<Swoosh>,
}

#[derive(Debug)]
pub enum Picture<'a> {
    /// The file with this name in `assets/sprites`, without extension.
    File(String),
    Layers(Layers<'a>),
}

#[derive(Debug)]
pub struct Layers<'a> {
    /// From the lowest to the highest.
    pub parts: Vec<Part<'a>>,
    /// Where the head is in the frames of the body.
    pub crown: Option<&'a Crown>,
    /// Whether the gear was taken from sheets of this body.
    pub is_model: bool,
}

/// A swoosh of other frames than the picture that it lies over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swoosh {
    pub sheet: String,
    /// It is the last layer of a drawn sheet, else what a sheet of gear shows.
    pub is_drawn: bool,
    /// The animation of the picture.
    pub animation: usize,
}

#[derive(Debug, Clone)]
pub struct Part<'a> {
    pub sheet: &'a str,
    pub role: Role,
    /// Changes for the items it shows.
    pub adjustments: Vec<&'a Adjustment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Mount {
        /// The only animation that it shows, if it does not follow the rider.
        animation: Option<usize>,
    },
    Body,
    /// Several items together only mend the places where they meet.
    Gear {
        is_single: bool,
    },
    Swoosh,
}

impl<'a> Sheet<'a> {
    pub(super) fn family(&self) -> &'a Family {
        &self.skins.families[self.pose.family]
    }

    pub(super) fn body(&self) -> Option<&'a String> {
        self.skin.bodies[self.pose.family].as_ref()
    }

    fn mount(&self) -> Option<&'a Mount> {
        let mount = self.family().mount.as_ref();
        mount.filter(|_| !self.pose.hides_mount)
    }

    /// The file that shows all of it, if there is one.
    pub(super) fn drawn(&self, family: usize) -> Option<String> {
        if self.pose.hides_mount {
            return None;
        }
        self.skin.drawn.as_ref()?.sheet(family, self.worn)
    }

    /// Different for every sheet. That of a sheet which is only a file is the name of the file.
    pub fn name(&self) -> String {
        let mut name = self.file().unwrap_or_else(|| {
            let mut name = format!("{}:{}", self.skin.slug, self.family().name);
            for item in self.skins.items_in(self.worn) {
                name = name + "+" + item.slug;
            }
            name
        });
        if self.pose.hides_mount {
            name += "+alone";
        }
        if self.pose.swoosh.is_some() {
            name += "+swoosh";
        }
        name
    }

    /// The name of the file with the picture, unless that has to be put together.
    fn file(&self) -> Option<String> {
        let is_bare = self.worn == 0 && self.family().mount.is_none();
        self.drawn(self.pose.family)
            .or_else(|| self.body().filter(|_| is_bare).cloned())
    }

    pub(super) fn swoosh(&self) -> Option<Swoosh> {
        let (family, animation) = self.pose.swoosh?;
        let common = || {
            let mut layers = self.skins.families[family].layers.iter();
            let layer = layers.find(|layer| layer.is_swoosh && self.wears(layer.with))?;
            Some(layer.sheet.clone())
        };
        let drawn = self.drawn(family);
        Some(Swoosh {
            is_drawn: drawn.is_some(),
            sheet: drawn.or_else(common)?,
            animation,
        })
    }

    fn wears(&self, items: Items) -> bool {
        self.worn & items == items
    }

    pub fn recipe(&self) -> Recipe<'a> {
        let file = self.file().map(Picture::File);
        Recipe {
            picture: file.unwrap_or_else(|| Picture::Layers(self.layers())),
            swoosh: self.swoosh(),
        }
    }

    /// The parts to put together, even if there is a file with the picture. The body has to be
    /// there.
    pub fn layers(&self) -> Layers<'a> {
        let family = self.family();
        let fit = self.skin.fit.as_ref();
        let part = |sheet, role, items: Items| {
            let all = fit.iter().flat_map(|fit| &fit.adjustments);
            let fits = |a: &&Adjustment| a.families >> self.pose.family & 1 != 0;
            Part {
                sheet,
                role,
                adjustments: all.filter(|a| fits(a) && a.item & items != 0).collect(),
            }
        };
        let mount = self.mount();
        let animation = mount.and_then(|mount| mount.animation);
        let of_mount = |sheet: &'a String| part(sheet, Role::Mount { animation }, 0);
        let mut parts = Vec::new();
        parts.extend(mount.map(|mount| of_mount(&mount.rear)));
        parts.extend(self.body().map(|body| part(body, Role::Body, 0)));
        parts.extend(mount.and_then(|mount| mount.front.as_ref()).map(of_mount));
        let worn = family.layers.iter().filter(|layer| self.wears(layer.with));
        parts.extend(worn.map(|layer| {
            let is_single = layer.with.is_power_of_two();
            let role = match layer.is_swoosh {
                true => Role::Swoosh,
                false => Role::Gear { is_single },
            };
            part(&layer.sheet, role, layer.with)
        }));
        Layers {
            parts,
            crown: family.crown.as_ref(),
            is_model: fit.is_some_and(|fit| fit.is_model),
        }
    }
}
