//! The older scripts of `--test-script`, with commands of their own.

use std::path::Path;

use asciicker_sim::a3d::Instance;

use crate::bake::Bake;
use crate::math::{HEIGHT_SCALE, IDENTITY};
use crate::placing;
use crate::scan::Scan;
use crate::session::Editor;

impl Editor {
    /// Run a script and tell `log` what it does.
    pub fn run_test_script(&mut self, script: &str, mut log: impl FnMut(String)) {
        for line in script.lines().filter(|line| !line.starts_with('#')) {
            let mut args = Scan::new(line);
            match args.word().unwrap_or_default() {
                "SET_TERRAIN_HEIGHT" => {
                    let height = args.int().unwrap_or(0);
                    log(format!("Setting terrain height to {height}"));
                    self.set_all_heights(height.clamp(0, 0xffff) as u16);
                }
                "PLACE_MESH" => {
                    let (Some(file), Some(at)) = (args.word(), args.floats()) else {
                        continue;
                    };
                    let [x, y, z]: [f32; 3] = at;
                    log(format!("Placing mesh {file} at {x:.1} {y:.1} {z:.1}"));
                    if let Err(error) = self.place_test_mesh(file, at) {
                        log(error);
                    }
                }
                "BAKE_MESH_TO_TERRAIN" => {
                    log("Baking meshes to terrain...".into());
                    self.document.bake(&Bake::default());
                }
                "EXPORT_TERRAIN_DATA" => {
                    let file = args.word().unwrap_or_default();
                    log(format!("Exporting terrain data to {file}"));
                    let terrain = &self.document.terrain;
                    let visuals = terrain.ids().into_iter().flat_map(|id| {
                        let visual = terrain.patch(id).visual.into_iter().flatten();
                        visual.flat_map(u16::to_le_bytes)
                    });
                    write(file, visuals.collect(), &mut log);
                }
                "EXPORT_HEIGHT_SAMPLES" => {
                    let file = args.word().unwrap_or_default();
                    log(format!("Exporting height samples to {file}"));
                    let terrain = &self.document.terrain;
                    let heights = terrain.ids().into_iter().flat_map(|id| {
                        let heights = terrain.patch(id).height.into_iter().flatten();
                        heights.flat_map(|height| format!("{height},").into_bytes())
                    });
                    write(file, heights.collect(), &mut log);
                }
                _ => {}
            }
        }
    }

    fn place_test_mesh(&mut self, file: &str, at: [f32; 3]) -> Result<(), String> {
        let failed = || format!("Error loading mesh {file}");
        let name = Path::new(file).file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(failed)?;
        self.document.library.mesh(name).ok_or_else(failed)?;
        let mut tm = IDENTITY;
        tm[10] = HEIGHT_SCALE.into();
        tm[12..15].copy_from_slice(&at.map(f64::from));
        let instance: Instance = placing::mesh(name, "TestMesh", tm, 0);
        self.place(instance);
        Ok(())
    }
}

fn write(file: &str, data: Vec<u8>, log: &mut impl FnMut(String)) {
    if let Err(error) = std::fs::write(file, data) {
        log(format!("Error writing {file}: {error}"));
    }
}
