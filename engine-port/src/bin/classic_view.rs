//! [`ClassicView`] with the functions that the map editor of Numabe calls in the C++ renderer.
//! `web/classic/runtime.js` makes them look like a module of Emscripten.

#[cfg(target_arch = "wasm32")]
mod exports {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use asciicker_engine::classic_view::{ClassicView, WATER};
    use asciicker_engine::files;
    use asciicker_engine::render::camera::GameCamera;
    use asciicker_engine::web_pack::unpack;
    use serde_json::json;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = performance)]
        fn now() -> f64;

        #[wasm_bindgen(js_namespace = Module)]
        fn print(text: &str);
    }

    #[derive(Default)]
    struct Editor {
        view: Option<ClassicView>,
        defers_shadows: bool,
        hides_minimap: bool,
        frame_size: [u32; 2],
    }

    thread_local! {
        static EDITOR: RefCell<Editor> = RefCell::default();
    }

    fn time() -> Duration {
        Duration::from_secs_f64(now() / 1000.0)
    }

    fn with_view<T>(run: impl FnOnce(&mut ClassicView) -> T) -> Option<T> {
        EDITOR.with_borrow_mut(|editor| editor.view.as_mut().map(run))
    }

    /// The content of [`asciicker_engine::web_pack::EDITOR_PACK`].
    #[wasm_bindgen(js_name = addPack)]
    pub fn add_pack(pack: &[u8]) -> Result<(), String> {
        let files = unpack(pack).map_err(|error| error.to_string())?;
        files
            .into_iter()
            .for_each(|(path, content)| files::add(&path, content));
        Ok(())
    }

    #[wasm_bindgen(js_name = writeFile)]
    pub fn write_file(path: &str, content: Vec<u8>) {
        files::add(path, content);
    }

    #[wasm_bindgen(js_name = ClassicSetLoadOptions)]
    pub fn set_load_options(defer_shadows: i32) {
        EDITOR.with_borrow_mut(|editor| editor.defers_shadows = defer_shadows != 0);
    }

    #[wasm_bindgen(js_name = ClassicBakeTerrainDark)]
    pub fn bake_shadows(patches: i32) -> i32 {
        with_view(|view| view.bake_shadows(patches.max(0) as usize) as i32).unwrap_or(0)
    }

    #[wasm_bindgen(js_name = ClassicLoadMap)]
    pub fn load_map(map: &str, mesh_root: &str) -> i32 {
        let mesh_root = (!mesh_root.is_empty()).then(|| PathBuf::from(mesh_root));
        // First, so that there are never two maps.
        let old = EDITOR.with_borrow_mut(|editor| editor.view.take());
        let old_camera = old.map(|view| view.camera().clone()).unwrap_or_default();
        let mut view = match ClassicView::load(map, mesh_root, time()) {
            Ok(view) => view,
            Err(error) => {
                print(&format!("[CLASSIC-WEB] {error}"));
                return 0;
            }
        };
        let GameCamera { pos, yaw, .. } = *view.camera();
        view.set_camera(pos, yaw, old_camera.zoom, old_camera.perspective);
        EDITOR.with_borrow_mut(|editor| {
            if !editor.defers_shadows {
                view.bake_shadows(usize::MAX);
            }
            editor.view = Some(view);
        });
        1
    }

    #[wasm_bindgen(js_name = ClassicSetCamera)]
    pub fn set_camera(x: f32, y: f32, z: f32, yaw: f32, zoom: f32, perspective: i32) {
        with_view(|view| view.set_camera([x, y, z], yaw, zoom, perspective != 0));
    }

    #[wasm_bindgen(js_name = ClassicGetCameraJson)]
    pub fn camera_json() -> String {
        EDITOR.with_borrow(|editor| {
            let camera = editor.view.as_ref().map(|view| view.camera().clone());
            let is_loaded = camera.is_some() as i32;
            let camera = camera.unwrap_or_else(|| GameCamera {
                pos: [0.0; 3],
                ..Default::default()
            });
            let [x, y, z] = camera.pos;
            let [width, height] = editor.frame_size;
            format!(
                "{{\"x\":{x:.4},\"y\":{y:.4},\"z\":{z:.4},\"yaw\":{:.4},\"zoom\":{:.4},\
                 \"perspective\":{},\"water\":{WATER:.2},\"loaded\":{is_loaded},\
                 \"cells_w\":{width},\"cells_h\":{height}}}",
                camera.yaw, camera.zoom, camera.perspective as i32,
            )
        })
    }

    /// Bytes of a cell: foreground, background, glyph and nothing.
    #[wasm_bindgen(js_name = ClassicCellStride)]
    pub fn cell_stride() -> usize {
        4
    }

    /// Address of the cells, 0 without a map.
    #[wasm_bindgen(js_name = ClassicRender)]
    pub fn render(width: i32, height: i32) -> usize {
        if width < 2 || height < 2 {
            return 0;
        }
        EDITOR.with_borrow_mut(|editor| {
            let Some(view) = &mut editor.view else {
                return 0;
            };
            editor.frame_size = [width as u32, height as u32];
            let cells = view.render(editor.frame_size, !editor.hides_minimap, time());
            cells.as_ptr() as usize
        })
    }

    #[wasm_bindgen(js_name = ClassicSetMinimap)]
    pub fn set_minimap(on: i32) {
        EDITOR.with_borrow_mut(|editor| editor.hides_minimap = on == 0);
    }

    #[wasm_bindgen(js_name = ClassicPreviewSpriteAdd)]
    pub fn add_preview(file: &str, x: f32, y: f32, z: f32, yaw: f32) -> i32 {
        match with_view(|view| view.add_preview(Path::new(file), [x, y, z], yaw)) {
            Some(Ok(number)) => number as i32,
            Some(Err(error)) => {
                print(&format!("[CLASSIC-WEB] {file}: {error}"));
                -1
            }
            None => -1,
        }
    }

    #[wasm_bindgen(js_name = ClassicPreviewSpriteRemove)]
    pub fn remove_preview(number: i32) {
        if let Ok(number) = usize::try_from(number) {
            with_view(|view| view.remove_preview(number));
        }
    }

    #[wasm_bindgen(js_name = ClassicSetInstVisible)]
    pub fn show_meshes(name: &str, visible: i32) -> usize {
        with_view(|view| view.show_meshes(name, visible != 0)).unwrap_or(0)
    }

    #[wasm_bindgen(js_name = ClassicSetSpriteVisible)]
    pub fn show_sprites(name: &str, visible: i32) -> usize {
        with_view(|view| view.show_sprites(name, visible != 0)).unwrap_or(0)
    }

    #[wasm_bindgen(js_name = ClassicPickJson)]
    pub fn pick_json(cx: i32, cy: i32) -> String {
        let Some(pick) = with_view(|view| view.pick([cx, cy])).flatten() else {
            return format!("{{\"hit\":false,\"cx\":{cx},\"cy\":{cy}}}");
        };
        let mesh = pick.mesh.map_or(String::new(), |mesh| {
            let [x, y, z] = mesh.hit;
            let (name, file) = (json!(mesh.name), json!(mesh.mesh));
            format!(
                ",\"inst\":{{\"id\":{},\"name\":{name},\"mesh\":{file},\
                 \"hit\":[{x:.3},{y:.3},{z:.3}]}}",
                mesh.id
            )
        });
        let [x, y, z] = pick.pos;
        format!(
            "{{\"hit\":true,\"cx\":{cx},\"cy\":{cy},\"x\":{x:.4},\"y\":{y:.4},\"z\":{z:.4}{mesh}}}"
        )
    }

    #[wasm_bindgen(js_name = ClassicGroundJson)]
    pub fn ground_json(x: f32, y: f32) -> String {
        let Some(ground) = with_view(|view| view.ground([x, y])) else {
            return "{\"hit\":false}".into();
        };
        let terrain = ground.terrain.unwrap_or(-1.0);
        format!(
            "{{\"hit\":{},\"x\":{x:.4},\"y\":{y:.4},\"terrain_z\":{terrain:.4},\"top_z\":{:.4},\
             \"top_is_mesh\":{}}}",
            ground.terrain.is_some(),
            ground.mesh.unwrap_or(terrain),
            ground.mesh.is_some()
        )
    }

    #[wasm_bindgen(js_name = ClassicProjectJson)]
    pub fn project_json(x: f32, y: f32, z: f32) -> String {
        let cell = with_view(|view| view.project([x, y, z])).flatten();
        let [cx, cy, depth] = cell.unwrap_or_default();
        let visible = cell.is_some();
        format!("{{\"visible\":{visible},\"cx\":{cx},\"cy\":{cy},\"depth\":{depth}}}")
    }
}

fn main() {}
