//! Cross-check real C++ publication keys against the Rust appearance compiler.
use asciicker_sim::{
    appearance::{Appearance, Entry},
    catalog::{self, slot},
    skins::Skins,
};
use std::{env, fs};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = env::args()
        .nth(1)
        .ok_or("requires the actual C++ reachability dump")?;
    let doc: serde_json::Value = serde_json::from_slice(&fs::read(file)?)?;
    let rows = doc["reachable_keys"]
        .as_array()
        .ok_or("no publication keys")?;
    let skins = Skins::built_in();
    let mut missing = Vec::new();
    for row in rows {
        let key = &row["key"];
        let get = |name: &str| key[name].as_u64().unwrap_or(0) as u16;
        let skin = get("skin_id");
        let mut a = Appearance {
            skin,
            mount: get("mount_id"),
            rig: get("rig_id"),
            variation: get("variation_id"),
            ..Default::default()
        };
        for (field, slot) in [
            ("head_item_id", slot::HEAD),
            ("chest_item_id", slot::ARMOR),
            ("weapon_item_id", slot::WEAPON),
            ("shield_item_id", slot::SHIELD),
        ] {
            let id = get(field);
            if id != 0 {
                let item = catalog::item(id).ok_or("unknown item")?;
                assert_eq!(item.slot, slot);
                a.wear(Entry::worn(item));
            }
        }
        if skins.look(&a, get("presentation_kind_id")).is_none() {
            missing.push(key.clone());
        }
    }
    for key in missing.iter().take(20) {
        eprintln!("MISSING {key}");
    }
    if !missing.is_empty() {
        return Err(format!(
            "{} of {} published keys lack a source recipe",
            missing.len(),
            rows.len()
        )
        .into());
    }
    println!(
        "All {} keys from the actual C++ server have a native Rust source recipe.",
        rows.len()
    );
    Ok(())
}
