//! Export source recipes and native compiler results for cross-language parity.
//! Required keys are supplied by the C++ server, independently of authored art.
use asciicker_engine::{
    actors::compose::{Canvas, Piece},
    asset_loader::xp_sprite::{XpSprite, parse_xp},
    render::sprite_atlas::SpriteAtlas,
};
use asciicker_sim::{
    appearance::{Appearance, Entry},
    catalog::{self, slot},
    skins::{Role, Skins},
};
use serde_json::{Value, json};
use std::{collections::HashMap, env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let input: Value = serde_json::from_slice(&fs::read(&args[0])?)?;
    let out = PathBuf::from(&args[1]);
    fs::create_dir_all(&out)?;
    let sprites = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/sprites");
    let skins = Skins::built_in();
    let mut source = HashMap::<String, XpSprite>::new();
    let mut results = Vec::new();
    let mut recipes = HashMap::<String, Value>::new();
    for row in input["reachable_keys"]
        .as_array()
        .ok_or("missing runtime keys")?
    {
        let key = &row["key"];
        let get = |s: &str| key[s].as_u64().unwrap_or(0) as u16;
        let mut a = Appearance {
            skin: get("skin_id"),
            mount: get("mount_id"),
            rig: get("rig_id"),
            variation: get("variation_id"),
            ..Default::default()
        };
        for (f, s) in [
            ("head_item_id", slot::HEAD),
            ("chest_item_id", slot::ARMOR),
            ("weapon_item_id", slot::WEAPON),
            ("shield_item_id", slot::SHIELD),
        ] {
            let id = get(f);
            if id != 0 {
                let i = catalog::item(id).ok_or("unknown item")?;
                assert_eq!(i.slot, s);
                a.wear(Entry::worn(i));
            }
        }
        let look = skins
            .look(&a, get("presentation_kind_id"))
            .ok_or_else(|| format!("no authored source for {key}"))?;
        let name = look.sheet.name();
        if !recipes.contains_key(&name) {
            let layers = look.sheet.layers();
            let mut pieces = HashMap::new();
            let mut parts = Vec::new();
            for part in &layers.parts {
                if !source.contains_key(part.sheet) {
                    source.insert(
                        part.sheet.into(),
                        parse_xp(&fs::read(sprites.join(format!("{}.xp", part.sheet)))?)?,
                    );
                }
                pieces.insert(
                    part.sheet.into(),
                    Piece::read(&source[part.sheet], part.role)?,
                );
                let (role, single, animation) = match part.role {
                    Role::Body => ("body", false, None),
                    Role::Mount { animation } => ("mount", false, animation),
                    Role::Gear { is_single } => ("gear", is_single, None),
                    Role::Swoosh => ("swoosh", true, None),
                };
                let changes:Vec<_>=part.adjustments.iter().map(|r|{let frames:Vec<_>=(0..64).filter(|f|(0..8).any(|a|r.fits(a,*f))).collect();let angles:Vec<_>=(0..8).filter(|a|(0..64).any(|f|r.fits(*a,f))).collect();json!({"angles":angles,"frames":frames,"offset":r.offset,"mask":r.mask,"covers":r.covers,"fill":r.fill,"hides_body":r.hides_body,"is_behind":r.is_behind})}).collect();
                parts.push(json!({"source":part.sheet,"role":role,"single":single,"animation":animation,"adjustments":changes}));
            }
            let canvas = Canvas::compose(&layers, &pieces).map_err(|e| format!("{name}: {e}"))?;
            let mut atlas = canvas.atlas();
            let swoosh = look.sheet.recipe().swoosh;
            if let Some(s) = &swoosh {
                if !source.contains_key(&s.sheet) {
                    source.insert(
                        s.sheet.clone(),
                        parse_xp(&fs::read(sprites.join(format!("{}.xp", s.sheet)))?)?,
                    );
                }
                atlas = SpriteAtlas::with_swoosh(
                    &atlas,
                    s.animation,
                    &SpriteAtlas::swoosh(&source[&s.sheet], s.is_drawn)?,
                );
            }
            let crown = layers
                .crown
                .map(|c| json!({"row":c.row,"columns":c.columns}));
            let recipe = json!({"name":name,"model":layers.is_model,"crown":crown,"parts":parts,"swoosh":swoosh.map(|s|json!({"source":s.sheet,"animation":s.animation,"drawn":s.is_drawn})),"width":atlas.frame_size[0],"height":atlas.frame_size[1],"angles":atlas.angles,"projections":if atlas.has_reflection {2}else{1},"animations":atlas.anims,"anchors":atlas.anchors});
            let cells: Vec<_> = atlas
                .frames
                .iter()
                .flatten()
                .map(|c| {
                    [
                        u32::from(c.gl),
                        u32::from(c.fg),
                        u32::from(c.bk),
                        u32::from(c.spare),
                    ]
                })
                .collect();
            let mut file = flate2::write::GzEncoder::new(
                fs::File::create(out.join(format!("{}.json.gz", recipes.len())))?,
                flate2::Compression::fast(),
            );
            serde_json::to_writer(&mut file, &json!({"recipe":recipe,"cells":cells}))?;
            file.finish()?;
            let mut recipe = recipe;
            recipe["native_result_index"] = json!(recipes.len());
            recipes.insert(name.clone(), recipe);
        }
        results.push(json!({"key":key,"recipe":name,"playback":format!("{:?}",look.playback),"walks":look.animation(asciicker_sim::appearance::Locomotion::Moving)==1}));
    }
    fs::write(
        out.join("recipes.json"),
        serde_json::to_vec(
            &json!({"schema":"actor_visual_native_recipes/v1","keys":results,"recipes":recipes}),
        )?,
    )?;
    println!(
        "Exported {} independently required keys, {} source recipes.",
        results.len(),
        recipes.len()
    );
    Ok(())
}
