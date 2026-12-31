use super::*;
use crate::catalog::{item_id, mount_id};

const GEAR_TEXT: &str = r#"{
    "families": {
        "stand": {
            "crown": {"row": 0, "columns": [3]},
            "layers": [
                {"with": ["normal_helmet"], "sheet": "gear/helmet"},
                {"with": ["normal_sword"], "sheet": "gear/sword"}
            ]
        },
        "swing": {
            "layers": [{"with": ["normal_sword"], "sheet": "gear/swing", "is_swoosh": true}]
        },
        "ride": {"mount": {"rear": "wolf"}, "layers": []}
    },
    "poses": [
        {"kind": "idle_walk", "mount": "none", "weapon": "any", "family": "stand", "playback": "loop", "walks": true},
        {"kind": "idle_walk", "mount": "wolf_mountable", "weapon": "none", "family": "ride", "playback": "loop"},
        {"kind": "attack", "mount": "none", "weapon": "none", "family": "stand", "playback": "clamp"},
        {"kind": "death", "mount": "any", "weapon": "any", "family": "stand", "playback": "reverse_clamp"}
    ]
}"#;

const PROFILE: &str = r#"{
    "skin": 7, "profile": 70, "slug": "somebody", "alias": "some",
    "kinds": ["idle_walk", "attack", "death"],
    "bodies": {"stand": "body"},
    "gear": {"adjust": [{"item": "normal_helmet", "families": ["stand"], "mask": [[0, 1]]}]}
}"#;

const SHEET_NAMES: &[&str] = &["body", "gear/helmet", "gear/swing", "gear/sword", "wolf"];

fn read(gear: &str, profile: &str, sheets: &[&str]) -> Result<Skins> {
    Skins::read(gear, &[("some", profile)], sheets)
}

/// Why the files are refused if `from` in one of them is `to`.
fn refusal(from: &str, to: &str) -> String {
    assert!(GEAR_TEXT.contains(from) || PROFILE.contains(from), "{from}");
    let [gear, profile] = [GEAR_TEXT, PROFILE].map(|text| text.replacen(from, to, 1));
    read(&gear, &profile, SHEET_NAMES).unwrap_err().to_string()
}

fn wearing(skin: &Skin, items: &[u16], mount: u16) -> Appearance {
    let mut look = Appearance::default();
    look.apply_profile(skin);
    for &item in items {
        look.wear(Entry::worn(catalog::item(item).unwrap()));
    }
    look.set_mount(mount);
    look
}

#[test]
fn wrong_files_are_refused() {
    read(GEAR_TEXT, PROFILE, SHEET_NAMES).unwrap();
    for (from, to, reason) in [
        (r#""alias""#, r#""alas""#, "unknown field `alas`"),
        (r#""walks""#, r#""runs""#, "unknown field `runs`"),
        (r#""skin": 7"#, r#""skin": 0"#, "0 is no id"),
        (r#""some","#, r#""default","#, "cannot be an alias"),
        (
            r#""stand": "body""#,
            r#""stand": "bodies""#,
            "the sheet bodies is missing",
        ),
        (
            r#""stand": "body""#,
            r#""sit": "body""#,
            "no family \"sit\"",
        ),
        (
            r#""stand": "body""#,
            r#""ride": "body""#,
            "has no body for kind 600",
        ),
        (
            "gear/sword",
            "gear/spear",
            "the sheet gear/spear is missing",
        ),
        (
            "gear/sword",
            "gear/helmet",
            "nothing uses the sheet gear/sword",
        ),
        (
            r#"["normal_sword"]"#,
            r#"["normal_spear"]"#,
            "no item \"normal_spear\"",
        ),
        (r#"["normal_sword"]"#, "[]", "goes with nothing"),
        (
            r#"["normal_sword"]"#,
            r#"["legacy_yy_block"]"#,
            "nobody can wear",
        ),
        (
            r#""ride", "playback""#,
            r#""run", "playback""#,
            "no family \"run\"",
        ),
        (
            r#"["stand"], "mask""#,
            r#"["swing"], "mask""#,
            "swing has no crown",
        ),
        (
            r#""mask": [[0, 1]]"#,
            r#""angles": [64]"#,
            "64 is too large",
        ),
    ] {
        let refusal = refusal(from, to);
        assert!(
            refusal.contains(reason),
            "{refusal:?} instead of {reason:?}"
        );
    }
    let twice = [("a", PROFILE), ("b", PROFILE)];
    let error = Skins::read(GEAR_TEXT, &twice, SHEET_NAMES).unwrap_err();
    assert!(error.to_string().contains("share an id"), "{error}");
}

#[test]
fn a_new_body_is_used_as_soon_as_its_file_is_there() {
    let skins = read(GEAR_TEXT, PROFILE, SHEET_NAMES).unwrap();
    let skin = skins.requested("some");
    assert!(!skins.is_complete(&wearing(skin, &[], mount_id::WOLF)));

    let mut sheets = SHEET_NAMES.to_vec();
    sheets.push("skins/some/ride");
    let skins = read(GEAR_TEXT, PROFILE, &sheets).unwrap();
    let skin = skins.requested("some");
    assert!(skins.is_complete(&wearing(skin, &[], mount_id::WOLF)));

    // A second one, and one that nobody knows.
    sheets.push("skins/some/stand");
    let error = read(GEAR_TEXT, PROFILE, &sheets).unwrap_err();
    assert!(error.to_string().contains("are the same body"), "{error}");
    sheets.pop();
    sheets.push("skins/some/rides");
    let error = read(GEAR_TEXT, PROFILE, &sheets).unwrap_err();
    assert!(error.to_string().contains("nothing uses"), "{error}");
}

#[test]
fn gear_needs_a_picture_of_everything_that_is_done_with_it() {
    let skins = read(GEAR_TEXT, PROFILE, SHEET_NAMES).unwrap();
    let skin = skins.requested("");
    assert!(skins.is_complete(&wearing(skin, &[item_id::HELMET], 0)));
    // There is no pose for the swing, and no layer for a shield.
    assert!(!skins.is_complete(&wearing(skin, &[item_id::SWORD], 0)));
    assert!(!skins.is_complete(&wearing(skin, &[item_id::SHIELD], 0)));
    let without = PROFILE.replace("\"gear\"", "\"drawn\"");
    let start = without.find(",\n    \"drawn\"").unwrap();
    let without = format!("{}}}", &without[..start]);
    let skins = read(GEAR_TEXT, &without, SHEET_NAMES).unwrap();
    assert!(!skins.is_complete(&wearing(skins.requested(""), &[item_id::HELMET], 0)));
}

#[test]
fn skins_are_found_by_name_and_step_in_a_circle() {
    let skins = Skins::built_in();
    assert_eq!(skins.requested("WITCH").profile, 205);
    for name in ["", "default", "gromit", "wallace "] {
        assert_eq!(skins.requested(name).profile, 200, "{name:?}");
    }
    let mut seen = vec![200];
    while seen.len() < 6 {
        seen.push(skins.after(*seen.last().unwrap()).profile);
    }
    assert_eq!(seen, [200, 201, 203, 204, 205, 206]);
    let choices = skins.choices().map(|(_, skin)| skin.profile);
    assert_eq!(choices.collect::<Vec<_>>(), seen);
    for last in [202, 206] {
        assert_eq!(skins.after(last).profile, 200);
    }
}

/// Which gear and mounts the skins of the game can use.
#[test]
fn skins_use_what_they_have_bodies_for() {
    use item_id::*;
    let skins = Skins::built_in();
    let all = [ARMOUR, HELMET, SHIELD];
    for skin in &skins.skins {
        let has = |family: &str| {
            let index = skins.families.iter().position(|f| f.name == family);
            skin.fit.is_some() && skin.bodies[index.unwrap()].is_some()
        };
        for (weapon, mount, bodies) in [
            (CROSSBOW, 0, &["stand", "death"][..]),
            (SWORD, 0, &["stand", "death", "attack"]),
            (CROSSBOW, mount_id::WOLF, &["wolf-rider", "death"]),
            (
                SWORD,
                mount_id::WOLF,
                &["wolf-rider", "wolf-attack-rider", "death"],
            ),
            (CROSSBOW, mount_id::BEE, &["bee-rider", "death"]),
            (SWORD, mount_id::BEE, &["bee-rider", "death"]),
        ] {
            let look = wearing(skin, &[all.as_slice(), &[weapon]].concat(), mount);
            let expected = bodies.iter().all(|family| has(family));
            assert_eq!(
                skins.is_complete(&look),
                expected,
                "{} {weapon} {mount}",
                skin.slug
            );
        }
    }
    let gromit = skins.profile(202).unwrap();
    assert!(!skins.is_complete(&wearing(gromit, &[HELMET], 0)));
    for name in ["adventurer", "wallace", "grandma", "dracula", "witch"] {
        let look = wearing(skins.requested(name), &[SWORD, HELMET], mount_id::WOLF);
        assert!(skins.is_complete(&look), "{name}");
    }
}

#[test]
fn gear_picks_the_sheet() {
    let skins = Skins::built_in();
    let name = |look: &Appearance, kind| skins.look(look, kind).unwrap().sheet.name();
    let gear = [item_id::ARMOUR, item_id::SWORD];
    let mut look = wearing(skins.requested("adventurer"), &gear, 0);
    assert_eq!(name(&look, kind::IDLE_WALK), "player-1001");
    assert_eq!(name(&look, kind::ATTACK), "attack-1001");
    assert_eq!(name(&look, kind::DEATH), "plydie-1001");
    look.set_mount(mount_id::BEE);
    let attack = skins.look(&look, kind::ATTACK).unwrap();
    assert_eq!(attack.playback, Playback::Loop);
    assert_eq!(attack.sheet.name(), "bigbee-1001+swoosh");
    let swoosh = attack.sheet.recipe().swoosh;
    let drawn = Swoosh {
        sheet: "attack-1001".into(),
        is_drawn: true,
        animation: 1,
    };
    assert_eq!(swoosh, Some(drawn));
    // A slot nobody has drawn yet.
    look.wear(Entry {
        slot: 200,
        ..Entry::default()
    });
    assert!(skins.look(&look, kind::IDLE_WALK).is_none());

    let look = wearing(skins.requested("witch"), &gear, 0);
    let sheet = "witch_player:attack+normal_sword+normal_armour";
    assert_eq!(name(&look, kind::ATTACK), sheet);
    let bare = wearing(skins.requested("witch"), &[], 0);
    assert_eq!(name(&bare, kind::ATTACK), "2026-10-08-witch-body");
}
