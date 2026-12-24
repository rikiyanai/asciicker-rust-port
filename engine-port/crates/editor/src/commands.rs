//! The commands that scripts and other programs control the editor with, one for each line.
//! Answers have the form that the tools around the C++ editor read.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use asciicker_sim::a3d::{HEIGHT_CELLS, Instance, VISUAL_CELLS};
use asciicker_sim::map_data::EnemyGenerator;
use asciicker_sim::skins::Skins;

use crate::assets::{Mesh, Sprite};
use crate::automatic::middle;
use crate::bake::Bake;
use crate::brush::{Brush, Paint, Shape};
use crate::document::Document;
use crate::glyphs::PRESETS;
use crate::math::{HEIGHT_SCALE, IDENTITY};
use crate::merge::offset;
use crate::placing::{self, SpritePlacing};
use crate::scan::Scan;
use crate::session::{Editor, Pin, looks_down_at_start};
use crate::view::{extent, marker_label, marker_position, middle_height};
use crate::window::{Rect, Request, Window};
use crate::world::{InstId, moved, position};

/// Height of the water in the game.
const WATER: i32 = 55;
/// Largest coordinate of a simulated mouse event.
const FARTHEST_CLICK: i32 = 1_000_000;
/// Cells that a batch command can have.
const LONGEST_BATCH: i32 = 10000;

/// The lines of an answer without the last line break, or what is wrong.
type Answer = Result<String, String>;

/// A line of the answer.
macro_rules! mcp {
    ($($arg:tt)*) => { format!("[MCP] {}", format_args!($($arg)*)) };
}

fn usage(text: &str) -> String {
    format!("Usage: {text}")
}

/// The visual cell and the patch it is in.
struct Cell {
    patch: [i32; 2],
    u: usize,
    v: usize,
}

impl Cell {
    fn at(x: i32, y: i32) -> Self {
        const SIZE: i32 = VISUAL_CELLS as i32;
        Self {
            patch: [x.div_euclid(SIZE), y.div_euclid(SIZE)],
            u: x.rem_euclid(SIZE) as usize,
            v: y.rem_euclid(SIZE) as usize,
        }
    }

    /// The corner of the height cells next to it.
    fn corner(&self) -> [usize; 2] {
        [self.u, self.v].map(|cell| middle(cell).round() as usize)
    }
}

impl Editor {
    /// Run a command and return all that it writes. `None` if the editor has to end.
    pub fn command(&mut self, line: &str, window: &mut dyn Window) -> Option<String> {
        let line = line.trim_end_matches(['\r', '\n']);
        let mut output = mcp!("Received command: {line}\n");
        let mut scan = Scan::new(line);
        let Some(name) = scan.word() else {
            return Some(output);
        };
        if name == "QUIT" {
            return None;
        }
        match self.answer(name, scan, window) {
            Some(Ok(answer)) if answer.is_empty() => {}
            Some(Ok(answer)) => _ = writeln!(output, "{answer}"),
            Some(Err(error)) => _ = writeln!(output, "[MCP] Error: {error}"),
            // C++ says nothing.
            None => _ = writeln!(output, "[MCP] Error: Unknown command {name}"),
        }
        Some(output)
    }

    fn answer(&mut self, name: &str, args: Scan, window: &mut dyn Window) -> Option<Answer> {
        Some(match name {
            "ECHO" => Ok(args.rest().into()),

            "LOAD_MAP" => self.load_map(args),
            "SAVE" | "SAVE_MAP" => self.save_map(name, args),
            "MERGE_OPEN" => self.open_merge(args),
            "MERGE_COMMIT" => self.commit_merge(),
            "MERGE_CANCEL" => self.cancel_merge(),
            "UNDO" => self.undo_command(),
            "REDO" => self.redo_command(),
            "DUMP_MATRIX" => Ok(self.dump_meshes()),

            "SET_TERRAIN_HEIGHT" => self.set_terrain_height(args),
            "PROBE_TERRAIN" => self.probe_terrain(args),
            "QUERY_TERRAIN_GRID" => self.query_grid(args),
            "QUERY_TERRAIN_HEIGHT" => self.query_height(args),
            "QUERY_WATER_LEVEL" => Ok(format!("[WATER_LEVEL] {WATER}")),
            "SET_CELL_MATERIAL" => self.set_cell_material(args),
            "GET_CELL_VISUAL" => self.cell_visual(args),
            "BATCH_SET_CELLS" => self.set_cells(args),
            "BATCH_ELEV_DELTA" => self.raise_cells(args),
            "STAMP" => self.stamp(args),
            "BLUR_TERRAIN" => self.smooth(args, name, "blurred", 1.0),
            "SHARPEN_TERRAIN" => self.smooth(args, name, "sharpened", -1.0),
            "SET_HEIGHT_CELL" => self.set_corner(args),
            "FLIP_DIAG" => self.flip_diagonal(args),
            "ADD_PATCH" => self.add_patch(args),
            "DEL_PATCH" => self.delete_patch(args),

            "PLACE_MESH" => self.place_mesh(args),
            "BAKE_MESH_TO_TERRAIN" => self.bake(args),
            "DELETE_ALL_MESHES" => {
                self.delete_meshes();
                Ok(mcp!("Success: deleted all mesh instances"))
            }
            "DEBUG_AXIS" => self.place_axes(),
            "LIST_INSTANCES" => Ok(self.list_instances()),
            "DELETE_INSTANCE" => self.delete_instance(args),
            "MOVE_INSTANCE" => self.move_instance(args),
            "SCALE_INSTANCE" => self.scale_instance(args),
            "SELECT_INSTANCE" => self.select_instance(args),
            "CLEAR_SELECTION" => {
                self.deselect();
                Ok(mcp!("Success: selection cleared"))
            }
            "GET_SELECTED" => Ok(self.list_selected()),
            "QUERY_MESH_FOOTPRINTS" => Ok(self.list_footprints(args)),
            "LIST_MESHES" => Ok(self.list_meshes()),
            "PICOCAD_PALETTE" => self.check_colors(args),
            "PICOCAD_CONVERT" => self.convert_picocad(args),

            "LOAD_SPRITE" => self.load_sprite(args),
            "SET_ACTIVE_SPRITE" => self.activate_sprite(args),
            "PLACE_SPRITE" => self.place_sprite(args),
            "PLACE_SPRITE_ACTIVE" => self.place_active_sprite(args, false),
            "PLACE_SPRITE_ACTIVE_REL" => self.place_active_sprite(args, true),
            "LIST_SPRITES" => Ok(self.list_sprites()),
            "RELOAD_SPRITES" => {
                self.document.content.library.reload_sprites();
                Ok(mcp!("Success: Sprite reload requested"))
            }

            "PLACE_ENEMYGEN" => self.place_enemies(args),
            "LIST_ENEMYGENS" => Ok(self.list_generators()),
            "DELETE_ENEMYGEN" => self.delete_enemies(args),
            "DELETE_ALL_ENEMYGENS" => {
                self.document.edit_generators(Vec::clear);
                Ok(mcp!("Success: all enemygens deleted"))
            }

            "PLACE_MARKER" => self.place_pin(args),
            "LIST_MARKERS" => Ok(self.list_pins()),
            "DELETE_MARKER" => self.delete_pin(args),
            "CLEAR_MARKERS" => {
                let count = self.pins.len();
                self.pins.clear();
                Ok(mcp!("Success: Cleared {count} markers"))
            }

            "SET_GRID" => self.set_grid(args),
            "SET_TERRAIN_OVERVIEW" => self.set_overview(args),
            "GET_CAMERA" => Ok(mcp!("Camera: {}", self.camera_text())),
            "SET_CAMERA" => self.set_camera(args),
            "SET_CAMERA_VIEW" => self.set_camera_view(args),
            "SET_TOPDOWN_VIEW" => self.look_down(args, window),
            "SATELLITE_VIEW" => self.satellite_view(args),
            "FOCUS_ORIGIN" => {
                self.view.pos = [0.0; 3];
                self.view.yaw = 45.0;
                Ok(mcp!("Success: Camera focused on origin"))
            }
            "PROJECT_MARKER_LABELS" => Ok(self.project_labels(args)),
            "SET_WEATHER" => Ok(self.set_weather(args)),
            "GET_WEATHER" => Ok(mcp!(
                "weather={} intensity={:.2}",
                self.weather,
                f32::from(u8::from(self.weather != 0))
            )),

            "DUMP_MATERIAL_TABLE" => Ok(self.dump_materials(args)),
            "FL4131_APPLY_EXTENDED_PRESET" => self.apply_preset(args),
            "FL4131_DUMP_EXTENDED_PRESET_TOOLTIP" => self.preset_tooltip(args),
            "FL4131_DUMP_MATERIAL_GLYPHS" => self.dump_glyphs(args),
            "FL4131_DUMP_MATERIAL_PREVIEW_RESOLVE" => self.dump_preview(args),
            "FL4131_LIST_EXTENDED_PRESETS" => Ok(self.list_presets()),
            "FL4131_DUMP_PRESET_UI_RECTS" => Ok(list_preset_buttons(window)),
            "FL4131_DUMP_EXTENDED_PICKER_UI_RECTS" => Ok(list_picker_buttons(window)),
            "FL4131_ASCIIID_EXTENDED_MATERIAL_PROOF" => Ok(self.prove_extended_glyphs()),

            "RENDER" => self.render(window),
            "RUN_MOUSE_CLICK_PROBE" => click(args, window),
            "RUN_MOUSE_DRAG_PROBE" => drag(args, window, name, "DragProbe"),
            "RUN_SDL_MOUSE_DRAG_PROBE" => drag(args, window, name, "SdlDragProbe"),
            "CAPTURE_FRAME" => capture(args, window, name),
            "CAPTURE_CLEAN_FRAME" | "CAPTURE_CLEAN_FRAME_AND_QUIT" | "CAPTURE_UI_FRAME" => {
                capture(args, window, name)
            }
            "OPEN_TERMPP" => {
                ask(window, Request::Play).map(|()| mcp!("Success: TERM++ open requested"))
            }
            "RUN_TERM_MOVEMENT_PROBE" => match window.walk(self) {
                Some(text) => Ok(mcp!("TermMovementProbe: {text}")),
                None => Err(NEEDS_WINDOW.into()),
            },
            "QUERY_BUNDLE_SKINS" => {
                let skins = Skins::built_in().choices();
                let mut text = mcp!("bundle_skin_count={}", skins.clone().count());
                for (_, skin) in skins {
                    _ = write!(text, " skin_id={}", skin.profile);
                }
                Ok(text)
            }
            "QUERY_TERM_STATUS" => Ok(mcp!("term_skin_requested_id={}", self.skin)),
            _ => return None,
        })
    }

    // Files and history

    /// The folder that has `assets`.
    fn base(&self) -> PathBuf {
        let assets = self.document.library.root();
        let base = assets.and_then(Path::parent);
        base.unwrap_or(Path::new("")).to_path_buf()
    }

    fn load_map(&mut self, args: Scan) -> Answer {
        let path = match args.rest() {
            "" => self.base().join("assets/a3d/game_map_y8.a3d"),
            path => PathBuf::from(path),
        };
        let name = path.display();
        self.load(&path)
            .map_err(|error| format!("Failed to load map: {name} ({error})"))?;
        let mut text = mcp!("Loading map: {name}\n");
        let probe = self.probe_height;
        if let Some(start) = self.document.start {
            let [x, y, z] = start.pos;
            text += &mcp!(
                "Camera repositioned to player-start: pos=({x:.1},{y:.1},{z:.1}) probe_z={probe}\n"
            );
            if looks_down_at_start() {
                let [x, y, z] = self.view.pos;
                text +=
                    &mcp!("Camera overridden to top-down: pos=({x:.1},{y:.1},{z:.1}) pitch=90\n");
            }
        } else if self.document.terrain.get(0, 0).is_some() {
            let z = self.view.pos[2];
            text += &mcp!("Camera repositioned: pos_z={z:.0} probe_z={probe}\n");
        }
        let count = self.document.world.listed_order().len();
        text += &mcp!("Map loaded: terrain=yes world=yes instances={count}");
        if let Some(p) = &self.projection {
            text.push('\n');
            text += &mcp!(
                "OSM projection loaded: scene=({:.7},{:.7}) scale={:.1} shift=({:.0},{:.0}) \
                 cal=({:.1},{:.1})",
                p.scene_lat,
                p.scene_lon,
                p.content_scale,
                p.terrain_shift.x,
                p.terrain_shift.y,
                p.calibration_offset_x,
                p.calibration_offset_y
            );
        }
        Ok(text)
    }

    fn save_map(&mut self, command: &str, args: Scan) -> Answer {
        let path = args.rest();
        if path.is_empty() {
            return Err(format!("Invalid {command} args. Usage: {command} <path>"));
        }
        self.save(Path::new(path))
            .map_err(|error| format!("Save failed for {path} ({error})"))?;
        Ok(mcp!("Saving map: {path}\n[MCP] Map saved: {path}"))
    }

    fn open_merge(&mut self, args: Scan) -> Answer {
        let path = args.rest();
        if path.is_empty() {
            return Err("MERGE_OPEN requires a path argument".into());
        }
        if self.merging.is_some() {
            return Err("Merge already open, MERGE_COMMIT or MERGE_CANCEL first".into());
        }
        self.open_other(Path::new(path))
            .map_err(|error| format!("Cannot open file: {path} ({error})"))?;
        let mut meshes: Vec<&str> = Vec::new();
        if let Some(other) = &self.merging {
            for id in other.world.listed_order() {
                if let Instance::Mesh { mesh_id, .. } = other.world.get(id) {
                    meshes.push(mesh_id);
                }
            }
        }
        meshes.sort_unstable();
        meshes.dedup();
        Ok(mcp!(
            "Merge opened: {path} terrain=yes meshes={}",
            meshes.len()
        ))
    }

    fn commit_merge(&mut self) -> Answer {
        let other = self.merging.take();
        let other = other.ok_or("No merge open, use MERGE_OPEN first")?;
        let [x, y] = offset(&self.view);
        let merged = self.document.merge(&other, [x, y]);
        Ok(mcp!(
            "Merge committed: patches={} instances={} offset={x},{y}",
            merged.patches,
            merged.instances
        ))
    }

    fn cancel_merge(&mut self) -> Answer {
        self.merging.take().ok_or("No merge open")?;
        Ok(mcp!("Merge cancelled"))
    }

    fn undo_command(&mut self) -> Answer {
        if !self.document.history.can_undo() {
            return Ok(mcp!("Nothing to undo"));
        }
        self.undo(1);
        Ok(mcp!("Success: undone"))
    }

    fn redo_command(&mut self) -> Answer {
        if !self.document.history.can_redo() {
            return Ok(mcp!("Nothing to redo"));
        }
        self.redo(1);
        Ok(mcp!("Success: redone"))
    }

    // Terrain

    fn set_terrain_height(&mut self, mut args: Scan) -> Answer {
        let height = args.int().ok_or_else(|| {
            "Invalid SET_TERRAIN_HEIGHT args. Usage: SET_TERRAIN_HEIGHT <h>".to_string()
        })?;
        let height = u16::try_from(height).map_err(|_| "height must be 0-65535".to_string())?;
        self.set_all_heights(height);
        Ok(mcp!("Success: Terrain height set to {height}"))
    }

    fn probe_terrain(&mut self, mut args: Scan) -> Answer {
        let [x, y] = args
            .floats()
            .ok_or("Invalid PROBE_TERRAIN args. Usage: PROBE_TERRAIN <x> <y>")?;
        let cell = |v: f32| f64::from(v.floor()) + 0.5;
        Ok(match self.document.smooth_height(cell(x), cell(y)) {
            Some(height) => mcp!("Terrain at {x:.1},{y:.1}: height={}", height.round()),
            None => mcp!("Terrain at {x:.1},{y:.1}: height=0 (No Patch)"),
        })
    }

    fn query_grid(&mut self, mut args: Scan) -> Answer {
        let help = "QUERY_TERRAIN_GRID <cx> <cy> <grid_w> <grid_h> <scale>";
        let read = |args: &mut Scan| Some((args.floats()?, args.ints()?, args.float()?));
        let ([cx, cy], [width, height], scale) = read(&mut args).ok_or_else(|| usage(help))?;
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return Err("Grid size must be 1-256 in each dimension".into());
        }
        if scale <= 0.0 {
            return Err("Scale must be positive".into());
        }
        let mut text = format!(
            "[TERRAIN_GRID_START] w={width} h={height} cx={cx:.2} cy={cy:.2} scale={scale:.2}\n"
        );
        let terrain = &self.document.terrain;
        for gy in 0..height {
            let row = (0..width).map(|gx| {
                let x = cx + (gx - width / 2) as f32 * scale;
                let y = cy + (gy - height / 2) as f32 * scale;
                let cell = Cell::at(x.floor() as i32, y.floor() as i32);
                match terrain.get(cell.patch[0], cell.patch[1]) {
                    Some(id) => {
                        let patch = terrain.patch(id);
                        let step = VISUAL_CELLS / HEIGHT_CELLS;
                        let height = patch.height[cell.v / step][cell.u / step];
                        format!("{},{height}", patch.visual[cell.v][cell.u] & 0xff)
                    }
                    None => "-1,0".into(),
                }
            });
            text += &row.collect::<Vec<_>>().join(" ");
            text.push('\n');
        }
        Ok(text + "[TERRAIN_GRID_END]")
    }

    fn query_height(&mut self, mut args: Scan) -> Answer {
        let [x, y] = args
            .floats::<2>()
            .ok_or_else(|| usage("QUERY_TERRAIN_HEIGHT <x> <y>"))?;
        let height = self.document.smooth_height(x.into(), y.into());
        let height =
            height.ok_or_else(|| format!("QUERY_TERRAIN_HEIGHT: no terrain at {x:.2} {y:.2}"))?;
        Ok(mcp!("QUERY_TERRAIN_HEIGHT: {x:.2} {y:.2} -> {height:.0}"))
    }

    fn set_cell_material(&mut self, mut args: Scan) -> Answer {
        let [x, y, material] = args
            .ints()
            .ok_or_else(|| usage("SET_CELL_MATERIAL <cell_x> <cell_y> <mat_id>"))?;
        let Cell { patch, u, v } = Cell::at(x, y);
        let id = self.document.terrain.get(patch[0], patch[1]);
        let id = id.ok_or_else(|| format!("No patch at cell {x},{y}"))?;
        let old = self.document.terrain.patch(id).visual[v][u];
        let new = Paint::Material(material as u8).apply(old);
        self.document
            .grouped(|document| document.edit_visuals(id, |visuals| visuals[v][u] = new));
        Ok(mcp!(
            "Success: cell {x},{y} mat {}->{}",
            old & 0xff,
            new & 0xff
        ))
    }

    fn cell_visual(&mut self, mut args: Scan) -> Answer {
        let [x, y] = args
            .ints()
            .ok_or_else(|| usage("GET_CELL_VISUAL <cell_x> <cell_y>"))?;
        let cell = Cell::at(x, y);
        let id = self.document.terrain.get(cell.patch[0], cell.patch[1]);
        let id = id.ok_or_else(|| format!("No patch at cell {x},{y}"))?;
        let patch = self.document.terrain.patch(id);
        let [hx, hy] = cell.corner();
        Ok(mcp!(
            "Cell {x},{y}: mat={} height={}",
            patch.visual[cell.v][cell.u] & 0xff,
            patch.height[hy][hx]
        ))
    }

    fn set_cells(&mut self, mut args: Scan) -> Answer {
        let help = "BATCH_SET_CELLS <mat_id> <N> <x1> <y1> ... <xN> <yN>";
        let (material, cells) = batch(&mut args).ok_or_else(|| usage(help))?;
        let paint = Paint::Material(material as u8);
        let mut count = 0;
        self.document.grouped(|document| {
            for ([x, y], cells) in by_patch(cells) {
                let Some(id) = document.terrain.get(x, y) else {
                    continue;
                };
                count += cells.len();
                document.edit_visuals(id, |visuals| {
                    for Cell { u, v, .. } in cells {
                        visuals[v][u] = paint.apply(visuals[v][u]);
                    }
                });
            }
        });
        Ok(mcp!("Success: set {count} cells to mat {}", material as u8))
    }

    fn raise_cells(&mut self, mut args: Scan) -> Answer {
        let help = "BATCH_ELEV_DELTA <delta_h> <N> <x1> <y1> ... <xN> <yN>";
        let (by, cells) = batch(&mut args).ok_or_else(|| usage(help))?;
        let mut count = 0;
        self.document.grouped(|document| {
            for ([x, y], cells) in by_patch(cells) {
                let Some(id) = document.terrain.get(x, y) else {
                    continue;
                };
                let mut corners: Vec<[usize; 2]> = cells.iter().map(Cell::corner).collect();
                corners.sort_unstable();
                corners.dedup();
                count += corners.len();
                document.edit_heights(id, |heights| {
                    for [hx, hy] in corners {
                        let height = i32::from(heights[hy][hx]) + by;
                        heights[hy][hx] = height.clamp(0, 0xffff) as u16;
                    }
                });
            }
        });
        Ok(mcp!("Success: elevated {count} vertices by {by}"))
    }

    fn stamp(&mut self, mut args: Scan) -> Answer {
        let help = "STAMP <x> <y> <radius> <alpha> <shape>";
        let read = |args: &mut Scan| Some((args.doubles()?, args.int()?));
        let ([x, y, radius, alpha], shape) = read(&mut args).ok_or_else(|| usage(help))?;
        check_radius(radius)?;
        if !(-0.5..=0.5).contains(&alpha) {
            return Err(format!("alpha must be -0.5 to 0.5, got {alpha:.3}"));
        }
        let shapes = [Shape::Gaussian, Shape::Square, Shape::Noise];
        let kind = usize::try_from(shape).ok().and_then(|i| shapes.get(i));
        let brush = Brush {
            shape: *kind.ok_or_else(|| {
                format!("shape must be 0-2 (0=Gaussian,1=Square,2=Noise), got {shape}")
            })?,
            radius: radius as f32,
            strength: alpha as f32,
            limit: None,
        };
        self.document.sculpt(&brush, x, y, &mut self.random);
        Ok(mcp!(
            "Success: stamped at {x:.2},{y:.2} radius={radius:.1} alpha={alpha:.3} shape={shape}"
        ))
    }

    fn smooth(&mut self, mut args: Scan, name: &str, done: &str, sign: f32) -> Answer {
        let [x, y, radius, strength] = args
            .doubles()
            .ok_or_else(|| usage(&format!("{name} <x> <y> <radius> <strength>")))?;
        check_radius(radius)?;
        if !(0.0..=1.0).contains(&strength) {
            return Err(format!("strength must be 0.0-1.0, got {strength:.3}"));
        }
        let brush = Brush {
            radius: radius as f32,
            strength: strength as f32 * sign,
            ..Brush::default()
        };
        self.document.smooth(&brush, x, y);
        Ok(mcp!(
            "Success: {done} at {x:.2},{y:.2} radius={radius:.1} strength={strength:.3}"
        ))
    }

    fn set_corner(&mut self, mut args: Scan) -> Answer {
        let [px, py, hx, hy, height] = args
            .ints()
            .ok_or_else(|| usage("SET_HEIGHT_CELL <px> <py> <hx> <hy> <height>"))?;
        let corners = 0..=HEIGHT_CELLS as i32;
        if !corners.contains(&hx) || !corners.contains(&hy) {
            return Err(format!("hx,hy must be 0-{HEIGHT_CELLS}, got {hx},{hy}"));
        }
        let new =
            u16::try_from(height).map_err(|_| format!("height must be 0-65535, got {height}"))?;
        let id = self.document.terrain.get(px, py);
        let id = id.ok_or_else(|| format!("No patch at {px},{py}"))?;
        let (u, v) = (hx as usize, hy as usize);
        let old = self.document.terrain.patch(id).height[v][u];
        self.document
            .edit_heights(id, |heights| heights[v][u] = new);
        Ok(mcp!(
            "Success: set height at patch {px},{py} cell {hx},{hy} from {old} to {new}"
        ))
    }

    fn flip_diagonal(&mut self, mut args: Scan) -> Answer {
        let [px, py, hx, hy] = args
            .ints()
            .ok_or_else(|| usage("FLIP_DIAG <px> <py> <hx> <hy>"))?;
        let cells = 0..HEIGHT_CELLS as i32;
        if !cells.contains(&hx) || !cells.contains(&hy) {
            let last = HEIGHT_CELLS - 1;
            return Err(format!("hx,hy must be 0-{last}, got {hx},{hy}"));
        }
        let id = self.document.terrain.get(px, py);
        let id = id.ok_or_else(|| format!("No patch at {px},{py}"))?;
        self.document
            .flip_diagonal(id, hx as usize + hy as usize * HEIGHT_CELLS);
        let diag = self.document.terrain.patch(id).diag;
        Ok(mcp!(
            "Success: flipped diag at patch {px},{py} cell {hx},{hy} diag=0x{diag:04x}"
        ))
    }

    fn add_patch(&mut self, mut args: Scan) -> Answer {
        let [x, y] = args
            .ints()
            .ok_or_else(|| usage("ADD_PATCH <px> <py> [height]"))?;
        let height = args.int().unwrap_or(0).clamp(0, 0xffff) as u16;
        if self.document.terrain.get(x, y).is_some() {
            return Err(format!("Patch already exists at {x},{y}"));
        }
        self.document.add_patch(x, y, height);
        Ok(mcp!("Success: added patch at {x},{y} height={height}"))
    }

    fn delete_patch(&mut self, mut args: Scan) -> Answer {
        let [x, y] = args.ints().ok_or_else(|| usage("DEL_PATCH <px> <py>"))?;
        let id = self.document.terrain.get(x, y);
        let id = id.ok_or_else(|| format!("No patch at {x},{y}"))?;
        self.document.delete_patch(id);
        Ok(mcp!("Success: deleted patch at {x},{y}"))
    }

    // Meshes and what is on the map

    fn place_mesh(&mut self, mut args: Scan) -> Answer {
        let read = |args: &mut Scan| Some((args.word()?.to_string(), args.floats()?));
        let (file, [x, y, z, scale]) = read(&mut args)
            .ok_or("Invalid PLACE_MESH args. Usage: PLACE_MESH <file> <x> <y> <z> <scale>")?;
        if file.contains("..") {
            return Err(format!(
                "PLACE_MESH rejected: mesh name contains '..': '{file}'"
            ));
        }
        let name = format!("{}.akm", file.trim_end_matches(".akm"));
        if self.document.library.mesh(&name).is_none() {
            return Err(format!("LoadMesh failed for '{file}'"));
        }
        let mut tm = IDENTITY;
        (tm[0], tm[5]) = (scale.into(), scale.into());
        tm[10] = f64::from(scale * HEIGHT_SCALE as f32);
        tm[12..15].copy_from_slice(&[x, y, z].map(f64::from));
        self.place(placing::mesh(&name, "MCP_Inst", tm, 0));
        Ok(mcp!(
            "Success: Placed mesh '{file}' at {x:.2} {y:.2} {z:.2} scale {scale:.2}"
        ))
    }

    fn place_axes(&mut self) -> Answer {
        const MESH: &str = "Cube.akm";
        if self.document.library.mesh(MESH).is_none() {
            return Err(format!(
                "Could not load assets/meshes/{MESH} for DEBUG_AXIS"
            ));
        }
        self.document.grouped(|document| {
            for (name, x, y) in [("O", 0.0, 0.0), ("X", 5.0, 0.0), ("Y", 0.0, 5.0)] {
                let mut tm = IDENTITY;
                tm[10] = HEIGHT_SCALE.into();
                (tm[12], tm[13]) = (x, y);
                document.add_instance(placing::mesh(MESH, &format!("DEBUG_AXIS_{name}"), tm, 0));
            }
            document.rebuild_world();
        });
        Ok(mcp!("Success: Spawned DEBUG_AXIS"))
    }

    fn bake(&mut self, mut args: Scan) -> Answer {
        let help = "BAKE_MESH_TO_TERRAIN <bake_height> <bake_material> <bake_vertex_colors> \
                    <overwrite_height> <overwrite_material> <solid_only> <ray_top> <material_id>";
        let mut bake = Bake::default();
        if !args.rest().is_empty() {
            let read = |args: &mut Scan| Some((args.ints::<6>()?, args.double()?, args.int()?));
            let (flags, ray_top, material) = read(&mut args).ok_or_else(|| usage(help))?;
            let [
                height,
                material_too,
                colors,
                over_height,
                over_material,
                solid,
            ] = flags.map(|flag| flag != 0);
            bake = Bake {
                height,
                material: material_too,
                vertex_colors: colors,
                overwrite_height: over_height,
                overwrite_material: over_material,
                solid_only: solid,
                ray_top,
                material_id: material.clamp(0, 255) as u8,
            };
        }
        let mut text = String::new();
        for coverage in self.document.bake(&bake) {
            let name = match coverage.name.as_str() {
                "" => "(unknown)",
                name => name,
            };
            text += &mcp!(
                "BakeCoverage: name={name} footprint={} above_baseline={} at_baseline={}\n",
                coverage.footprint,
                coverage.above_baseline,
                coverage.at_baseline
            );
        }
        text += &mcp!(
            "Success: baked meshes to terrain (height={} material={} vertex_colors={} \
             overwrite_height={} overwrite_material={} solid_only={} ray_top={:.1} material_id={})",
            u8::from(bake.height),
            u8::from(bake.material),
            u8::from(bake.vertex_colors),
            u8::from(bake.overwrite_height),
            u8::from(bake.overwrite_material),
            u8::from(bake.solid_only),
            bake.ray_top,
            bake.material_id
        );
        Ok(text)
    }

    /// The instance that a command names by its number.
    fn instance(&self, index: i32) -> Result<InstId, String> {
        self.listed(index)
            .map_err(|error| format!("Instance {error}"))
    }

    fn listed(&self, index: i32) -> Result<InstId, String> {
        let ids = self.document.world.listed_order();
        let found = usize::try_from(index).ok().and_then(|i| ids.get(i));
        found.copied().ok_or_else(|| {
            let last = ids.len() as i32 - 1;
            format!("index {index} out of range (0-{last})")
        })
    }

    fn list_instances(&self) -> String {
        let world = &self.document.world;
        let ids = world.listed_order();
        let mut text = mcp!("Instance List (Meshes only):\n");
        for (i, &id) in ids.iter().enumerate() {
            let data = world.get(id);
            let [x, y, z] = position(data);
            let name = display_name(data);
            text += &mcp!(" {i} {name} {x:.2} {y:.2} {z:.2}\n");
        }
        text + &mcp!("Total Mesh Instances: {}", ids.len())
    }

    fn delete_instance(&mut self, mut args: Scan) -> Answer {
        let index = args.int().ok_or_else(|| usage("DELETE_INSTANCE <idx>"))?;
        let id = self.instance(index)?;
        self.delete(id);
        Ok(mcp!("Success: deleted inst {index}"))
    }

    fn move_instance(&mut self, mut args: Scan) -> Answer {
        let read = |args: &mut Scan| Some((args.int()?, args.floats::<3>()?));
        let help = "MOVE_INSTANCE <idx> <dx> <dy> <dz>";
        let (index, by) = read(&mut args).ok_or_else(|| usage(help))?;
        let id = self.instance(index)?;
        let data = moved(self.document.world.get(id).clone(), by.map(f64::from));
        let [x, y, z] = position(&data);
        self.document.change_instance(id, data);
        Ok(mcp!("Success: moved inst {index} to {x:.2},{y:.2},{z:.2}"))
    }

    fn scale_instance(&mut self, mut args: Scan) -> Answer {
        let read = |args: &mut Scan| Some((args.int()?, args.floats::<3>()?));
        let help = "SCALE_INSTANCE <idx> <sx> <sy> <sz>";
        let (index, by) = read(&mut args).ok_or_else(|| usage(help))?;
        let id = self.instance(index)?;
        let mut data = self.document.world.get(id).clone();
        let Instance::Mesh { tm, .. } = &mut data else {
            return Err(format!("Cannot read transform for inst {index}"));
        };
        for (axis, by) in tm.chunks_mut(4).zip(by) {
            for value in &mut axis[..3] {
                *value *= f64::from(by);
            }
        }
        self.document.change_instance(id, data);
        Ok(mcp!("Success: scaled inst {index}"))
    }

    fn select_instance(&mut self, mut args: Scan) -> Answer {
        let index = args
            .int()
            .ok_or_else(|| usage("SELECT_INSTANCE <idx> [add]"))?;
        let id = self.listed(index)?;
        if args.int().unwrap_or(0) == 0 {
            self.selection.clear();
        }
        self.selection.insert(id);
        self.picked = Some(id);
        if let Instance::Mesh { mesh_id, .. } = self.document.world.get(id) {
            self.mesh = Some(mesh_id.clone());
        }
        Ok(mcp!("Success: selected instance {index}"))
    }

    fn list_selected(&self) -> String {
        let world = &self.document.world;
        let ids = world.listed_order();
        let mut text = String::new();
        for (i, id) in ids.iter().enumerate() {
            if self.selection.contains(id) {
                let data = world.get(*id);
                let [x, y, z] = position(data);
                let name = display_name(data);
                _ = writeln!(text, "  {i}\t{name}\t{x:.2},{y:.2},{z:.2}");
            }
        }
        text + &mcp!("Selected: {} of {}", self.selection.len(), ids.len())
    }

    fn list_footprints(&self, mut args: Scan) -> String {
        let cx = args.float().unwrap_or(0.0);
        let cy = args.float().unwrap_or(0.0);
        let width = args.int().unwrap_or(48).clamp(1, 256);
        let height = args.int().unwrap_or(24).clamp(1, 256);
        let scale = args.float().unwrap_or(16.0).max(1.0);
        let smallest = args.float().unwrap_or(16.0);
        let half = [width, height].map(|cells| (cells / 2) as f32 * scale);
        let world = &self.document.world;
        let mut lines = Vec::new();
        for id in world.listed_order() {
            let [x0, x1, y0, y1, ..] = world.bbox(id);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let is_large = dx > 0.0 && dy > 0.0 && (dx >= smallest || dy >= smallest);
            let is_near = x1 >= cx - half[0]
                && x0 <= cx + half[0]
                && y1 >= cy - half[1]
                && y0 <= cy + half[1];
            if is_large && is_near {
                let name = display_name(world.get(id));
                lines.push(mcp!("{name} {x0:.2} {x1:.2} {y0:.2} {y1:.2}\n"));
            }
        }
        mcp!(
            "[MESH_FOOTPRINTS_START] count={} cx={cx:.2} cy={cy:.2} scale={scale:.2} \
             min_size={smallest:.2}\n{}[MCP] [MESH_FOOTPRINTS_END]",
            lines.len(),
            lines.concat()
        )
    }

    fn list_meshes(&self) -> String {
        let names = self.mesh_names();
        let mut text = mcp!("Mesh List:\n");
        for (i, name) in names.iter().enumerate() {
            let mesh = self.document.library.mesh(name);
            let faces = mesh.map_or(0, |mesh| mesh.faces.len());
            text += &mcp!(" {i} {name} faces={faces}\n");
        }
        text + &mcp!("Total Meshes: {}", names.len())
    }

    /// The meshes as JSON.
    fn dump_meshes(&self) -> String {
        let world = &self.document.world;
        let mut entries = Vec::new();
        for id in world.listed_order() {
            let Instance::Mesh { mesh_id, tm, .. } = world.get(id) else {
                continue;
            };
            let length = |axis: usize| {
                let v = &tm[axis * 4..axis * 4 + 3];
                (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
            };
            entries.push(format!(
                "    {{\n      \"id\": \"{}\",\n      \"name\": \"mesh\",\n      \"asset\": {},\n      \
                 \"pos\": [{:.2}, {:.2}, {:.2}],\n      \"rot\": [0.0, 0.0, 0.0],\n      \
                 \"scale\": [{:.2}, {:.2}, {:.2}]\n    }}",
                id.0,
                json(mesh_id),
                tm[12],
                tm[13],
                tm[14],
                length(0),
                length(1),
                length(2)
            ));
        }
        format!(
            "[MATRIX_START]\n{{\n  \"schema_version\": \"matrix-v1\",\n  \"meshes\": [\n{}\n  ],\n  \
             \"mesh_count\": {},\n  \"sprites\": [],\n  \"sprite_count\": 0\n}}\n[MATRIX_END]",
            entries.join(",\n"),
            entries.len()
        )
    }

    /// Whether a mesh only has colors that the palette of the game can show.
    fn check_colors(&self, args: Scan) -> Answer {
        let path = self.inside_base("PICOCAD_PALETTE", args.rest())?;
        let shown = path.display();
        let text = std::fs::read_to_string(&path)
            .map_err(|_| format!("PICOCAD_PALETTE: cannot open '{shown}'"))?;
        let mesh = Mesh::parse(&text)
            .ok_or_else(|| format!("PICOCAD_PALETTE: no vertices in '{shown}'"))?;
        let is_safe = |&&value: &&u8| value % 51 == 0;
        let count = mesh.vertices.len();
        let bad = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.color.iter().filter(is_safe).count() < 3)
            .count();
        Ok(if bad == 0 {
            mcp!("PICOCAD_PALETTE: {count} verts, SAFE_LEVELS clean")
        } else {
            mcp!(
                "PICOCAD_PALETTE: {count} verts, {bad} outside SAFE_LEVELS ({}%)",
                100 * bad / count
            )
        })
    }

    /// A path of an argument, relative to the folder that has `assets`.
    fn inside_base(&self, command: &str, path: &str) -> Result<PathBuf, String> {
        if path.is_empty() {
            return Err(format!("{command}: missing path argument"));
        }
        if path.contains("..") {
            return Err(format!(
                "{command} rejected: path contains \"..\": '{path}'"
            ));
        }
        Ok(self.base().join(path))
    }

    /// Make a mesh of a model of Picocad.
    fn convert_picocad(&self, args: Scan) -> Answer {
        const NAME: &str = "PICOCAD_CONVERT";
        let (from, to) = args
            .rest()
            .split_once("--output")
            .filter(|(from, to)| !from.trim().is_empty() && !to.trim().is_empty())
            .ok_or("PICOCAD_CONVERT: --output <akm_path> required")?;
        let from = self.inside_base(NAME, from.trim())?;
        let to = self.inside_base(NAME, to.trim())?;
        let python = std::env::var("PYTHON").unwrap_or_else(|_| "python3".into());
        let status = std::process::Command::new(&python)
            .arg(self.base().join("scripts/picocad_to_akm.py"))
            .arg(from)
            .arg("--output")
            .arg(&to)
            .stdout(std::process::Stdio::null())
            .status()
            .map_err(|error| format!("{NAME}: {python}: {error}"))?;
        if !status.success() {
            return Err(format!("{NAME}: {python} {status}"));
        }
        if !to.is_file() {
            return Err(format!(
                "{NAME}: output file not created at {}",
                to.display()
            ));
        }
        Ok(mcp!("{NAME}: Success: {}", to.display()))
    }

    // Sprites

    /// Read a sprite of the library or any other file. Returns its name on maps.
    pub fn read_sprite(&mut self, path: &str) -> Result<String, String> {
        let library = &mut self.document.content.library;
        if !Path::new(path).is_absolute() {
            let known = library.sprite(path).is_some();
            return known.then(|| path.to_string()).ok_or_else(|| {
                let assets = library.root().unwrap_or(Path::new("")).display();
                format!("LoadSprite failed for '{assets}/sprites/{path}'")
            });
        }
        let name = Path::new(path).file_name().and_then(|name| name.to_str());
        let sprite = std::fs::read(path)
            .ok()
            .and_then(|bytes| Sprite::parse(&bytes));
        let (Some(name), Some(sprite)) = (name, sprite) else {
            return Err(format!("LoadSprite failed for '{path}'"));
        };
        library.insert_sprite(name, sprite);
        Ok(name.into())
    }

    fn load_sprite(&mut self, args: Scan) -> Answer {
        if args.rest().is_empty() {
            return Err("Invalid LOAD_SPRITE args. Usage: LOAD_SPRITE <path>".into());
        }
        let name = self.read_sprite(args.rest())?;
        self.set_sprite(Some(name.clone()));
        Ok(mcp!("Success: Loaded sprite '{name}'"))
    }

    fn activate_sprite(&mut self, args: Scan) -> Answer {
        if args.rest().is_empty() {
            return Err(
                "Invalid SET_ACTIVE_SPRITE args. Usage: SET_ACTIVE_SPRITE <name|path>".into(),
            );
        }
        let name = self
            .read_sprite(args.rest())
            .map_err(|_| format!("Could not activate sprite '{}'", args.rest()))?;
        self.set_sprite(Some(name.clone()));
        Ok(mcp!("Success: Active sprite set to '{name}'"))
    }

    fn place_sprite(&mut self, mut args: Scan) -> Answer {
        let read = |args: &mut Scan| Some((args.word()?.to_string(), args.floats()?));
        let (path, [x, y, z, yaw]) = read(&mut args).ok_or(
            "Invalid PLACE_SPRITE args. Usage: PLACE_SPRITE <path> <x> <y> <z> <yaw> [anim] [frame]",
        )?;
        let name = self.read_sprite(&path)?;
        self.set_sprite(Some(name.clone()));
        let (anim, frame) = self.put_sprite(&name, [x, y, z], yaw, args)?;
        Ok(mcp!(
            "Success: Placed sprite '{name}' at {x:.2} {y:.2} {z:.2} yaw {yaw:.2} anim {anim} \
             frame {frame}"
        ))
    }

    fn place_active_sprite(&mut self, mut args: Scan, relative: bool) -> Answer {
        let [mut x, mut y, mut z, yaw] = args.floats().ok_or_else(|| {
            let (name, axis) = if relative { ("_REL", "d") } else { ("", "") };
            let name = format!("PLACE_SPRITE_ACTIVE{name}");
            format!(
                "Invalid {name} args. Usage: {name} <{axis}x> <{axis}y> <{axis}z> <yaw> [anim] [frame]"
            )
        })?;
        let name = self
            .sprite
            .clone()
            .ok_or("No active sprite loaded. Use LOAD_SPRITE first.")?;
        if relative {
            let [px, py, pz] = self.view.pos;
            (x, y, z) = (px + x, py + y, pz + z);
        }
        let (anim, frame) = self.put_sprite(&name, [x, y, z], yaw, args)?;
        let end = if relative { " (relative)" } else { "" };
        Ok(mcp!(
            "Success: Placed active sprite at {x:.2} {y:.2} {z:.2} yaw {yaw:.2} anim {anim} \
             frame {frame}{end}"
        ))
    }

    /// Returns the animation and the frame that were chosen.
    fn put_sprite(
        &mut self,
        name: &str,
        at: [f32; 3],
        yaw: f32,
        mut args: Scan,
    ) -> Result<(i32, i32), String> {
        let sprite = self.document.library.sprite(name);
        let sprite = sprite.ok_or_else(|| format!("Failed to place sprite '{name}'"))?;
        let known = self.sprite_placing.get(name).copied();
        let mut placing = known.unwrap_or_else(|| SpritePlacing::of(&sprite));
        (placing.random_anim, placing.random_frame) = (false, false);
        (placing.yaw, placing.random_yaw) = (yaw, false);
        let choose = |given: Option<i32>, usual: i32, count: usize| {
            let chosen = given.filter(|&value| value >= 0).unwrap_or(usual);
            if (0..count as i32).contains(&chosen) {
                chosen
            } else {
                0
            }
        };
        let (anim, frame) = (args.int(), args.int());
        placing.anim = choose(anim, placing.anim, sprite.anims.len());
        placing.frame = choose(frame, placing.frame, sprite.anims[placing.anim as usize]);
        let instance = placing.instance(name, &sprite, at.map(f64::from), &mut self.random);
        self.place(instance);
        Ok((placing.anim, placing.frame))
    }

    fn list_sprites(&self) -> String {
        let names = self.sprite_names();
        let mut text = mcp!("Sprite List:\n");
        for (i, name) in names.iter().enumerate() {
            let Some(sprite) = self.document.library.sprite(name) else {
                text += &mcp!(" {i} {name} damaged\n");
                continue;
            };
            let columns: usize = sprite.anims.iter().sum();
            text += &mcp!(
                " {i} {name} angles={} anims={} frames={} projs={}\n",
                sprite.angles,
                sprite.anims.len(),
                columns * sprite.projections * sprite.angles,
                sprite.projections
            );
        }
        text + &mcp!("Total Sprites: {}", names.len())
    }

    // Generators of enemies and pins

    fn place_enemies(&mut self, mut args: Scan) -> Answer {
        let help = "PLACE_ENEMYGEN x y z [alive rmin rmax armor helmet shield sword crossbow]";
        let pos = args.floats().ok_or_else(|| usage(help))?;
        let mut generator = EnemyGenerator {
            pos,
            ..self.generator
        };
        for value in [
            &mut generator.alive_max,
            &mut generator.revive_min,
            &mut generator.revive_max,
            &mut generator.armor,
            &mut generator.helmet,
            &mut generator.shield,
            &mut generator.sword,
            &mut generator.crossbow,
        ] {
            match args.int() {
                Some(given) => *value = given,
                None => break,
            }
        }
        let generator = placing::generator(generator);
        self.place_generator(generator);
        let [x, y, z] = pos;
        Ok(mcp!(
            "Success: placed enemygen at {x:.1},{y:.1},{z:.1} alive_max={}",
            generator.alive_max
        ))
    }

    fn list_generators(&self) -> String {
        let mut text = mcp!("EnemyGen List:\n");
        for (i, g) in self.document.generators.iter().enumerate() {
            let [x, y, z] = g.pos;
            text += &mcp!(
                " {i} pos={x:.1},{y:.1},{z:.1} alive={} revive={}-{} armor={} helmet={} shield={} \
                 sword={} crossbow={}\n",
                g.alive_max,
                g.revive_min,
                g.revive_max,
                g.armor,
                g.helmet,
                g.shield,
                g.sword,
                g.crossbow
            );
        }
        text + &mcp!("Total EnemyGens: {}", self.document.generators.len())
    }

    fn delete_enemies(&mut self, mut args: Scan) -> Answer {
        let index = args.int().ok_or_else(|| usage("DELETE_ENEMYGEN <idx>"))?;
        let found = usize::try_from(index)
            .ok()
            .filter(|&i| i < self.document.generators.len());
        let i = found.ok_or_else(|| format!("EnemyGen index {index} out of range"))?;
        self.delete_generator(i);
        Ok(mcp!("Success: deleted enemygen {index}"))
    }

    fn place_pin(&mut self, mut args: Scan) -> Answer {
        let pos = args
            .floats()
            .ok_or_else(|| usage("PLACE_MARKER <x> <y> <z>"))?;
        let id = self.next_pin;
        self.next_pin += 1;
        self.pins.push(Pin { id, pos });
        let [x, y, z] = pos;
        Ok(mcp!("Success: Marker {id} at {x:.2},{y:.2},{z:.2}"))
    }

    fn list_pins(&self) -> String {
        let mut text = String::new();
        for Pin { id, pos: [x, y, z] } in &self.pins {
            text += &mcp!("Marker {id}: {x:.2},{y:.2},{z:.2}\n");
        }
        text + &mcp!("Total Markers: {}", self.pins.len())
    }

    fn delete_pin(&mut self, mut args: Scan) -> Answer {
        let id = args.int().ok_or_else(|| usage("DELETE_MARKER <id>"))?;
        let found = self.pins.iter().position(|pin| pin.id == id);
        self.pins
            .remove(found.ok_or_else(|| format!("Marker {id} not found"))?);
        Ok(mcp!("Success: Deleted marker {id}"))
    }

    // View

    fn set_grid(&mut self, mut args: Scan) -> Answer {
        let alpha = args.float();
        self.grid = alpha.ok_or("Invalid SET_GRID args. Usage: SET_GRID <alpha>")?;
        Ok(mcp!("Success: Grid alpha set to {:.2}", self.grid))
    }

    fn set_overview(&mut self, mut args: Scan) -> Answer {
        let on = args
            .int()
            .ok_or("Invalid SET_TERRAIN_OVERVIEW args. Usage: SET_TERRAIN_OVERVIEW 0|1")?;
        self.overview = on != 0;
        let state = if self.overview { "enabled" } else { "disabled" };
        Ok(mcp!("Success: Terrain overview {state}"))
    }

    fn camera_text(&self) -> String {
        let [x, y, z] = self.view.pos;
        format!(
            "pos={x:.2},{y:.2},{z:.2} yaw={:.2} pitch={:.2} font_size={:.3}",
            self.view.yaw, self.view.pitch, self.view.zoom
        )
    }

    fn move_camera(&mut self, [x, y, z, yaw, pitch]: [f32; 5]) -> String {
        self.view.pos = [x, y, z];
        self.view.yaw = yaw;
        self.view.set_pitch(pitch);
        self.camera_text()["pos=".len()..].into()
    }

    fn set_camera(&mut self, mut args: Scan) -> Answer {
        let to = args
            .floats()
            .ok_or("Invalid SET_CAMERA args. Usage: SET_CAMERA <x> <y> <z> <yaw> <pitch>")?;
        Ok(mcp!("Success: Camera set to {}", self.move_camera(to)))
    }

    fn set_camera_view(&mut self, mut args: Scan) -> Answer {
        let [x, y, z, yaw, pitch, zoom] = args.floats().ok_or(
            "Invalid SET_CAMERA_VIEW args. Usage: SET_CAMERA_VIEW <x> <y> <z> <yaw> <pitch> \
             <font_size>",
        )?;
        self.view.set_zoom(zoom);
        let text = self.move_camera([x, y, z, yaw, pitch]);
        Ok(mcp!("Success: Camera view set to {text}"))
    }

    fn look_down(&mut self, mut args: Scan, window: &dyn Window) -> Answer {
        let mode = args.word().ok_or(
            "SET_TOPDOWN_VIEW requires mode. Usage: SET_TOPDOWN_VIEW FULL | BBOX min_x min_y \
             max_x max_y",
        )?;
        let area = match mode {
            "FULL" => extent(&self.document),
            "BBOX" => {
                let area = args.floats();
                Some(area.ok_or("SET_TOPDOWN_VIEW BBOX requires min_x min_y max_x max_y")?)
            }
            _ => {
                return Err(format!(
                    "Unknown SET_TOPDOWN_VIEW mode '{mode}'. Use FULL or BBOX min_x min_y max_x max_y"
                ));
            }
        };
        let size = window.size();
        if let Some(area) = area {
            self.show_area(area, size);
        }
        let [x, y, z] = self.view.pos;
        Ok(mcp!(
            "SET_TOPDOWN_VIEW: pos=({x:.1},{y:.1},{z:.1}) pitch={:.1} yaw={:.1} font_size={:.3} \
             viewport={:.0}x{:.0}",
            self.view.pitch,
            self.view.yaw,
            self.view.zoom,
            size[0],
            size[1]
        ))
    }

    /// Look at a part of the map from above and get ready to build at its height.
    pub fn show_area(&mut self, area: [f32; 4], size: [f32; 2]) {
        self.view.look_down(area, size, &self.document);
        let patch = [0, 1].map(|i| (self.view.pos[i] / VISUAL_CELLS as f32).floor() as i32);
        if let Some(height) = middle_height(&self.document, patch[0], patch[1]) {
            self.set_probe_below(height.into());
        }
    }

    /// Open the satellite image of a place and look at it from above.
    fn satellite_view(&mut self, mut args: Scan) -> Answer {
        let projection = self
            .projection
            .ok_or("no OSM projection loaded (terrain_metadata.json missing)")?;
        let [x, y] = args
            .doubles()
            .unwrap_or([0, 1].map(|i| f64::from(self.view.pos[i])));
        self.move_camera([x as f32, y as f32, 1300.0, 12.0, 90.0]);
        self.view.set_zoom(0.431);
        let script = self.base().join("scripts/pipeline/satellite_view.py");
        std::process::Command::new("python3")
            .arg(&script)
            .args([
                "--world",
                &format!("{x:.1}"),
                &format!("{y:.1}"),
                "--bounds",
            ])
            .stdout(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("{}: {error}", script.display()))?;
        let [lat, lon] = projection.on_earth(x, y);
        Ok(mcp!(
            "SATELLITE_VIEW: {lat:.7}, {lon:.7} (world {x:.1}, {y:.1}) camera set to top-down"
        ))
    }

    fn set_weather(&mut self, mut args: Scan) -> String {
        match args.int() {
            Some(state @ 0..=3) => {
                self.weather = state;
                mcp!("OK weather={state}")
            }
            _ => mcp!("ERR SET_WEATHER <0-3>"),
        }
    }

    fn project_labels(&self, mut args: Scan) -> String {
        let mut side = |usual: f32| args.float().filter(|&v| v > 0.0).unwrap_or(usual);
        let size = [side(1600.0), side(1200.0)];
        let [x, y, z] = self.view.pos;
        let mut text = mcp!(
            "[PROJECT_MARKER_LABELS_START] camera={x:.2} {y:.2} {z:.2} yaw={:.2} pitch={:.2} \
             font_size={:.3} display={:.0}x{:.0}\n",
            self.view.yaw,
            self.view.pitch,
            self.view.zoom,
            size[0],
            size[1]
        );
        let (mut labeled, mut projected) = (0, 0);
        for marker in &self.document.markers {
            let Some(label) = marker_label(marker) else {
                continue;
            };
            labeled += 1;
            let at = marker_position(&self.document, marker);
            let screen = self.view.project(size, at);
            projected += i32::from(screen.is_some());
            let [sx, sy] = screen.unwrap_or_default();
            text += &mcp!(
                "marker name={} label=\"{label}\" world={:.1},{:.1},{:.1} screen={sx:.1},{sy:.1} \
                 visible={}\n",
                marker.name,
                at[0],
                at[1],
                at[2],
                i32::from(screen.is_some())
            );
        }
        text + &mcp!(
            "[PROJECT_MARKER_LABELS_END] total={} labeled={labeled} projected={projected}",
            self.document.markers.len()
        )
    }

    // Materials

    fn dump_materials(&self, mut args: Scan) -> String {
        let mut ids: Vec<i32> = std::iter::from_fn(|| args.int()).collect();
        if ids.is_empty() {
            ids = (0..256).collect();
        }
        let entries = ids.iter().filter_map(|&id| {
            let material = self.document.materials.get(usize::try_from(id).ok()?)?;
            let rows = material.cells.iter().enumerate().map(|(elevation, row)| {
                let cells = row.iter().enumerate().map(|(shade, cell)| {
                    let [fr, fg, fb] = cell.fg;
                    let [br, bg, bb] = cell.bg;
                    let glyph = char::from(cell.gl);
                    let is_text = glyph == ' ' || glyph.is_ascii_graphic();
                    let glyph = json(&if is_text { glyph } else { '?' }.to_string());
                    format!(
                        "            {{\"col\": {shade}, \"fg\": [{fr},{fg},{fb}], \
                         \"bg\": [{br},{bg},{bb}], \"glyph\": {}, \"glyph_char\": {glyph}, \
                         \"flags\": {}}}",
                        cell.gl, cell.flags
                    )
                });
                format!(
                    "        {{\n          \"elevation\": {elevation},\n          \"cells\": [\n{}\n          \
                     ]\n        }}",
                    cells.collect::<Vec<_>>().join(",\n")
                )
            });
            Some(format!(
                "    {{\n      \"id\": {id},\n      \"mode\": 0,\n      \"shade\": [\n{}\n      ]\n    }}",
                rows.collect::<Vec<_>>().join(",\n")
            ))
        });
        format!(
            "{{\n  \"materials\": [\n{}\n  ]\n}}",
            entries.collect::<Vec<_>>().join(",\n")
        )
    }

    fn material_index(&self, args: &mut Scan, command: &str) -> Result<usize, String> {
        let id = args.int().and_then(|id| usize::try_from(id).ok());
        id.filter(|&id| id < self.document.materials.len())
            .ok_or_else(|| usage(&format!("{command} <material_id>")))
    }

    fn apply_preset(&mut self, mut args: Scan) -> Answer {
        let help = "FL4131_APPLY_EXTENDED_PRESET <material_id> <preset_index>";
        let [material, index] = args.ints().ok_or_else(|| usage(help))?;
        let missing = self
            .document
            .apply_glyph_preset(material as usize, index as usize)
            .err();
        if let Some(missing) = missing {
            return Err(format!(
                "FL4131 preset apply failed material={material} preset={index} \
                 first_missing={missing}"
            ));
        }
        let preset = &PRESETS[index as usize];
        Ok(mcp!(
            "FL4131 preset applied material={material} preset_index={index} family={} name={} \
             count={}",
            preset.material,
            preset.name,
            preset.glyphs.len()
        ))
    }

    fn preset_tooltip(&self, mut args: Scan) -> Answer {
        let index = args.int().and_then(|index| usize::try_from(index).ok());
        let index = index
            .filter(|&index| index < PRESETS.len())
            .ok_or_else(|| usage("FL4131_DUMP_EXTENDED_PRESET_TOOLTIP <preset_index>"))?;
        let missing = self.document.missing_glyph(&PRESETS[index]);
        Ok(mcp!(
            "FL4131_PRESET_TOOLTIP index={index} admitted={} text={}",
            i32::from(missing.is_none()),
            PRESETS[index].tooltip(missing).replace('\n', "|")
        ))
    }

    fn list_presets(&self) -> String {
        let mut text = mcp!("FL4131_PRESETS_START count={}\n", PRESETS.len());
        for (i, preset) in PRESETS.iter().enumerate() {
            let missing = self.document.missing_glyph(preset);
            text += &mcp!(
                "FL4131_PRESET index={i} family={} name={} admitted={} first_missing={} count={}\n",
                preset.material,
                preset.name,
                i32::from(missing.is_none()),
                missing.unwrap_or(u32::MAX),
                preset.glyphs.len()
            );
        }
        text + &mcp!("FL4131_PRESETS_END")
    }

    fn dump_glyphs(&self, mut args: Scan) -> Answer {
        let id = self.material_index(&mut args, "FL4131_DUMP_MATERIAL_GLYPHS")?;
        let material = &self.document.materials[id];
        Ok(mcp!(
            "FL4131_MATERIAL_GLYPHS {{\"material_id\":{id},\"glyph_ids\":{},\"fallback_bytes\":{}}}",
            table(|row, shade| material.glyph(row, shade)),
            table(|row, shade| material.cells[row][shade].gl.into())
        ))
    }

    fn dump_preview(&self, mut args: Scan) -> Answer {
        let id = self.material_index(&mut args, "FL4131_DUMP_MATERIAL_PREVIEW_RESOLVE")?;
        let material = &self.document.materials[id];
        let (mut extended, mut covered, mut unknown, mut changed) = (0, 0, 0, 0);
        let preview = table(|row, shade| {
            let plain = material.cells[row][shade].gl;
            if material.extended[row][shade] == 0 {
                return plain.into();
            }
            extended += 1;
            let shown = self.document.shown_glyph(material.extended[row][shade]);
            covered += i32::from(shown.is_some());
            unknown += i32::from(shown.is_none());
            let shown = shown.unwrap_or(b'!');
            changed += i32::from(shown != plain);
            shown.into()
        });
        Ok(mcp!(
            "FL4131_MATERIAL_PREVIEW_RESOLVE {{\"material_id\":{id},\"preview_glyphs\":{preview},\
             \"fallback_bytes\":{},\"extended_cells\":{extended},\"coverage_cells\":{covered},\
             \"diagnostic_cells\":{unknown},\"display_not_fallback\":{changed}}}",
            table(|row, shade| material.cells[row][shade].gl.into())
        ))
    }

    /// Check that extended glyphs can be used on materials and undone, on a map of its own.
    fn prove_extended_glyphs(&self) -> String {
        const MATERIAL: usize = 1;
        const NOT_ADMITTED: u32 = 768;
        let library = self.document.library.root();
        let library = library.map_or_else(Default::default, crate::assets::Library::new);
        let mut document = Document::new(library);
        let original = document.materials[MATERIAL];
        let loaded = !document.manifest.is_empty();
        let admitted = loaded
            && PRESETS
                .iter()
                .all(|preset| document.missing_glyph(preset).is_none());
        let rejected = loaded && !document.manifest.admits(NOT_ADMITTED);
        let applied = PRESETS.iter().enumerate().all(|(index, preset)| {
            document.apply_glyph_preset(MATERIAL, index).is_ok()
                && (0..16).all(|shade| {
                    let glyph = preset.glyphs[shade * preset.glyphs.len() / 16];
                    document.materials[MATERIAL].glyph(0, shade) == glyph
                })
        });
        let last = document.materials[MATERIAL];
        while document.history.can_undo() {
            document.undo(0);
        }
        let undone = document.materials[MATERIAL] == original;
        while document.history.can_redo() {
            document.redo(0);
        }
        let redone = document.materials[MATERIAL] == last;
        let pass = admitted && rejected && applied && undone && redone;
        format!(
            "[FL4131_ASCIIID_PROOF_START]\n{{\n  \
             \"schema\": \"fl4131_asciiid_extended_material_roundtrip.v1\",\n  \
             \"verdict\": \"{}\",\n  \"manifest_loaded\": {loaded},\n  \
             \"preset_catalog_admitted_all\": {admitted},\n  \
             \"all_preset_apply_passed\": {applied},\n  \"applied_preset_count\": {},\n  \
             \"rejected_unlisted_glyph_768\": {rejected},\n  \"undo_restored\": {undone},\n  \
             \"redo_restored\": {redone}\n}}\n[FL4131_ASCIIID_PROOF_END]",
            if pass { "PASS" } else { "FAIL" },
            PRESETS.len()
        )
    }

    fn render(&self, window: &mut dyn Window) -> Answer {
        const SIZE: [usize; 2] = [160, 90];
        let cells = window.render(self, SIZE).ok_or(NEEDS_WINDOW)?;
        Ok(format!(
            "[RENDER_DATA_START] w={} h={} format=b64\n{}\n[RENDER_DATA_END]",
            SIZE[0],
            SIZE[1],
            base64(cells.as_flattened())
        ))
    }
}

const NEEDS_WINDOW: &str = "this command needs the window of the editor";

fn ask(window: &mut dyn Window, request: Request) -> Result<(), String> {
    let accepted = window.request(request);
    accepted.then_some(()).ok_or_else(|| NEEDS_WINDOW.into())
}

fn display_name(data: &Instance) -> &str {
    match data {
        Instance::Mesh { inst_name, .. } if !inst_name.is_empty() => inst_name,
        _ => "???",
    }
}

fn check_radius(radius: f64) -> Result<(), String> {
    let is_good = (1.0..=200.0).contains(&radius);
    is_good
        .then_some(())
        .ok_or_else(|| format!("radius must be 1-200, got {radius:.1}"))
}

/// The value and the cells of a command for many cells.
fn batch(args: &mut Scan) -> Option<(i32, Vec<Cell>)> {
    let [value, count] = args.ints()?;
    if !(1..=LONGEST_BATCH).contains(&count) {
        return None;
    }
    let cells = (0..count).map_while(|_| args.ints().map(|[x, y]| Cell::at(x, y)));
    Some((value, cells.collect()))
}

/// The cells of each patch, with the patches in the order in which they come first.
fn by_patch(cells: Vec<Cell>) -> Vec<([i32; 2], Vec<Cell>)> {
    let mut patches: Vec<([i32; 2], Vec<Cell>)> = Vec::new();
    let mut places = std::collections::HashMap::new();
    for cell in cells {
        let place = *places.entry(cell.patch).or_insert_with(|| {
            patches.push((cell.patch, Vec::new()));
            patches.len() - 1
        });
        patches[place].1.push(cell);
    }
    patches
}

fn read_clicks<const N: usize>(
    args: &mut Scan,
    name: &str,
    help: &str,
) -> Result<[i32; N], String> {
    let clicks = args
        .ints()
        .ok_or_else(|| format!("{name} requires {help}"))?;
    if clicks
        .iter()
        .any(|v: &i32| v.unsigned_abs() > FARTHEST_CLICK as u32)
    {
        return Err(format!(
            "{name} coordinates out of bounds max_abs={FARTHEST_CLICK}"
        ));
    }
    Ok(clicks)
}

fn click(mut args: Scan, window: &mut dyn Window) -> Answer {
    let [x, y] = read_clicks(&mut args, "RUN_MOUSE_CLICK_PROBE", "x y")?;
    ask(window, Request::Click([x, y]))?;
    Ok(mcp!("RUN_MOUSE_CLICK_PROBE queued x={x} y={y}"))
}

fn drag(mut args: Scan, window: &mut dyn Window, command: &str, name: &str) -> Answer {
    let [x0, y0, x1, y1] = read_clicks(&mut args, command, "x0 y0 x1 y1 steps")?;
    let steps = args
        .int()
        .ok_or_else(|| format!("{command} requires x0 y0 x1 y1 steps"))?
        .clamp(1, 20000);
    ask(
        window,
        Request::Drag {
            from: [x0, y0],
            to: [x1, y1],
            steps,
        },
    )?;
    Ok(mcp!(
        "{name}: queued raw_events={} start=({x0},{y0}) end=({x1},{y1}) steps={steps}",
        steps + 3
    ))
}

fn capture(args: Scan, window: &mut dyn Window, command: &str) -> Answer {
    let path = args.rest();
    if path.is_empty() {
        let (kind, example) = if command == "CAPTURE_FRAME" {
            ("path", "/path/to/output.ppm")
        } else {
            ("directory path", "<dir>")
        };
        return Err(format!(
            "{command} requires {kind}. Usage: {command} {example}"
        ));
    }
    let folder = PathBuf::from(path);
    let request = match command {
        "CAPTURE_FRAME" => Request::Capture(folder),
        "CAPTURE_UI_FRAME" => Request::CaptureWindow(folder),
        _ => Request::CaptureMap {
            folder,
            quit: command == "CAPTURE_CLEAN_FRAME_AND_QUIT",
        },
    };
    ask(window, request)?;
    Ok(mcp!("{command} queued: {path}"))
}

fn rect_text(prefix: &str, rect: Option<Rect>) -> String {
    let [x0, y0, x1, y1] = rect.unwrap_or_default();
    format!(
        "{prefix}valid={} {prefix}x0={x0} {prefix}y0={y0} {prefix}x1={x1} {prefix}y1={y1}",
        i32::from(rect.is_some())
    )
}

fn list_preset_buttons(window: &dyn Window) -> String {
    let panel = window.glyph_panel();
    let mut text = mcp!(
        "FL4131_PRESET_UI_RECTS_START count={} sidebar_tab={} extended_frames={}\n",
        PRESETS.len(),
        panel.tab,
        panel.frames
    );
    for (i, preset) in PRESETS.iter().enumerate() {
        text += &mcp!(
            "FL4131_PRESET_UI_RECT index={i} family={} name={} {}\n",
            preset.material,
            preset.name,
            rect_text("", panel.presets.get(i).copied().flatten())
        );
    }
    text + &mcp!("FL4131_PRESET_UI_RECTS_END")
}

fn list_picker_buttons(window: &dyn Window) -> String {
    let panel = window.glyph_panel();
    let (glyph, first) = panel.first_glyph.unzip();
    mcp!(
        "FL4131_EXTENDED_PICKER_UI_RECTS sidebar_tab={} extended_frames={} first_glyph_id={} {} {}",
        panel.tab,
        panel.frames,
        glyph.unwrap_or(u32::MAX),
        rect_text("first_", first),
        rect_text("fill_", panel.fill)
    )
}

/// The numbers of all cells of a material as JSON.
fn table(mut value: impl FnMut(usize, usize) -> u32) -> String {
    let rows = (0..4).map(|row| {
        let cells: Vec<String> = (0..16).map(|shade| value(row, shade).to_string()).collect();
        format!("[{}]", cells.join(","))
    });
    format!("[{}]", rows.collect::<Vec<_>>().join(","))
}

fn json(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(DIGITS[(bits >> (18 - 6 * i) & 63) as usize].into());
            } else {
                text.push('=');
            }
        }
    }
    text
}
