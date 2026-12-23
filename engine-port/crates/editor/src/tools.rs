//! What the mouse and the keys do on the map.

use asciicker_sim::a3d::{HEIGHT_CELLS, Instance, MatCell, VISUAL_CELLS};

use crate::brush::{Brush, Limit, Paint, Stroke, StrokeKind, StrokeSettings};
use crate::math::Ray;
use crate::placing::{self, ITEMS};
use crate::remote::write_out;
use crate::session::Editor;
use crate::terrain::{Heights, PatchId, Visuals};
use crate::widgets::{Input, Key};
use crate::world::{self, HitFilter, InstId};

/// Shows where generators of enemies are.
pub const GENERATOR_SPRITE: &str = "enemygen.xp";
/// Where the bottom of the world is on a ray of the view.
const BOTTOM: f64 = -1.0;
/// Degrees for a pixel.
const TURN_SPEED: f32 = 0.1;
/// Turning by hand stops at this pitch.
const LOWEST_PITCH: f32 = 10.0;
/// Pixels in a frame.
const ARROW_SPEED: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Sculpt,
    Material,
    Elevation,
    Mesh,
    Sprite,
    Item,
    Enemy,
    Story,
}

#[derive(Debug, Clone, Copy, Default)]
enum Action {
    #[default]
    None,
    /// The button is still down after something that happens once per click.
    Done,
    Stroke(Stroke),
    /// Something on the map follows the mouse, which was last there on its level.
    Move(InstId, [f64; 2]),
    Select([f32; 2]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Turn,
    Pan,
}

/// Which parts of the input the panels leave to the map.
#[derive(Debug, Clone, Copy)]
pub struct Free {
    pub mouse: bool,
    pub keyboard: bool,
}

#[derive(Debug, Clone)]
pub struct Tools {
    pub mode: Mode,
    /// Sculpt and paint only above or below the probe height.
    pub limit: bool,
    /// Radius in patches in which they are added or deleted.
    pub patch_radius: f32,
    /// What painting elevation sets.
    pub elevated: bool,
    /// Index in `ITEMS`.
    pub item: usize,
    pub story_id: i32,
    /// Turn the view all the time.
    pub spin: bool,
    /// Show the labels of markers.
    pub markers: bool,
    /// The last place on the terrain that was asked for.
    pub probe: Option<Probe>,
    action: Action,
    look: Option<Look>,
    before: Input,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            limit: false,
            patch_radius: 1.0,
            elevated: false,
            item: 0,
            story_id: -1,
            spin: false,
            markers: true,
            probe: None,
            action: Action::None,
            look: None,
            before: Input::default(),
        }
    }
}

/// A round brush on the terrain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub at: [f64; 2],
    pub radius: f32,
    pub kind: CircleKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CircleKind {
    Sculpt,
    Smooth,
    Paint,
}

/// Cells of the terrain that a click would change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Square {
    pub from: [f64; 2],
    pub size: f64,
    pub kind: SquareKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SquareKind {
    Diagonal,
    Cell,
    DeletedPatch,
}

/// What the map shows of the tool under the mouse.
#[derive(Debug, Clone, Default)]
pub struct Hover {
    /// Where on the terrain the mouse is.
    pub ground: Option<[f64; 3]>,
    pub circle: Option<Circle>,
    pub square: Option<Square>,
    /// Corner of a patch that a click would add.
    pub new_patch: Option<[i32; 2]>,
    /// A height that a click would build at.
    pub height: Option<i32>,
    /// The terrain as a click would make it.
    pub heights: Vec<(PatchId, Heights)>,
    pub visuals: Vec<(PatchId, Visuals)>,
    /// What a click would place.
    pub instance: Option<Instance>,
    pub generator: Option<[f32; 3]>,
    /// What a click would pick, change or delete.
    pub target: Option<InstId>,
    /// The generator that a click would delete.
    pub target_generator: Option<usize>,
    /// Corners of the area to select in pixels.
    pub area: Option<[[f32; 2]; 2]>,
}

/// All about a cell of the terrain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probe {
    pub at: [f64; 3],
    /// Latitude and longitude, if the map knows them.
    pub on_earth: Option<[f64; 2]>,
    pub patch: [i32; 2],
    pub cell: [usize; 2],
    pub height: u16,
    pub material: u8,
    pub elevated: bool,
    /// The material at `Probe::SHADE`.
    pub look: MatCell,
}

impl Probe {
    pub const SHADE: usize = 8;

    fn of(editor: &Editor, id: PatchId, at: [f64; 3]) -> Self {
        let patch = editor.document.terrain.patch(id);
        let cell = [0, 1].map(|i| (at[i].floor() as i32).rem_euclid(VISUAL_CELLS as i32) as usize);
        let [u, v] = cell;
        let visual = patch.visual[v][u];
        let step = VISUAL_CELLS / HEIGHT_CELLS;
        let elevated = visual & 0x8000 != 0;
        let material = visual as u8;
        let cells = &editor.document.materials[usize::from(material)].cells;
        Self {
            at,
            on_earth: editor.projection.map(|p| p.on_earth(at[0], at[1])),
            patch: [patch.x, patch.y],
            cell,
            height: patch.height[v / step][u / step],
            material,
            elevated,
            look: cells[usize::from(elevated)][Self::SHADE],
        }
    }

    /// The color of the 6x6x6 cube that the game draws a color with.
    pub fn xterm(color: [u8; 3]) -> i32 {
        let [r, g, b] = color.map(|v| (i32::from(v) + 25) / 51);
        16 + 36 * r + 6 * g + b
    }
}

impl std::fmt::Display for Probe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            at: [x, y, z],
            patch: [px, py],
            cell: [u, v],
            look: MatCell { fg, bg, gl, .. },
            ..
        } = self;
        write!(
            f,
            "[TerrainProbe] World({x:.1},{y:.1},{z:.1}) Patch({px},{py}) Cell({u},{v}) \
             mat={} elv={} h={} bg=({},{},{})->xt{} fg=({},{},{})->xt{} gl=0x{gl:02X}",
            self.material,
            u8::from(self.elevated),
            self.height,
            bg[0],
            bg[1],
            bg[2],
            Self::xterm(*bg),
            fg[0],
            fg[1],
            fg[2],
            Self::xterm(*fg),
        )
    }
}

impl Tools {
    /// Whether the mouse is busy with the map, also if it moves over a panel.
    pub fn is_busy(&self) -> bool {
        self.look.is_some() || !matches!(self.action, Action::None)
    }

    pub fn update(&mut self, editor: &mut Editor, input: &Input, free: Free) -> Hover {
        let mut input = input.clone();
        input.mouse = input.mouse.map(|mouse| mouse.map(f32::round));
        if self.spin {
            editor.view.yaw = wrapped(editor.view.yaw + 0.1);
        }
        if free.keyboard {
            self.use_keys(editor, &input);
        }
        self.move_view(editor, &input, free.mouse);
        let hover = match self.action {
            Action::None if !free.mouse => Hover::default(),
            Action::None | Action::Done => self.hover(editor, &input),
            _ => self.go_on(editor, &input),
        };
        if !input.left {
            self.action = Action::None;
        }
        self.before = input;
        hover
    }

    fn use_keys(&mut self, editor: &mut Editor, input: &Input) {
        if input.pressed(Key::Letter('m')) && !input.ctrl && !input.alt {
            self.markers = !self.markers;
            let state = if self.markers { "ON" } else { "OFF" };
            write_out(&format!("[EDITOR] Minimap markers: {state}\n"));
        }
        if input.pressed(Key::Reload) {
            editor.document.content.library.reload_sprites();
        }
        if self.mode == Mode::Mesh
            && let Some(id) = editor.picked
        {
            let step = if input.shift { 0.1 } else { 1.0 };
            for key in &input.keys {
                let by = match key {
                    Key::Left => [-step, 0.0, 0.0],
                    Key::Right => [step, 0.0, 0.0],
                    Key::Up if input.ctrl => [0.0, 0.0, step],
                    Key::Down if input.ctrl => [0.0, 0.0, -step],
                    Key::Up => [0.0, step, 0.0],
                    Key::Down => [0.0, -step, 0.0],
                    _ => continue,
                };
                let moved = world::moved(editor.document.world.get(id).clone(), by);
                editor.document.change_instance(id, moved);
            }
            return;
        }
        let view = &mut editor.view;
        let step = ARROW_SPEED / view.zoom;
        let (sin, cos) = view.yaw.to_radians().sin_cos();
        let ways = [[cos, sin], [-cos, -sin], [-sin, cos], [sin, -cos]];
        for (_, [x, y]) in input.arrows.iter().zip(ways).filter(|(down, _)| **down) {
            view.pos[0] += step * x;
            view.pos[1] += step * y;
        }
    }

    fn move_view(&mut self, editor: &mut Editor, input: &Input, free: bool) {
        let view = &mut editor.view;
        if free && input.wheel != 0.0 {
            view.set_zoom(view.zoom * 1.1f32.powf(input.wheel));
        }
        self.look = match self.look {
            Some(Look::Turn) if input.right => self.look,
            Some(Look::Pan) if input.middle => self.look,
            _ if !free => None,
            _ if input.right && !self.before.right => Some(Look::Turn),
            _ if input.middle && !self.before.middle => Some(Look::Pan),
            _ => None,
        };
        let (Some(look), Some(from), Some(to)) = (self.look, self.before.mouse, input.mouse) else {
            return;
        };
        let by = [to[0] - from[0], to[1] - from[1]];
        match look {
            Look::Turn => {
                view.yaw = wrapped(view.yaw - by[0] * TURN_SPEED);
                if by[1] != 0.0 {
                    view.pitch = (view.pitch + by[1] * TURN_SPEED).clamp(LOWEST_PITCH, 90.0);
                }
            }
            Look::Pan => {
                let [x, y] = view.on_ground(by.map(f64::from));
                view.pos[0] -= x as f32;
                view.pos[1] -= y as f32;
            }
        }
    }

    fn brush(&self, editor: &Editor) -> Brush {
        Brush {
            limit: self.limit.then_some(editor.probe_height),
            ..editor.brush
        }
    }

    fn paint(&self, editor: &Editor) -> Paint {
        if self.mode == Mode::Material {
            Paint::Material(editor.material)
        } else {
            Paint::Elevation(self.elevated)
        }
    }

    fn stroke_settings(&self, editor: &Editor, input: &Input) -> StrokeSettings {
        let height = f64::from(editor.probe_height);
        let limit = if input.shift {
            Limit::Below(height)
        } else {
            Limit::From(height)
        };
        StrokeSettings {
            brush: self.brush(editor),
            smooth: input.shift,
            paint_limit: self.limit.then_some(limit),
            height: editor.probe_height.clamp(0, 0xffff) as u16,
            patch_radius: self.patch_radius,
        }
    }

    fn begin(&mut self, editor: &mut Editor, input: &Input, kind: StrokeKind, at: [f64; 2]) {
        let settings = self.stroke_settings(editor, input);
        let (document, random) = (&mut editor.document, &mut editor.random);
        let stroke = Stroke::begin(kind, at, &settings, document, random);
        self.action = Action::Stroke(stroke);
    }

    /// Continue what began when the button went down.
    fn go_on(&mut self, editor: &mut Editor, input: &Input) -> Hover {
        let mouse = input.mouse.or(self.before.mouse).unwrap_or_default();
        let mut hover = Hover::default();
        match &mut self.action {
            Action::Stroke(stroke) => {
                let mut stroke = *stroke;
                let settings = self.stroke_settings(editor, input);
                let before = self.before.mouse.unwrap_or(mouse);
                let by = [0, 1].map(|i| f64::from(mouse[i] - before[i]));
                if by != [0.0; 2] {
                    let [x, y] = editor.view.on_ground(by);
                    let to = [stroke.at()[0] + x, stroke.at()[1] + y];
                    let (document, random) = (&mut editor.document, &mut editor.random);
                    stroke.move_to(to, &settings, document, random);
                }
                if input.left {
                    self.action = Action::Stroke(stroke);
                    if stroke.kind() == StrokeKind::Sculpt {
                        let strength = stroke.last_strength(&settings.brush);
                        self.show_brush(editor, input, stroke.at(), strength, &mut hover);
                    } else if let StrokeKind::Paint(_) = stroke.kind() {
                        self.show_brush(editor, input, stroke.at(), 0.0, &mut hover);
                    }
                } else {
                    stroke.finish(&settings, &mut editor.document, &mut editor.random);
                }
            }
            Action::Move(id, before) => {
                let id = *id;
                let height = world::position(editor.document.world.get(id))[2];
                if let Some(at) = on_level(editor, input, mouse, height)
                    && at != *before
                {
                    let by = [at[0] - before[0], at[1] - before[1], 0.0];
                    *before = at;
                    let moved = world::moved(editor.document.world.get(id).clone(), by);
                    editor.document.change_instance(id, moved);
                }
                hover.target = Some(id);
                if !input.left {
                    editor.document.close_group();
                }
            }
            Action::Select(from) => {
                if input.left {
                    hover.area = Some([*from, mouse]);
                } else {
                    if !input.shift {
                        editor.deselect();
                    }
                    editor.select_area(input.pixels(), *from, mouse);
                }
            }
            Action::None | Action::Done => {}
        }
        hover
    }

    fn show_brush(
        &self,
        editor: &Editor,
        input: &Input,
        at: [f64; 2],
        strength: f32,
        hover: &mut Hover,
    ) {
        let mut brush = self.brush(editor);
        let kind = match self.mode {
            Mode::Sculpt if input.shift => CircleKind::Smooth,
            Mode::Sculpt => {
                brush.strength = strength;
                let random = &mut editor.random.clone();
                hover.heights = editor.document.sculpted(&brush, at[0], at[1], random);
                CircleKind::Sculpt
            }
            _ => {
                let limit = self.stroke_settings(editor, input).paint_limit;
                let (paint, random) = (self.paint(editor), &mut editor.random.clone());
                hover.visuals = editor.document.painted(paint, &brush, limit, at, random);
                CircleKind::Paint
            }
        };
        let radius = brush.radius;
        hover.circle = Some(Circle { at, radius, kind });
    }

    fn hover(&mut self, editor: &mut Editor, input: &Input) -> Hover {
        let mut hover = Hover::default();
        let ray = input.mouse.and_then(|mouse| {
            let size = input.pixels();
            editor.view.ray(size, mouse)
        });
        let Some(mut ray) = ray else {
            return hover;
        };
        let patch = editor.document.terrain.hit(&mut ray);
        // Hits on the map end the ray; without them it ends at the bottom.
        if patch.is_none() {
            ray.reach = BOTTOM;
            ray.hit = ray.at(BOTTOM);
        }
        hover.ground = patch.map(|_| ray.hit);
        let click = input.left && !matches!(self.action, Action::Done);

        let probes = match self.mode {
            _ if input.alt || !input.shift => false,
            Mode::Sculpt | Mode::Material | Mode::Elevation if input.ctrl => true,
            _ => !input.ctrl,
        };
        if let Some(patch) = patch.filter(|_| probes) {
            let height = ray.hit[2].round() as i32;
            hover.height = Some(height);
            if input.right || input.ctrl && input.left {
                editor.probe_height = height;
                let probe = Probe::of(editor, patch, ray.hit);
                if self.probe != Some(probe) {
                    write_out(&format!("{probe}\n"));
                }
                self.probe = Some(probe);
            }
            if input.ctrl {
                return hover;
            }
        }
        if input.alt {
            self.edit_patches(editor, input, patch.is_some(), &ray, click, &mut hover);
            return hover;
        }
        if patch.is_none() && !(self.mode == Mode::Mesh && (input.shift || input.ctrl)) {
            return hover;
        }
        let at = [ray.hit[0], ray.hit[1]];
        match (self.mode, patch) {
            (Mode::Sculpt, Some(patch)) if input.ctrl => {
                let size = (VISUAL_CELLS / HEIGHT_CELLS) as f64;
                hover.square = Some(square(at, size, SquareKind::Diagonal));
                if click {
                    let cell = at.map(|v| (v / size).floor() as i32);
                    let [x, y] = cell.map(|v| v.rem_euclid(HEIGHT_CELLS as i32) as usize);
                    editor.document.flip_diagonal(patch, x + y * HEIGHT_CELLS);
                    self.action = Action::Done;
                }
            }
            (Mode::Material | Mode::Elevation, Some(patch)) if input.ctrl => {
                hover.square = Some(square(at, 1.0, SquareKind::Cell));
                if input.left {
                    let probe = Probe::of(editor, patch, ray.hit);
                    if self.mode == Mode::Material {
                        editor.material = probe.material;
                    } else {
                        self.elevated = probe.elevated;
                    }
                    self.action = Action::Done;
                }
            }
            (Mode::Sculpt | Mode::Material | Mode::Elevation, Some(_)) => {
                if click {
                    let kind = match self.mode {
                        Mode::Sculpt => StrokeKind::Sculpt,
                        _ => StrokeKind::Paint(self.paint(editor)),
                    };
                    self.begin(editor, input, kind, at);
                } else {
                    let strength = editor.brush.strength;
                    self.show_brush(editor, input, at, strength, &mut hover);
                }
            }
            (Mode::Mesh, _) => self.use_mesh(editor, input, ray, click, &mut hover),
            (Mode::Sprite | Mode::Item, _) => {
                self.use_sprite(editor, input, ray, click, &mut hover)
            }
            (Mode::Enemy, _) => self.use_generator(editor, input, ray, click, &mut hover),
            (Mode::Story, _) => {
                hover.target = hit_world(editor, &mut ray);
                if let Some(id) = hover.target.filter(|_| click) {
                    let mut data = editor.document.world.get(id).clone();
                    set_story_id(&mut data, self.story_id);
                    editor.document.change_instance(id, data);
                    self.action = Action::Done;
                }
            }
            _ => {}
        }
        hover
    }

    fn edit_patches(
        &mut self,
        editor: &mut Editor,
        input: &Input,
        on_terrain: bool,
        ray: &Ray,
        click: bool,
        hover: &mut Hover,
    ) {
        let size = VISUAL_CELLS as f64;
        let (kind, at) = if on_terrain {
            (StrokeKind::DeletePatches, ray.hit)
        } else {
            let way = (f64::from(editor.probe_height) - ray.origin[2]) / ray.dir[2];
            (StrokeKind::AddPatches, ray.at(way))
        };
        let at = [at[0], at[1]];
        if click {
            self.begin(editor, input, kind, at);
        } else if on_terrain {
            hover.square = Some(square(at, size, SquareKind::DeletedPatch));
        } else {
            hover.new_patch = Some(at.map(|v| (v / size).floor() as i32));
        }
    }

    fn use_mesh(
        &mut self,
        editor: &mut Editor,
        input: &Input,
        mut ray: Ray,
        click: bool,
        hover: &mut Hover,
    ) {
        let normal = placing::ground_normal(&ray);
        let hit = hit_world(editor, &mut ray);
        if input.ctrl {
            hover.target = hit;
            if let Some(id) = hit.filter(|_| click) {
                hover.target = None;
                editor.delete(id);
                self.action = Action::Done;
            }
        } else if input.shift {
            hover.target = hit;
            let mouse = input.mouse.unwrap_or_default();
            match hit {
                Some(id) if click => {
                    let data = editor.document.world.get(id);
                    if let Instance::Mesh { mesh_id, .. } = data {
                        editor.mesh = Some(mesh_id.clone());
                    }
                    let height = world::position(data)[2];
                    editor.deselect();
                    editor.selection.insert(id);
                    editor.picked = Some(id);
                    if let Some(at) = on_level(editor, input, mouse, height) {
                        editor.document.open_group();
                        self.action = Action::Move(id, at);
                    }
                }
                None if click => self.action = Action::Select(mouse),
                _ => {}
            }
        } else if let Some(name) = editor.mesh.clone() {
            let [x, y, z] = ray.hit;
            let at = [x, y, z.max(editor.probe_height.into())];
            let placing = editor.mesh_placing.get(&name).copied().unwrap_or_default();
            let mut random = editor.random.clone();
            let tm = placing.matrix(at, normal, &mut random);
            let instance = placing::mesh(&name, "", tm, -1);
            self.place(editor, instance, random, click, hover);
        }
    }

    /// Place something, or show how it would be.
    fn place(
        &mut self,
        editor: &mut Editor,
        instance: Instance,
        random: crate::math::FastRand,
        click: bool,
        hover: &mut Hover,
    ) {
        if click {
            editor.random = random;
            editor.place(instance);
            self.action = Action::Done;
        } else {
            hover.instance = Some(instance);
        }
    }

    fn use_sprite(
        &mut self,
        editor: &mut Editor,
        input: &Input,
        mut ray: Ray,
        click: bool,
        hover: &mut Hover,
    ) {
        let hit = hit_world(editor, &mut ray);
        if input.ctrl {
            hover.target = hit.filter(|&id| match editor.document.world.get(id) {
                Instance::Sprite { .. } => self.mode == Mode::Sprite,
                Instance::Item { .. } => self.mode == Mode::Item,
                Instance::Mesh { .. } => false,
            });
            if let Some(id) = hover.target.filter(|_| click) {
                hover.target = None;
                editor.delete(id);
                self.action = Action::Done;
            }
            return;
        }
        let mut random = editor.random.clone();
        let instance = if self.mode == Mode::Item {
            ITEMS[self.item].instance(ray.hit)
        } else {
            let Some(name) = editor.sprite.clone() else {
                return;
            };
            let Some(sprite) = editor.document.library.sprite(&name) else {
                return;
            };
            let Some(placing) = editor.sprite_placing.get(&name) else {
                return;
            };
            placing.instance(&name, &sprite, ray.hit, &mut random)
        };
        self.place(editor, instance, random, click, hover);
    }

    fn use_generator(
        &mut self,
        editor: &mut Editor,
        input: &Input,
        mut ray: Ray,
        click: bool,
        hover: &mut Hover,
    ) {
        if input.ctrl {
            let Some(sprite) = editor.document.library.sprite(GENERATOR_SPRITE) else {
                return;
            };
            for (i, generator) in editor.document.generators.iter().enumerate() {
                if sprite.hit(generator.pos, 0.0, 0, 0, &mut ray) {
                    hover.target_generator = Some(i);
                }
            }
            if let Some(index) = hover.target_generator.filter(|_| click) {
                hover.target_generator = None;
                editor.delete_generator(index);
                self.action = Action::Done;
            }
            return;
        }
        hit_world(editor, &mut ray);
        let pos = ray.hit.map(|v| v as f32);
        if click {
            let mut generator = editor.generator;
            generator.pos = pos;
            editor.place_generator(generator);
            self.action = Action::Done;
        } else {
            hover.generator = Some(pos);
        }
    }
}

/// Everything nearer than where the ray ends now.
fn hit_world(editor: &Editor, ray: &mut Ray) -> Option<InstId> {
    let document = &editor.document;
    let filter = HitFilter::default();
    document.world.hit(ray, filter, &document.library)
}

/// Where the mouse is on a horizontal plane.
fn on_level(editor: &Editor, input: &Input, mouse: [f32; 2], height: f64) -> Option<[f64; 2]> {
    let ray = editor.view.ray(input.pixels(), mouse)?;
    if ray.dir[2].abs() <= 0.0001 {
        return None;
    }
    let [x, y, _] = ray.at((height - ray.origin[2]) / ray.dir[2]);
    Some([x, y])
}

fn square(at: [f64; 2], size: f64, kind: SquareKind) -> Square {
    let from = at.map(|v| (v / size).floor() * size);
    Square { from, size, kind }
}

fn wrapped(yaw: f32) -> f32 {
    if yaw > 180.0 {
        yaw - 360.0
    } else if yaw < -180.0 {
        yaw + 360.0
    } else {
        yaw
    }
}

fn set_story_id(data: &mut Instance, id: i32) {
    match data {
        Instance::Mesh { story_id, .. }
        | Instance::Sprite { story_id, .. }
        | Instance::Item { story_id, .. } => *story_id = id,
    }
}
