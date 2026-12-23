//! The tools: what is put on the map and how the terrain changes.

use asciicker_sim::map_data::EnemyGenerator;

use crate::automatic::Rule;
use crate::bake::Bake;
use crate::brush::Shape;
use crate::placing::{self, ITEMS};
use crate::tools::Mode;
use crate::widgets::{NOTICE, TEXT, Ui, WARNING};
use crate::workbench::{Confirmed, Subject, Workbench};
use crate::world;

const TABS: [(&str, Mode); 7] = [
    ("SCULPT", Mode::Sculpt),
    ("MAT-id", Mode::Material),
    ("MAT-elev", Mode::Elevation),
    ("SPRITE", Mode::Sprite),
    ("ITEM", Mode::Item),
    ("ENEMY", Mode::Enemy),
    ("STORY", Mode::Story),
];

/// A choice of cells by their slope or their height.
#[derive(Debug, Clone, Copy)]
struct AutoRule {
    by_height: usize,
    slope: f32,
    heights: [i32; 2],
    overwrite: bool,
}

impl AutoRule {
    fn new(heights: [i32; 2]) -> Self {
        Self {
            by_height: 0,
            slope: 64.0,
            heights,
            overwrite: true,
        }
    }

    fn rule(&self) -> Rule {
        if self.by_height == 0 {
            Rule::Steeper(self.slope.into())
        } else {
            Rule::Height(self.heights[0].into(), self.heights[1].into())
        }
    }
}

#[derive(Debug)]
pub struct PlacePanel {
    /// Meshes are placed until this is ended, whatever tab is open.
    pub placing_meshes: bool,
    bake: Bake,
    /// Place in `TABS`.
    tab: usize,
    elevate: AutoRule,
    texture: AutoRule,
    texture_material: i32,
    story_id: String,
}

impl Default for PlacePanel {
    fn default() -> Self {
        Self {
            placing_meshes: false,
            bake: Bake::default(),
            tab: 0,
            elevate: AutoRule::new([0xA000, 0xffff]),
            texture: AutoRule::new([0, 0xA000]),
            texture_material: 1,
            story_id: "-1".into(),
        }
    }
}

impl Workbench {
    pub(crate) fn mesh_section(&mut self, ui: &mut Ui) {
        if !ui.header("Mesh", true) {
            return;
        }
        let names = self.editor.mesh_names();
        let current = self.editor.mesh.as_ref();
        let index = names.iter().position(|name| Some(name) == current);
        let step = ui.arrows("meshes");
        ui.same_line();
        let shown = index.map_or("", |index| names[index].as_str());
        let number = index.map_or(0, |index| index + 1);
        ui.label(&format!("[{number}/{}] {shown}", names.len()));
        if names.is_empty() {
            ui.colored(WARNING, "No meshes loaded");
        } else if step != 0 {
            let next = index.unwrap_or(0).saturating_add_signed(step as isize);
            self.editor.mesh = Some(names[next.min(names.len() - 1)].clone());
        }
        let mut index = index.unwrap_or(0);
        let list: Vec<&str> = names.iter().map(String::as_str).collect();
        if ui.combo("meshes##list", &mut index, &list) {
            self.editor.mesh = Some(names[index].clone());
        }
        if let Some(name) = self.editor.mesh.clone() {
            self.show(ui, Subject::Mesh(name), [ui.room(), 14]);
        }
        ui.dim(
            "Click terrain to place, Shift+click to select, Ctrl+click to delete. \
             Shift+drag selects an area.",
        );
        ui.dim("Arrow keys nudge the selected instance. Shift = fine move, Ctrl+Up/Down = Z.");
        if self.place.placing_meshes {
            if ui.button("Leave Mesh Placement") {
                self.place.placing_meshes = false;
            }
            ui.colored(NOTICE, "Mesh placement mode active");
        } else if ui.button("Activate Mesh Placement") {
            self.place.placing_meshes = true;
            self.tools.mode = Mode::Mesh;
        }
        let mode = if ui.input.alt {
            "ADD/REMOVE TILES"
        } else if ui.input.ctrl {
            "DELETE MESH"
        } else {
            "INSERT MESH"
        };
        ui.label(&format!("Viewport mode (ctrl/alt): {mode}"));
        self.mesh_placing(ui);
        self.bake_controls(ui);
        ui.separator();
        ui.dim("Fixed sample terrain scene preview");
        let material = self.editor.material;
        self.show(ui, Subject::Terrain(material), [ui.room(), 14]);
    }

    fn mesh_placing(&mut self, ui: &mut Ui) {
        let Some(name) = self.editor.mesh.clone() else {
            return;
        };
        let placing = self.editor.mesh_placing.entry(name).or_default();
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let label = format!("ScaleValue {axis}");
            ui.slider(&label, &mut placing.scale[i], -5.0..=5.0, 2);
        }
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let label = format!("ScaleRand {axis}");
            ui.slider(&label, &mut placing.scale_random[i], 0.0..=1.0, 2);
        }
        ui.slider("RotateLocZValue", &mut placing.turn, -180.0..=180.0, 1);
        ui.slider("RotateLocZRand", &mut placing.turn_random, 0.0..=1.0, 2);
        for (i, axis) in ["X", "Y"].into_iter().enumerate() {
            let label = format!("Rotate{axis}Value");
            ui.slider(&label, &mut placing.lean[i], -180.0..=180.0, 1);
            let label = format!("Rotate{axis}Rand");
            ui.slider(&label, &mut placing.lean_random[i], 0.0..=1.0, 2);
        }
        ui.slider("RotateAlign", &mut placing.align, 0.0..=1.0, 2);
        ui.slider("Height", &mut placing.height, -500.0..=500.0, 0);
    }

    fn bake_controls(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.label("Bake Meshes to Terrain");
        let material = self.editor.material;
        let bake = &mut self.place.bake;
        ui.checkbox("Bake Height", &mut bake.height);
        ui.checkbox("Bake Material", &mut bake.material);
        ui.checkbox("Bake Vertex Colors", &mut bake.vertex_colors);
        ui.checkbox("Overwrite Height", &mut bake.overwrite_height);
        ui.checkbox("Overwrite Material", &mut bake.overwrite_material);
        ui.checkbox("Solid Only (Alpha)", &mut bake.solid_only);
        let mut top = bake.ray_top as f32;
        if ui.slider("Ray Top", &mut top, 1000.0..=120000.0, 0).changed {
            bake.ray_top = top.into();
        }
        bake.material_id = material;
        let bake = *bake;
        ui.label(&format!("Material ID: 0x{material:02X} ({material})"));
        if ui.button("Bake Meshes") {
            let question = "Bake all mesh instances onto terrain?";
            self.ask(question, Confirmed::Bake(bake));
        }
        if ui.button("Delete All Meshes") {
            self.ask("Delete ALL mesh instances?", Confirmed::DeleteMeshes);
        }
        let empty = self.editor.selection.is_empty();
        if ui.disabled_if(empty, |ui| ui.button("Clear Selection")) {
            self.editor.deselect();
        }
        ui.same_line();
        if ui.disabled_if(empty, |ui| ui.button("Delete Selected")) {
            self.editor.delete_selection();
        }
    }

    pub(crate) fn brush_section(&mut self, ui: &mut Ui) {
        if !ui.header("Brush", true) {
            return;
        }
        let names = TABS.map(|(name, _)| name);
        if let Some(tab) = ui.choices(&names, Some(self.place.tab)) {
            self.place.tab = tab;
        }
        self.set_mode(TABS[self.place.tab].1);
        ui.scoped(self.place.tab, |ui| match TABS[self.place.tab].1 {
            Mode::Sculpt | Mode::Mesh => self.sculpt_tab(ui),
            Mode::Material => self.paint_tab(ui),
            Mode::Elevation => self.elevation_tab(ui),
            Mode::Sprite => self.sprite_brush(ui),
            Mode::Item => self.item_brush(ui),
            Mode::Enemy => self.enemy_brush(ui),
            Mode::Story => self.story_brush(ui),
        });
    }

    fn sculpt_tab(&mut self, ui: &mut Ui) {
        ui.dim("Sculpting modifies terrain height map");
        let strength = self.editor.brush.strength;
        let input = &ui.input;
        let mode = match (input.alt, input.ctrl, input.shift) {
            (true, ..) => "ADD/REMOVE TILES",
            (_, true, true) => "HEIGHT PROBE",
            (_, true, _) => "DIAGONAL FLIP",
            (_, _, true) if strength >= 0.0 => "BLURRING",
            (_, _, true) => "SHARPENING",
            _ if strength >= 0.0 => "ASCENT",
            _ => "DESCENT",
        };
        ui.label(&format!("MODE (shift/ctrl): {mode}"));
        let brush = &mut self.editor.brush;
        ui.slider("BRUSH RADIUS", &mut brush.radius, 5.0..=100.0, 1);
        ui.slider("BRUSH ALPHA", &mut brush.strength, -0.5..=0.5, 3);
        self.brush_shape(ui);
        ui.label("TILE CREATION MODE (Alt)");
        ui.slider("TILE RADIUS", &mut self.tools.patch_radius, 0.5..=20.0, 1);
        ui.dim("Creates/deletes patches in radius");
        self.height_limit(ui);
    }

    fn brush_shape(&mut self, ui: &mut Ui) {
        let shapes = [Shape::Gaussian, Shape::Square, Shape::Noise];
        let shape = &mut self.editor.brush.shape;
        let active = shapes.iter().position(|other| other == shape);
        if let Some(chosen) = ui.choices(&["Gaussian", "Square", "Noise"], active) {
            *shape = shapes[chosen];
        }
    }

    fn height_limit(&mut self, ui: &mut Ui) {
        ui.checkbox("BRUSH HEIGHT LIMIT", &mut self.tools.limit);
        let height = &mut self.editor.probe_height;
        *height = (*height + ui.arrows("probe")).clamp(0, 0xffff);
        ui.same_line();
        ui.label(&format!("{height}  ctrl+shift to probe"));
    }

    fn paint_mode(&self, ui: &mut Ui) {
        let input = &ui.input;
        let mode = match (input.alt, input.ctrl, input.shift) {
            (true, ..) => "ADD/REMOVE TILES",
            (_, true, true) => "HEIGHT PROBE",
            (_, true, _) => "PICK",
            (_, _, true) if self.tools.limit => "PAINT BELOW LIMIT",
            _ if self.tools.limit => "PAINT ABOVE LIMIT",
            _ => "PAINT",
        };
        ui.label(&format!("MODE (shift/ctrl): {mode}"));
    }

    fn paint_tab(&mut self, ui: &mut Ui) {
        ui.dim("Material channel selects which material definition should be used (0-255)");
        self.paint_mode(ui);
        ui.slider(
            "BRUSH RADIUS",
            &mut self.editor.brush.radius,
            1.0..=100.0,
            1,
        );
        self.brush_shape(ui);
        self.material_arrows(ui, "painted");
        ui.same_line();
        let material = self.editor.material;
        ui.label(&format!("MAT-id 0x{material:02X} ({material})"));
        ui.dim("ctrl to probe");
        self.height_limit(ui);
        ui.dim("press shift to paint below limit");

        ui.separator();
        ui.label("Auto MAT-elev");
        let auto = &mut self.place.elevate;
        ui.combo("Mode##elevate", &mut auto.by_height, &["Slope", "Height"]);
        if auto.by_height == 0 {
            ui.slider("Slope Threshold", &mut auto.slope, 0.0..=512.0, 1);
        } else {
            ui.int_slider("Height Threshold", &mut auto.heights[0], 0..=0xffff);
        }
        ui.checkbox("Overwrite Existing", &mut auto.overwrite);
        let auto = *auto;
        if ui.button("Apply Auto MAT-elev") {
            let about = Confirmed::Elevate {
                rule: auto.rule(),
                overwrite: auto.overwrite,
            };
            self.ask("Apply auto material-elevation to entire map?", about);
        }
        if ui.button("Clear MAT-elev") {
            let question = "Clear all material-elevation flags?";
            self.ask(question, Confirmed::ClearElevation);
        }

        ui.separator();
        ui.label("Auto Texture");
        let auto = &mut self.place.texture;
        ui.combo("Mode##texture", &mut auto.by_height, &["Slope", "Height"]);
        if auto.by_height == 0 {
            ui.slider("Slope Threshold##tex", &mut auto.slope, 0.0..=512.0, 1);
        } else {
            ui.range("Height", &mut auto.heights, 0..=0xffff);
        }
        ui.int_slider("Material ID", &mut self.place.texture_material, 0..=255);
        ui.checkbox("Overwrite##tex", &mut auto.overwrite);
        let auto = *auto;
        if ui.button("Apply Auto Texture") {
            let about = Confirmed::Texture {
                rule: auto.rule(),
                material: self.place.texture_material as u8,
                overwrite: auto.overwrite,
            };
            self.ask("Apply auto texture to entire map?", about);
        }
    }

    fn elevation_tab(&mut self, ui: &mut Ui) {
        ui.dim("Material elevation selects which ramp of the material a cell uses");
        self.paint_mode(ui);
        ui.slider(
            "BRUSH RADIUS",
            &mut self.editor.brush.radius,
            1.0..=100.0,
            1,
        );
        self.brush_shape(ui);
        ui.checkbox("ELEVATED", &mut self.tools.elevated);
        ui.dim("ctrl to probe");
        self.height_limit(ui);
        ui.dim("press shift to paint below limit");
    }

    fn placing_mode(ui: &mut Ui, what: &str) {
        let mode = if ui.input.alt {
            "ADD/REMOVE TILES".into()
        } else if ui.input.ctrl {
            format!("DELETE {what}")
        } else {
            format!("INSERT {what}")
        };
        ui.label(&format!("MODE (ctrl): {mode}"));
    }

    fn sprite_brush(&mut self, ui: &mut Ui) {
        Self::placing_mode(ui, "SPRITE");
        let editor = &mut self.editor;
        let Some(name) = editor.sprite.clone() else {
            ui.colored(WARNING, "No sprites loaded");
            return;
        };
        let (Some(sprite), Some(placing)) = (
            editor.document.library.sprite(&name),
            editor.sprite_placing.get_mut(&name),
        ) else {
            ui.colored(WARNING, &format!("{name} can not be read"));
            return;
        };
        let anims = sprite.anims.len() as i32;
        placing.anim = placing.anim.clamp(0, anims - 1);
        ui.int_slider("Animation", &mut placing.anim, 0..=anims - 1);
        ui.slider("Rotate", &mut placing.yaw, 0.0..=360.0, 0);
        let frames = sprite.anims[placing.anim as usize] as i32;
        placing.frame = placing.frame.clamp(0, (frames - 1).max(0));
        ui.int_slider("Still Frame", &mut placing.frame, 0..=(frames - 1).max(0));
        let names = ["RepFirst", "RepForward", "RepLast", "RepBackward"];
        for (name, reps) in names.into_iter().zip(&mut placing.reps) {
            ui.int_slider(name, reps, 0..=50);
        }
        ui.checkbox("Rand Animation", &mut placing.random_anim);
        ui.checkbox("Rand Frame", &mut placing.random_frame);
        ui.checkbox("Rand Rotate", &mut placing.random_yaw);
        ui.slider("Height", &mut placing.height, -500.0..=500.0, 0);
        self.sprite_picture(ui);
    }

    fn item_brush(&mut self, ui: &mut Ui) {
        Self::placing_mode(ui, "ITEM");
        for (i, item) in ITEMS.iter().enumerate() {
            if ui.row(i, item.label, TEXT, self.tools.item == i).clicked {
                self.tools.item = i;
            }
        }
    }

    fn enemy_brush(&mut self, ui: &mut Ui) {
        Self::placing_mode(ui, "GENERATOR");
        ui.checkbox("Enable Enemy Gen", &mut self.enemies);
        if ui.button("Delete All Generators") {
            self.ask("Delete ALL enemy generators?", Confirmed::DeleteGenerators);
        }
        let EnemyGenerator {
            alive_max,
            revive_min,
            revive_max,
            armor,
            helmet,
            shield,
            sword,
            crossbow,
            ..
        } = &mut self.editor.generator;
        ui.int_slider("MaxAlive", alive_max, 1..=7);
        ui.int_slider("ReviveMin", revive_min, 0..=*revive_max);
        ui.int_slider("ReviveMax", revive_max, *revive_min..=10);
        for (name, part) in [("Armor", armor), ("Helmet", helmet), ("Shield", shield)] {
            ui.int_slider(name, part, 0..=10);
        }
        // Both together are the chance to have a weapon.
        if ui.int_slider("Sword", sword, 0..=10).changed {
            *crossbow = (*crossbow).min(10 - *sword);
        }
        if ui.int_slider("Crossbow", crossbow, 0..=10).changed {
            *sword = (*sword).min(10 - *crossbow);
        }
        self.editor.generator = placing::generator(self.editor.generator);
    }

    fn story_brush(&mut self, ui: &mut Ui) {
        ui.text_field("story", &mut self.place.story_id, 12);
        if let Ok(id) = self.place.story_id.trim().parse() {
            self.tools.story_id = id;
        }
        ui.same_line();
        ui.label("story_id");
        let hovered = self
            .hover
            .target
            .filter(|&id| self.editor.document.world.contains(id));
        let current = hovered.map(|id| world::story_id(self.editor.document.world.get(id)));
        ui.label(&current.map_or("current ?".into(), |id| format!("current {id}")));
    }
}
