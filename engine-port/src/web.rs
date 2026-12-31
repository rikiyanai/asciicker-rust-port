//! What the game asks of the page it runs in.

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::files;
use crate::game::state::GameState;
use crate::maps::MapChoice;
use crate::maps::load::{LoadError, LoadedMap, Progress, load_without_shadows};
use crate::settings::Settings;
use crate::terrain::shadow::PATCHES_PER_STEP;
use crate::ui::menu::{MenuNotice, Session};
use crate::web_pack::{PackedMap, unpack};

#[wasm_bindgen]
extern "C" {
    /// An object of the page with these methods.
    #[derive(Clone)]
    pub type Page;

    /// Downloads a pack and tells how much of it there is, from 0 to 1.
    #[wasm_bindgen(method, catch)]
    async fn download(
        this: &Page,
        pack: &str,
        on_progress: &Closure<dyn FnMut(f32)>,
    ) -> Result<JsValue, JsValue>;

    /// The game shows the main menu, for the reason `notice` if there is one, loads or is
    /// played: `menu`, `loading` or `playing`.
    #[wasm_bindgen(method, js_name = onState)]
    fn on_state(this: &Page, state: &str, notice: &str);

    /// Shows the maps to choose from. The game goes on until another one is chosen.
    #[wasm_bindgen(method, js_name = chooseMap)]
    fn choose_map(this: &Page);

    #[wasm_bindgen(method, js_name = pointerRatio)]
    fn pointer_ratio(this: &Page) -> f32;

    #[wasm_bindgen(method, js_name = measureMotion)]
    fn measure_motion(this: &Page) -> bool;

    #[wasm_bindgen(method, js_name = cameraSample)]
    fn camera_sample(this: &Page, x: f32, y: f32);

    /// Lets the player have a file.
    #[wasm_bindgen(method)]
    fn save(this: &Page, name: &str, content: &[u8]);
}

/// Winit uses devicePixelRatio, but the canvas backing size can be independently scaled.
pub(crate) fn pointer_ratio() -> f32 {
    PAGE.with_borrow(|page| page.as_ref().map_or(1.0, Page::pointer_ratio))
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    static MAPS: RefCell<Vec<PackedMap>> = const { RefCell::new(Vec::new()) };
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
}

/// What the page wants while the game runs.
pub struct Request {
    pub name: String,
    pub skin: String,
    pub session: Session,
    /// As in [`MapChoice`].
    pub map: Option<String>,
}

pub fn request(request: Request) {
    REQUESTS.with_borrow_mut(|requests| requests.push(request));
}

/// Keeps the page informed and obeys it.
pub fn add_page(app: &mut App, page: Page) {
    if page.measure_motion() {
        app.add_systems(Last, sample_motion.run_if(in_state(GameState::Playing)));
    }
    PAGE.set(Some(page));
    app.add_systems(PreUpdate, obey_page)
        .add_systems(Last, report.run_if(state_changed::<GameState>));
}

fn sample_motion(camera: Res<crate::render::camera::GameCamera>) {
    PAGE.with_borrow(|page| {
        if let Some(page) = page {
            page.camera_sample(camera.pos[0], camera.pos[1]);
        }
    });
}

fn obey_page(
    mut settings: ResMut<Settings>,
    mut session: ResMut<Session>,
    mut choice: ResMut<MapChoice>,
    mut state: ResMut<NextState<GameState>>,
) {
    for request in REQUESTS.take() {
        settings.name = request.name;
        settings.skin = request.skin;
        *session = request.session;
        if choice.map != request.map {
            choice.map = request.map;
        }
        state.set(GameState::Loading);
    }
}

fn report(state: Res<State<GameState>>, notice: Res<MenuNotice>) {
    let state = match state.get() {
        GameState::MainMenu => "menu",
        GameState::Loading => "loading",
        GameState::Playing => "playing",
    };
    PAGE.with_borrow(|page| {
        if let Some(page) = page {
            page.on_state(state, &notice.0);
        }
    });
}

pub fn choose_map() {
    PAGE.with_borrow(|page| page.iter().for_each(Page::choose_map));
}

pub fn save(name: &str, content: &[u8]) {
    PAGE.with_borrow(|page| page.iter().for_each(|page| page.save(name, content)));
}

pub fn add_files(pack: &[u8]) -> Result<(), String> {
    let files = unpack(pack).map_err(is_damaged)?.into_iter();
    files.for_each(|(path, content)| files::add(&path, content));
    Ok(())
}

fn is_damaged(error: io::Error) -> String {
    // Whoever publishes a new version replaces the packs, also for pages that are still open.
    format!("a pack is damaged or of a newer version ({error}), refresh the page")
}

/// The maps that can be downloaded.
pub fn maps() -> Vec<PackedMap> {
    MAPS.with_borrow(Clone::clone)
}

/// Takes the content of [`crate::web_pack::MAP_LIST`].
pub fn set_maps(list: &str) -> Result<(), String> {
    MAPS.set(serde_json::from_str(list).map_err(|error| error.to_string())?);
    Ok(())
}

/// Downloads and loads the map.
pub fn load_aside(
    mut choice: MapChoice,
    progress: Arc<Progress>,
    result: Sender<Result<LoadedMap, LoadError>>,
) {
    spawn_local(async move {
        let loaded = match download_map(&mut choice, progress.clone()).await {
            Ok(pack) => load_in_steps(&choice, pack, &progress).await,
            Err(error) => Err(LoadError::Download(error)),
        };
        // Nobody listens any more if another map was chosen.
        let _ = result.send(loaded);
    });
}

/// Lets the page go on between the steps.
async fn load_in_steps(
    choice: &MapChoice,
    pack: Vec<u8>,
    progress: &Progress,
) -> Result<LoadedMap, LoadError> {
    const STEP: Duration = Duration::from_millis(30);
    progress.restart();
    pause().await;
    let loading_started = Instant::now();
    files::use_pack(pack).map_err(|error| LoadError::Download(is_damaged(error)))?;
    let loaded = load_without_shadows(choice, progress);
    files::drop_pack(); // If it failed.
    let (mut loaded, mut shadows) = loaded?;
    info!(
        "Map data and collision preparation: {:.2}s",
        loading_started.elapsed().as_secs_f64()
    );
    let shadows_started = Instant::now();
    let mut started = Instant::now();
    while shadows.pending() > 0 {
        let meshes = &loaded.meshes.loaded;
        shadows.advance(&mut loaded.terrain, meshes, PATCHES_PER_STEP);
        progress.step();
        if started.elapsed() > STEP {
            pause().await;
            started = Instant::now();
        }
    }
    info!(
        "Map terrain shadows: {:.2}s",
        shadows_started.elapsed().as_secs_f64()
    );
    Ok(loaded)
}

/// Until the page has drawn.
async fn pause() {
    let drawn = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.request_animation_frame(&resolve);
        }
    });
    let _ = JsFuture::from(drawn).await;
}

/// Returns the pack of the map, and puts the path of the map in the pack into the choice.
async fn download_map(choice: &mut MapChoice, progress: Arc<Progress>) -> Result<Vec<u8>, String> {
    const STEPS: usize = 100;
    let maps = maps();
    let map = match &choice.map {
        Some(name) => maps.iter().find(|map| Path::new(&map.map).ends_with(name)),
        None => maps.first(),
    };
    let map = map.ok_or("this map does not exist here")?;
    if let Some(name) = &mut choice.map {
        name.clone_from(&map.map);
    }
    let page = PAGE.with_borrow(Clone::clone).ok_or("there is no page")?;
    progress.expect(STEPS);
    let mut done = 0;
    let on_progress = Closure::new(move |part: f32| {
        while done < STEPS && (done as f32) < part * STEPS as f32 {
            progress.step();
            done += 1;
        }
    });
    let pack = page.download(&map.pack, &on_progress).await;
    let pack = pack.map_err(|error| match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => "the map cannot be downloaded".to_string(),
    })?;
    Ok(js_sys::Uint8Array::new(&pack).to_vec())
}

/// The storage of the browser for this page.
pub struct Storage;

impl Storage {
    pub fn of_user() -> Self {
        Self
    }

    fn items() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        Some(Self::items()?.get_item(name).ok()??.into_bytes())
    }

    pub fn write(&self, name: &str, content: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(content);
        let items = Self::items().ok_or(io::ErrorKind::Unsupported)?;
        items
            .set_item(name, &text)
            .map_err(|_| io::ErrorKind::QuotaExceeded.into())
    }
}
