//! The sprites of actors and items.

use std::collections::{HashMap, HashSet};

use asciicker_sim::catalog;
use asciicker_sim::creatures::{self, CREATURES};
use asciicker_sim::skins::{Layers, Picture, Role, Sheet, Skins, Swoosh};
use bevy::prelude::*;

use super::Actor;
use super::compose::{Canvas, Piece};
use super::rig::{Land, Rig};
use crate::asset_loader::xp_sprite::PackedSprite;
use crate::render::effects::SAUCER;
use crate::render::figure;
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};

/// Shown for combinations that nobody has drawn.
pub const MARKER: &str = "marker";

/// What the skins of the actors look like.
#[derive(Resource, Clone, Copy)]
pub struct ActorSkins(pub &'static Skins);

impl Default for ActorSkins {
    fn default() -> Self {
        Self(Skins::built_in())
    }
}

/// What sheets are put together from.
#[derive(Resource, Default)]
pub struct Pieces {
    pending: HashMap<String, (Handle<PackedSprite>, Kind)>,
    loaded: HashMap<String, Piece>,
    swooshes: HashMap<String, SpriteAtlas>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Part(Role),
    Swoosh { is_drawn: bool },
}

/// Load everything at the start, so that nothing is missing for a moment when an actor
/// changes. Sheets that have to be put together follow when somebody looks like that.
pub fn load(
    asset_server: Option<Res<AssetServer>>,
    sprites: Option<ResMut<SpriteRegistry>>,
    skins: Res<ActorSkins>,
    mut pieces: ResMut<Pieces>,
) {
    let (Some(asset_server), Some(mut sprites)) = (asset_server, sprites) else {
        return;
    };
    sprites
        .loaded
        .insert(MARKER.to_string(), SpriteAtlas::marker());
    sprites.request(SAUCER, &asset_server);
    for item in catalog::ITEMS.iter() {
        if creatures::of_item(item.id).is_none() {
            for look in item.looks() {
                sprites.request(look.sprite, &asset_server);
            }
        }
    }
    for creature in CREATURES.iter() {
        let land = Land {
            ground: &|_| None,
            water: f32::MIN,
        };
        let pose = Rig::default().follow(creature, [0.0; 3], 90.0, 0.0, &land);
        let picture = figure::item_picture(&pose).unwrap_or_else(SpriteAtlas::marker);
        let name = creature.item.sprite.to_string();
        sprites.loaded.insert(name, picture);
    }
    let mut wanted = HashSet::new();
    for (_, _, look) in skins.0.all_looks() {
        let recipe = look.sheet.recipe();
        match recipe.picture {
            Picture::File(file) => sprites.request(&file, &asset_server),
            Picture::Layers(layers) => {
                let parts = layers.parts.iter();
                wanted.extend(parts.map(|part| (part.sheet.to_string(), Kind::Part(part.role))));
            }
        }
        wanted.extend(recipe.swoosh.map(|swoosh| {
            let is_drawn = swoosh.is_drawn;
            (swoosh.sheet, Kind::Swoosh { is_drawn })
        }));
    }
    for (name, kind) in wanted {
        let file = asset_server.load(format!("sprites/{name}.xp"));
        pieces.pending.insert(key(&name, kind), (file, kind));
    }
}

/// Some sheets are the swoosh of one look and a part of another.
fn key(name: &str, kind: Kind) -> String {
    match kind {
        Kind::Part(_) => name.to_string(),
        Kind::Swoosh { .. } => format!("{name}+swoosh"),
    }
}

/// Put together what is needed for the actors that are there and is not there yet.
pub fn compose(
    actors: Query<&Actor>,
    skins: Res<ActorSkins>,
    mut pieces: ResMut<Pieces>,
    sprites: Option<ResMut<SpriteRegistry>>,
    files: Option<Res<Assets<PackedSprite>>>,
    asset_server: Option<Res<AssetServer>>,
) {
    let (Some(mut sprites), Some(files)) = (sprites, files) else {
        return;
    };
    if !pieces.pending.is_empty() {
        pieces.take_loaded(&files, asset_server.as_deref());
    }
    for actor in &actors {
        let kind = actor.presentation.kind;
        let Some(look) = skins.0.look(&actor.appearance, kind) else {
            continue;
        };
        let name = look.sheet.name();
        if sprites.loaded.contains_key(&name) || sprites.pending.contains_key(&name) {
            continue;
        }
        let atlas = match pieces.sheet(&look.sheet, &sprites) {
            Ok(Some(atlas)) => atlas,
            Ok(None) => continue,
            Err(error) => {
                warn!("Sprite '{name}' cannot be put together: {error}");
                SpriteAtlas::marker()
            }
        };
        sprites.loaded.insert(name, atlas);
    }
}

impl Pieces {
    pub fn is_loading(&self) -> bool {
        !self.pending.is_empty()
    }

    fn take_loaded(&mut self, files: &Assets<PackedSprite>, asset_server: Option<&AssetServer>) {
        let Self {
            pending,
            loaded,
            swooshes,
        } = self;
        pending.retain(|name, (handle, kind)| {
            let Some(file) = files.get(&*handle) else {
                let failed = asset_server.is_some_and(|s| s.load_state(&*handle).is_failed());
                return !failed;
            };
            let file = file.unpack();
            let result = match kind {
                Kind::Part(role) => Piece::read(&file, *role).map(|piece| {
                    loaded.insert(name.clone(), piece);
                }),
                Kind::Swoosh { is_drawn } => SpriteAtlas::swoosh(&file, *is_drawn).map(|atlas| {
                    swooshes.insert(name.clone(), atlas);
                }),
            };
            if let Err(error) = result {
                warn!("Sheet '{name}' cannot be used: {error}");
            }
            false
        });
    }

    /// `None` as long as something is loading.
    fn sheet(
        &self,
        sheet: &Sheet,
        sprites: &SpriteRegistry,
    ) -> Result<Option<SpriteAtlas>, String> {
        let recipe = sheet.recipe();
        let picture = match &recipe.picture {
            Picture::File(file) if sprites.pending.contains_key(file) => return Ok(None),
            Picture::File(file) => {
                let atlas = sprites.loaded.get(file);
                atlas.ok_or(format!("{file} is missing"))?.clone()
            }
            Picture::Layers(layers) if self.lacks(layers) => return Ok(None),
            Picture::Layers(layers) => Canvas::compose(layers, &self.loaded)?.atlas(),
        };
        let Some(Swoosh {
            sheet,
            is_drawn,
            animation,
        }) = recipe.swoosh
        else {
            return Ok(Some(picture));
        };
        let name = key(&sheet, Kind::Swoosh { is_drawn });
        if self.pending.contains_key(&name) {
            return Ok(None);
        }
        let swoosh = self.swooshes.get(&name);
        let swoosh = swoosh.ok_or(format!("{sheet} is missing"))?;
        Ok(Some(SpriteAtlas::with_swoosh(&picture, animation, swoosh)))
    }

    fn lacks(&self, layers: &Layers) -> bool {
        let mut parts = layers.parts.iter();
        parts.any(|part| self.pending.contains_key(part.sheet))
    }
}
