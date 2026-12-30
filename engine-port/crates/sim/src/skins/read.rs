//! Turns the files into what they mean, and refuses what makes no sense.

use std::collections::BTreeMap;

use super::*;
use crate::catalog::ItemUse;

/// Sizes of the fields that carry these names over the wire.
const MAX_SLUG: usize = 32;
const MAX_ALIAS: usize = 15;

fn wrong<T>(text: String) -> Result<T> {
    Err(SkinError(text))
}

fn known<T>(what: Option<T>, kind: &str, name: &str) -> Result<T> {
    what.ok_or_else(|| SkinError(format!("there is no {kind} {name:?}")))
}

fn item(name: &str) -> Result<&'static Item> {
    known(catalog::ITEMS.iter().find(|i| i.slug == name), "item", name)
}

fn kind_id(name: &str) -> Result<u16> {
    let id = match name {
        "idle_walk" => Some(kind::IDLE_WALK),
        "attack" => Some(kind::ATTACK),
        "death" => Some(kind::DEATH),
        "ski" => Some(kind::SKI),
        "ski_attack" => Some(kind::SKI_ATTACK),
        _ => None,
    };
    known(id, "kind", name)
}

fn family(skins: &Skins, name: &str) -> Result<usize> {
    let index = skins.families.iter().position(|f| f.name == name);
    known(index, "family", name)
}

/// The bit of an item that some layer or drawn sheet shows.
fn bit(skins: &Skins, name: &str) -> Result<Items> {
    let id = item(name)?.id;
    let index = skins.items.iter().position(|item| item.id == id);
    Ok(1 << known(index, "layer with", name)?)
}

pub fn gear(file: &files::Gear) -> Result<Skins> {
    let mut skins = Skins {
        items: Vec::new(),
        families: Vec::new(),
        poses: Vec::new(),
        skins: Vec::new(),
    };
    let layers = file.families.values().flat_map(|family| &family.layers);
    for name in layers.flat_map(|layer| &layer.with) {
        let item = item(name)?;
        if !matches!(item.usage, ItemUse::Weapon | ItemUse::Wearable) {
            return wrong(format!("nobody can wear {name:?}"));
        }
        if skins.items.iter().all(|other| other.id != item.id) {
            skins.items.push(item);
        }
    }
    skins.items.sort_by_key(|item| item.id);
    if skins.items.len() > Items::BITS as usize {
        return wrong("there are too many items".into());
    }

    for (name, family) in &file.families {
        let mut layers = Vec::new();
        for layer in &family.layers {
            let mut with = 0;
            for name in &layer.with {
                with |= bit(&skins, name)?;
            }
            if with == 0 {
                return wrong(format!("{} goes with nothing", layer.sheet));
            }
            layers.push(Layer {
                with,
                sheet: layer.sheet.clone(),
                is_swoosh: layer.is_swoosh,
            });
        }
        skins.families.push(Family {
            name: name.clone(),
            crown: family.crown.clone(),
            mount: family.mount.clone(),
            layers,
        });
    }

    for pose in &file.poses {
        let wanted = |name: &str, id: fn(&Item) -> u16| match name {
            "any" => Ok(Wanted::Any),
            "none" => Ok(Wanted::Only(0)),
            name => match id(item(name)?) {
                0 => wrong(format!("a pose asks for {name:?}")),
                id => Ok(Wanted::Only(id)),
            },
        };
        let weapon = |item: &Item| match item.usage {
            ItemUse::Weapon => item.id,
            _ => 0,
        };
        let swoosh = match &pose.swoosh {
            Some(swoosh) => Some((family(&skins, &swoosh.family)?, swoosh.animation)),
            None => None,
        };
        let pose = Pose {
            kind: kind_id(&pose.kind)?,
            mount: wanted(&pose.mount, |item| item.mount)?,
            weapon: wanted(&pose.weapon, weapon)?,
            family: family(&skins, &pose.family)?,
            playback: match pose.playback {
                files::Playback::Loop => Playback::Loop,
                files::Playback::Clamp => Playback::Clamp,
                files::Playback::ReverseClamp => Playback::ReverseClamp,
            },
            walks: pose.walks,
            hides_mount: pose.hides_mount,
            swoosh,
        };
        skins.poses.push(pose);
    }
    Ok(skins)
}

/// Reads the profile in a folder, with the names of all sheets.
pub fn skin(
    skins: &Skins,
    file: files::Profile,
    (folder, sheets): (&str, &[&str]),
) -> Result<Skin> {
    let is_name = |name: &str, max: usize| {
        let is_plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
        (1..=max).contains(&name.len()) && name.bytes().all(is_plain)
    };
    if file.skin == 0 || file.profile == 0 {
        return wrong("0 is no id".into());
    }
    if !is_name(&file.slug, MAX_SLUG) {
        return wrong(format!("{:?} cannot be a slug", file.slug));
    }
    if let Some(alias) = &file.alias
        && (!is_name(alias, MAX_ALIAS) || alias == "default")
    {
        return wrong(format!("{alias:?} cannot be an alias"));
    }
    let kinds = file.kinds.iter().map(|name| kind_id(name));
    let kinds: Vec<_> = kinds.collect::<Result<_>>()?;
    if !kinds.contains(&kind::IDLE_WALK) {
        return wrong("everybody has to stand and walk".into());
    }
    let of_families = |names: BTreeMap<String, String>| {
        let mut all = vec![None; skins.families.len()];
        for (name, sheet) in names {
            all[family(skins, &name)?] = Some(sheet);
        }
        Ok(all)
    };
    let mut bodies: Vec<Option<String>> = of_families(file.bodies)?;
    for (family, body) in skins.families.iter().zip(&mut bodies) {
        let own = format!("skins/{folder}/{}", family.name);
        if sheets.contains(&own.as_str()) {
            if let Some(other) = body {
                return wrong(format!("{own} and {other} are the same body"));
            }
            *body = Some(own);
        }
    }
    let drawn = match file.drawn {
        None => None,
        Some(drawn) => {
            let mut places = Vec::new();
            for place in &drawn.places {
                let digits = place
                    .iter()
                    .map(|(name, digit)| Ok((bit(skins, name)?, *digit)));
                places.push(digits.collect::<Result<_>>()?);
            }
            let names: Vec<Option<String>> = of_families(drawn.families)?;
            for (name, body) in names.iter().zip(&bodies) {
                if let (true, Some(name), Some(body)) = (places.is_empty(), name, body) {
                    return wrong(format!("{name} would hide the body {body}"));
                }
            }
            Some(Drawn { places, names })
        }
    };
    Ok(Skin {
        id: file.skin,
        profile: file.profile,
        slug: file.slug,
        alias: file.alias,
        kinds,
        bodies,
        fit: file.gear.map(|f| fit(skins, f)).transpose()?,
        drawn,
    })
}

fn fit(skins: &Skins, file: files::Fit) -> Result<Fit> {
    let mut adjustments = Vec::new();
    for file in file.adjust {
        let indices = file.families.map(|names| {
            let indices = names.iter().map(|name| family(skins, name));
            indices.collect::<Result<_>>()
        });
        let families = set(indices.transpose()?)?;
        let cells = [&file.mask, &file.covers, &file.fill];
        let has_cells = cells.iter().any(|cells| !cells.is_empty());
        let mut chosen = skins.families.iter().enumerate();
        let vague = chosen.find(|(i, f)| families >> i & 1 != 0 && f.crown.is_none());
        if let (true, Some((_, family))) = (has_cells, vague) {
            let (item, family) = (file.item, &family.name);
            return wrong(format!("{item} has cells, but {family} has no crown"));
        }
        adjustments.push(Adjustment {
            item: bit(skins, &file.item)?,
            families,
            angles: set(file.angles)?,
            frames: set(file.frames)?,
            offset: file.offset,
            mask: file.mask,
            covers: file.covers,
            fill: file.fill,
            hides_body: file.hides_body,
            is_behind: file.is_behind,
        });
    }
    Ok(Fit {
        is_model: file.is_model,
        adjustments,
    })
}

/// The bits of these numbers, or all bits without them.
fn set(numbers: Option<Vec<usize>>) -> Result<u64> {
    let Some(numbers) = numbers else {
        return Ok(u64::MAX);
    };
    match numbers.iter().find(|number| **number >= 64) {
        Some(number) => wrong(format!("{number} is too large")),
        None => Ok(numbers.iter().fold(0, |set, number| set | 1 << number)),
    }
}
