//! Exercise the production source-layer viewer over every cell projection.
//! The resulting screens document the viewed content and do not confer frozen status.
use asciicker_viewer::{
    cli::{CONTRACT_DATA, ContractArgs},
    contract::Contract,
    contract_view::{Options, Viewer},
    data_file, root,
    terminal::Key,
};
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let sprites = PathBuf::from(&args[0]);
    let custom = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    fs::create_dir_all(&out)?;
    let doc: serde_json::Value = serde_json::from_slice(&fs::read(&custom)?)?;
    let mut count = 0;
    for entry in doc["entries"].as_array().ok_or("no entries")? {
        let stem = entry["source_xp_id"].as_str().ok_or("no source")?;
        let mut contract = Contract::read(&data_file(CONTRACT_DATA))?;
        contract.custom = asciicker_viewer::ledger::read_custom(&custom, &sprites)?;
        let sheet = asciicker_viewer::sheet::Sheet::read(&sprites.join(format!("{stem}.xp")))?;
        let atlas = sheet.atlas().ok_or("no animation metadata")?;
        let frames = atlas.animations.iter().sum::<usize>();
        for layer in 0..sheet.layers.len() {
            let options = Options {
                sheet: stem.into(),
                source_key: format!("{stem}-L{layer}"),
                ..Default::default()
            };
            let mut viewer = Viewer::new(contract.clone(), &root(), &sprites, options)?;
            viewer.handle(Key::Char(' '))?;
            for angle in 0..atlas.angles {
                for projection in 0..atlas.projections {
                    for frame in 0..frames {
                        let screen = viewer.screen(160)?;
                        let header = screen.lines().next().ok_or("no viewer header")?;
                        if !header.contains(&format!("angle {angle}"))
                            || !header.contains(&format!("projection {projection}"))
                            || !header.contains(&format!("frame {frame}"))
                        {
                            return Err(format!("viewer navigation mismatch: {header}").into());
                        }
                        fs::write(
                            out.join(format!(
                                "{stem}-L{layer}-a{angle}-p{projection}-f{frame}.txt"
                            )),
                            screen,
                        )?;
                        count += 1;
                        if frame + 1 < frames {
                            viewer.handle(Key::Char('n'))?;
                        }
                    }
                    for _ in 1..frames {
                        viewer.handle(Key::Char('p'))?;
                    }
                    viewer.handle(Key::Char('r'))?;
                }
                viewer.handle(Key::Char('.'))?;
            }
        }
    }
    println!(
        "Viewed {count} native source-layer screens, all angles, frames, layers and projections."
    );
    Ok(())
}
