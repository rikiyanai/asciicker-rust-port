//! The tabs that list sprites, instances and skins, and the one about a cell.

use asciicker_sim::a3d::Instance;

use crate::remote::write_out;
use crate::tools::Probe;
use crate::widgets::{TEXT, Ui};
use crate::workbench::{Subject, Workbench};
use crate::world::{self, HitFilter, InstId};

/// What is shown of an instance.
fn name_of(data: &Instance) -> &str {
    match data {
        Instance::Mesh { mesh_id, .. } => mesh_id,
        Instance::Sprite { sprite_name, .. } => sprite_name,
        Instance::Item { .. } => "(item)",
    }
}

impl Workbench {
    pub(crate) fn sprite_tab(&mut self, ui: &mut Ui) {
        ui.text_field("filter", &mut self.sprite_filter, ui.room() - 8);
        ui.same_line();
        ui.label("Search");
        let filter = self.sprite_filter.to_lowercase();
        let mut names = self.editor.sprite_names();
        names.retain(|name| name.to_lowercase().contains(&filter));
        let current = self.editor.sprite.clone();
        let index = names.iter().position(|name| Some(name) == current.as_ref());
        let step = ui.arrows("sprites");
        ui.same_line();
        ui.label(&format!(
            "[{}/{}]",
            index.map_or(0, |index| index + 1),
            names.len()
        ));
        let mut chosen = match (index, step) {
            (_, 0) => None,
            (None, _) => names.first(),
            (Some(index), step) => names.get(index.saturating_add_signed(step as isize)),
        };
        ui.list("sprites", 12, |ui| {
            for (i, name) in names.iter().enumerate() {
                if ui.row(name, name, TEXT, index == Some(i)).clicked {
                    chosen = Some(name);
                }
            }
        });
        if let Some(name) = chosen {
            self.editor.set_sprite(Some(name.clone()));
        }
        self.sprite_picture(ui);
    }

    pub(crate) fn sprite_picture(&mut self, ui: &mut Ui) {
        let Some(name) = self.editor.sprite.clone() else {
            return;
        };
        ui.label(&name);
        let placing = self.editor.sprite_placing.get(&name);
        let (anim, frame, yaw) = placing.map_or((0, 0, 0.0), |p| (p.anim, p.frame, p.yaw));
        let subject = Subject::Sprite {
            name,
            anim,
            frame,
            yaw,
        };
        self.show(ui, subject, [ui.room(), 20]);
    }

    pub(crate) fn instance_tab(&mut self, ui: &mut Ui) {
        let editor = &mut self.editor;
        let world = &editor.document.content.world;
        let listed = world.listed_order();
        ui.label(&format!("{} instances", listed.len()));
        let mut clicked: Option<InstId> = None;
        ui.list("instances", ui.rows_left(), |ui| {
            // Only the visible lines are worth drawing on maps with many things.
            ui.rows(listed.len(), |ui, i| {
                let id = listed[i];
                let data = world.get(id);
                let [x, y, z] = world::position(data);
                let text = format!("[{i}] {} ({x:.0}, {y:.0}, {z:.0})", name_of(data));
                if ui
                    .row(i, &text, TEXT, editor.selection.contains(&id))
                    .clicked
                {
                    clicked = Some(id);
                }
            });
        });
        let Some(id) = clicked else {
            return;
        };
        let place = |id| listed.iter().position(|&other| other == id);
        if ui.input.shift
            && let Some(from) = self.listed.and_then(place)
            && let Some(to) = place(id)
        {
            let range = from.min(to)..=from.max(to);
            editor.selection.extend(&listed[range]);
        } else if ui.input.ctrl {
            if !editor.selection.remove(&id) {
                editor.selection.insert(id);
            }
        } else {
            editor.deselect();
            editor.selection.insert(id);
        }
        editor.picked = Some(id).filter(|id| editor.selection.contains(id));
        self.listed = Some(id);
    }

    pub(crate) fn skin_tab(&mut self, ui: &mut Ui) {
        let name = |profile| {
            let skin = self.skins.iter().find(|(_, other)| *other == profile);
            skin.map_or("(missing)", |(alias, _)| alias)
        };
        ui.label(&format!("Active skin: {}", name(self.editor.skin)));
        ui.label(&format!("Available: {} skin families", self.skins.len()));
        let names: Vec<&str> = self.skins.iter().map(|(alias, _)| *alias).collect();
        let skins = self.skins.iter();
        let active = skins
            .clone()
            .position(|(_, profile)| *profile == self.editor.skin);
        if let Some(chosen) = ui.choices(&names, active) {
            self.editor.skin = self.skins[chosen].1;
        }
        self.show(ui, Subject::Skin(self.editor.skin), [ui.room(), 24]);
    }

    pub(crate) fn info_tab(&mut self, ui: &mut Ui) {
        let editor = &self.editor;
        let [x, y, z] = editor.view.pos;
        ui.label(&format!("Camera: {x:.1}, {y:.1}, {z:.1}"));
        ui.label(&format!(
            "Yaw {:.1}  Pitch {:.1}  Zoom {:.2}",
            editor.view.yaw, editor.view.pitch, editor.view.zoom
        ));
        ui.label(&format!("Probe Z: {}", editor.probe_height));
        ui.separator();
        ui.label("Terrain Probe");
        if let Some(probe) = &self.tools.probe {
            self.show_probe(ui, probe);
        } else {
            ui.dim("Shift + right click on the terrain to look at a cell.");
        }
        ui.separator();
        ui.label("Shading Quick Guide");
        ui.dim("mat_id: which of the 256 materials a cell has.");
        ui.dim("elev: uses the ramp for raised cells.");
        ui.dim("shade: 0 (dark) to 15 (bright), from the light on the slope.");
        ui.dim("A material has a glyph and two colors for each shade and ramp.");
    }

    fn show_probe(&self, ui: &mut Ui, probe: &Probe) {
        let [x, y, z] = probe.at;
        ui.label(&format!("World: {x:.1}, {y:.1}, {z:.1}"));
        if let Some([lat, lon]) = probe.on_earth {
            ui.label(&format!("Lat/Lon: {lat:.7}, {lon:.7}"));
        }
        let ([px, py], [u, v]) = (probe.patch, probe.cell);
        ui.label(&format!("Patch: {px}, {py}  Cell: {u}, {v}"));
        ui.label(&format!("Height: {}", probe.height));
        ui.label(&format!(
            "mat_id: {}  elev: {}  shade: {}",
            probe.material,
            u8::from(probe.elevated),
            Probe::SHADE
        ));
        let look = &probe.look;
        for (name, color) in [("bg", look.bg), ("fg", look.fg)] {
            ui.swatch(color);
            ui.same_line();
            let [r, g, b] = color;
            ui.label(&format!(
                "{name} ({r},{g},{b}) -> xt{}",
                Probe::xterm(color)
            ));
        }
        ui.glyphs("probe", &[(look.gl.into(), look.fg, look.bg); 3], false);
        ui.same_line();
        ui.label(&format!("glyph 0x{:02X}", look.gl));
        if ui.button("Debug Probe") {
            self.debug_probe(ui, probe);
        }
    }

    /// Tell what is over the cell.
    fn debug_probe(&self, ui: &Ui, probe: &Probe) {
        let editor = &self.editor;
        let size = ui.input.pixels();
        let ray = editor
            .view
            .project(size, probe.at)
            .and_then(|at| editor.view.ray(size, at));
        let Some(mut ray) = ray else {
            return;
        };
        let document = &editor.document;
        let hit = document
            .world
            .hit(&mut ray, HitFilter::default(), &document.library);
        let name = hit.map_or("None", |id| name_of(document.world.get(id)));
        let ([x, y, z], [nx, ny, nz], [r, g, b]) = (ray.hit, ray.normal, ray.color);
        write_out(&format!(
            "{probe}\n[DebugProbe] Hit: {name} at ({x:.2}, {y:.2}, {z:.2}) \
             Normal=({nx:.2}, {ny:.2}, {nz:.2}) Color=({r}, {g}, {b})\n"
        ));
    }
}
