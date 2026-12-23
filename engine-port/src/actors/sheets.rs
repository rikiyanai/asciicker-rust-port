//! The sprites of actors and items.

use std::collections::BTreeSet;

use asciicker_sim::appearance::{Appearance, ENTRY_EQUIPPED, Entry, Sheet};
use asciicker_sim::catalog::{self, ProfileKind, item_id, kind, mount_id, slot};
use bevy::prelude::*;

use crate::asset_loader::xp_sprite::XpSprite;
use crate::render::assembly::MeshRegistry;
use crate::render::effects::SAUCER;
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};

/// Shown for combinations that nobody has drawn.
pub const MARKER: &str = "marker";

/// Name of a sheet in the `SpriteRegistry`.
pub fn name(sheet: &Sheet) -> String {
    match sheet {
        Sheet::BeeSwordAttack { .. } => format!("{}+swoosh", sheet.stem()),
        _ => sheet.stem(),
    }
}

/// Sheets of the attack on foot, from which `compose` makes that on a bee: name of the
/// result, name of the bee, and the attack.
#[derive(Resource, Default)]
pub struct Swooshes(Vec<(String, String, Handle<XpSprite>)>);

/// Every sheet that an actor can have.
pub fn all_sheets() -> impl Iterator<Item = Sheet> {
    catalog::PROFILES.iter().flat_map(|profile| {
        let is_plain = profile.kind != ProfileKind::FullPlayer;
        let count = if is_plain { 1 } else { 8 * 3 * 3 };
        (0..count).flat_map(move |i| {
            let mut appearance = Appearance::default();
            appearance.apply_profile(profile);
            appearance.set_mount([0, mount_id::WOLF, mount_id::BEE][i / 24]);
            let gear = [
                (i & 1 != 0, slot::ARMOR, item_id::ARMOUR),
                (i & 2 != 0, slot::HEAD, item_id::HELMET),
                (i & 4 != 0, slot::SHIELD, item_id::SHIELD),
                (i / 8 % 3 == 1, slot::WEAPON, item_id::SWORD),
                (i / 8 % 3 == 2, slot::WEAPON, item_id::CROSSBOW),
            ];
            for (_, slot, item) in gear.into_iter().filter(|(is_worn, ..)| *is_worn) {
                appearance.wear(Entry {
                    slot,
                    item,
                    style: catalog::STYLE_DEFAULT,
                    flags: ENTRY_EQUIPPED,
                    instance: 0,
                });
            }
            let kinds = [kind::IDLE_WALK, kind::ATTACK, kind::DEATH];
            kinds
                .into_iter()
                .filter_map(move |kind| appearance.look(kind).map(|look| look.sheet))
        })
    })
}

/// Load everything at the start, so that nothing is missing for a moment when an actor
/// changes.
pub fn load(
    asset_server: Option<Res<AssetServer>>,
    sprites: Option<ResMut<SpriteRegistry>>,
    meshes: Option<ResMut<MeshRegistry>>,
    mut swooshes: ResMut<Swooshes>,
) {
    let (Some(asset_server), Some(mut sprites), Some(mut meshes)) = (asset_server, sprites, meshes)
    else {
        return;
    };
    sprites
        .loaded
        .insert(MARKER.to_string(), SpriteAtlas::marker());
    sprites.request(SAUCER, &asset_server);
    for sheet in all_sheets() {
        sprites.request(&sheet.stem(), &asset_server);
    }
    let composites: BTreeSet<_> = all_sheets()
        .filter_map(|sheet| match sheet {
            Sheet::BeeSwordAttack {
                armor,
                helmet,
                shield,
            } => Some((name(&sheet), sheet.stem(), [armor, helmet, shield])),
            _ => None,
        })
        .collect();
    swooshes.0 = composites
        .into_iter()
        .map(|(name, bee, [armor, helmet, shield])| {
            let attack = format!("sprites/attack-{armor}{helmet}{shield}1.xp");
            (name, bee, asset_server.load(attack))
        })
        .collect();
    for item in &catalog::ITEMS {
        sprites.request(item.sprite, &asset_server);
        if let Some(block) = &item.block {
            let mesh = asset_server.load(format!("meshes/{}.akm", block.mesh));
            meshes.meshes.insert(format!("{}.akm", block.mesh), mesh);
        }
    }
}

/// Put the sheets of sword attacks on a bee together once their parts are there.
pub fn compose(
    mut swooshes: ResMut<Swooshes>,
    sprites: Option<ResMut<SpriteRegistry>>,
    files: Option<Res<Assets<XpSprite>>>,
) {
    let (Some(mut sprites), Some(files), false) = (sprites, files, swooshes.0.is_empty()) else {
        return;
    };
    swooshes.0.retain(|(name, bee, attack)| {
        let (Some(bee), Some(attack)) = (sprites.loaded.get(bee), files.get(attack)) else {
            return true;
        };
        match SpriteAtlas::from_last_layer(attack) {
            Ok(swoosh) => {
                let atlas = SpriteAtlas::bee_sword_attack(bee, &swoosh);
                sprites.loaded.insert(name.clone(), atlas);
            }
            Err(error) => warn!("Sprite '{name}' will not be drawn: {error}"),
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sheet_has_a_file() {
        let sprites = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sprites");
        let mut stems: BTreeSet<String> = all_sheets().map(|sheet| sheet.stem()).collect();
        // 112 of the adventurer, 2 of Wallace and Gromit and 2 of each of the others.
        assert_eq!(stems.len(), 120);
        stems.extend(catalog::ITEMS.iter().map(|item| item.sprite.to_string()));
        stems.insert(SAUCER.to_string());
        for stem in stems {
            assert!(sprites.join(format!("{stem}.xp")).exists(), "{stem}");
        }
    }
}
