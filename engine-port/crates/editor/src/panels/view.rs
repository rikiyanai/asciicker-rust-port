//! The tab for the file, the window, the camera, the light and the weather.

use asciicker_sim::skins::Skins;

use super::dialog::Purpose;
use crate::remote::write_out;
use crate::view::{ZOOM_RANGE, extent};
use crate::widgets::Ui;
use crate::window::Request;
use crate::workbench::{Confirmed, WindowMode, Workbench};

const WEATHER: [&str; 4] = ["CLEAR", "LIGHT_SNOW", "HEAVY_SNOW", "BLIZZARD"];

impl Workbench {
    pub(crate) fn view_tab(&mut self, ui: &mut Ui) {
        let name = self
            .editor
            .path
            .as_deref()
            .and_then(|path| path.file_name());
        let name = name.map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| "Unsaved / in-memory".into());
        ui.label(&format!("Map: {name}"));
        let [w, h] = ui.input.pixels();
        ui.label(&format!("Window: {w}x{h}"));
        self.actions(ui);
        ui.separator();
        if ui.header("View Control", true) {
            self.view_control(ui);
        }
        if ui.header("Stats", true) {
            self.stats(ui);
        }
        if ui.header("Light Control", true) {
            let light = &mut self.editor.light;
            ui.slider("NOON PITCH", &mut light.pitch, 0.0..=90.0, 1);
            ui.slider("NOON YAW", &mut light.yaw, -180.0..=180.0, 1);
            ui.slider("LIGHT TIME", &mut light.time, 0.0..=24.0, 2);
            ui.slider("AMBIENCE", &mut light.ambience, 0.0..=1.0, 2);
        }
        if ui.header("Weather", false) {
            let mut state = self.editor.weather.clamp(0, 3) as usize;
            if ui.combo("Weather State", &mut state, &WEATHER) {
                self.editor.weather = state as i32;
            }
            ui.label(&format!("Intensity: {:.2}", self.stats.intensity));
            ui.label(&format!("Particles: {}", self.stats.particles));
            let snow_line = 10_000.0 - 9_000.0 * self.stats.intensity;
            ui.label(&format!("Snow Line: {snow_line:.1}"));
        }
    }

    fn actions(&mut self, ui: &mut Ui) {
        let palettize = !ui.input.shift;
        let name = if palettize {
            "PALETTIZE"
        } else {
            "DEPALETTIZE"
        };
        if ui.pick(name, self.display.palettized).clicked {
            self.display.palettized = palettize;
        }
        ui.same_line();
        if ui.button("CAST SHADOWS") {
            let question = "Cast shadows on entire map? This may take a while on large maps.";
            self.ask(question, Confirmed::CastShadows);
        }
        if self.dialog.is_some() {
            if ui.button("Cancel") {
                self.close_dialog();
            }
        } else {
            let names = ["SAVE AS", "LOAD", "MERGE", "NEW", "TERM++", "TERM++ SKIN"];
            match ui.choices(&names, None) {
                Some(0) => self.open_dialog(Purpose::Save),
                Some(1) => self.open_dialog(Purpose::Load),
                Some(2) => self.open_dialog(Purpose::Merge),
                Some(3) => self.ask("Delete entire map and start new?", Confirmed::New),
                Some(4) => self.requests.push(Request::Play),
                Some(_) => {
                    self.editor.skin = Skins::built_in().after(self.editor.skin).profile;
                }
                None => {}
            }
        }
        let modes = [
            WindowMode::Full,
            WindowMode::Normal,
            WindowMode::Pure,
            WindowMode::Keep,
        ];
        let names = ["FULL", "NORM", "PURE", "KEEP", "COVERAGE"];
        match ui.choices(&names, None) {
            Some(4) => write_out(&self.fonts.tables()),
            Some(mode) => self.window_mode = Some(modes[mode]),
            None => {}
        }
    }

    fn view_control(&mut self, ui: &mut Ui) {
        let editor = &mut self.editor;
        let view = &mut editor.view;
        let pitch = ui.slider("VIEW PITCH", &mut view.pitch, 1.0..=90.0, 1);
        ui.tooltip(&pitch, || {
            "Camera vertical angle (1-90 deg). Hold Right Mouse Button to rotate.".into()
        });
        ui.slider("VIEW YAW", &mut view.yaw, -180.0..=180.0, 1);
        ui.slider("ZOOM", &mut view.zoom, ZOOM_RANGE, 2);
        let size = ui.input.pixels();
        let [w, h] = size.map(|size| (size / view.zoom).round());
        ui.label(&format!("{w}x{h}"));
        ui.slider("GRID", &mut editor.grid, 0.0..=1.0, 2);
        let [x, y, z] = view.pos;
        ui.label(&format!("Pos: {x:.0}, {y:.0}, {z:.0}"));
        if let Some(projection) = &editor.projection {
            let [lat, lon] = projection.on_earth(x.into(), y.into());
            ui.label(&format!("Lat/Lon: {lat:.7}, {lon:.7}"));
        }
        if ui.button("FOCUS VIEW") {
            self.focus_view(size);
        }
        ui.same_line();
        ui.checkbox("Markers", &mut self.tools.markers);
    }

    /// Show the whole map, seen as before.
    fn focus_view(&mut self, size: [f32; 2]) {
        let editor = &mut self.editor;
        let Some([x0, y0, x1, y1]) = extent(&editor.document) else {
            return;
        };
        let middle = [(x0 + x1) * 0.5, (y0 + y1) * 0.5];
        editor.view.pos[..2].copy_from_slice(&middle);
        let terrain = &editor.document.terrain;
        let height = terrain.height_at_world(middle[0].into(), middle[1].into());
        if let Some(height) = height {
            editor.view.pos[2] = height as f32;
            editor.set_probe_below(height as i32);
        }
        let zoom = size[0].min(size[1]) / (x1 - x0).max(y1 - y0);
        editor.view.set_zoom(zoom);
    }

    fn stats(&self, ui: &mut Ui) {
        let document = &self.editor.document;
        let stats = &self.stats;
        ui.label(&format!(
            "PATCHES: {} of {}",
            stats.patches,
            document.terrain.len()
        ));
        ui.label(&format!("MESHES: {}", stats.meshes));
        ui.label(&format!(
            "RENDER TIME: {} us",
            stats.render_time.as_micros()
        ));
        let bytes = document.terrain.len() * size_of::<asciicker_sim::a3d::TerrainPatch>();
        ui.label(&format!("{bytes} BYTES"));
    }
}
