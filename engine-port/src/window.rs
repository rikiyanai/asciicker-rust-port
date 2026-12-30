//! The window: choice of the font, the grid that fits, zoom, full screen, title and icon.

use std::time::Duration;

use bevy::image::ImageLoaderSettings;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode, WindowResolution};

use crate::cli::{CellSize, LaunchOptions};
use crate::game::state::GameState;
use crate::input::Action;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::output::glyph_atlas::{self, with_extended_glyphs};
use crate::output::gpu_plugin::AsciiGpuPlugin;
use crate::output::gpu_types::AsciiRenderConfig;
use crate::render::camera::{GameCamera, camera_update_system};
use crate::render::config::RenderConfig;
use crate::render::glide::Layers;
use crate::screenshot::world_is_loaded;
use crate::settings::Settings;
use crate::system_sets::CharacterSet;

/// Pixels per side of the characters of `assets/fonts/cp437_<n>x<n>.png`.
pub const FONT_SIZES: [u32; 14] = [4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40];

/// A browser draws all cells on one processor.
pub const MAX_GRID: [u32; 2] = match cfg!(target_arch = "wasm32") {
    true => [160, 160],
    false => [480, 270],
};
/// Larger fonts are avoided if they leave fewer cells than this.
const MIN_GRID: [u32; 2] = [45, 36];

/// What menus and keys ask of the display. The window and the terminal both obey it.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayCommand {
    ZoomIn,
    ZoomOut,
    GlyphIn,
    GlyphOut,
    ToggleFullscreen,
    TogglePerspective,
    Screenshot,
}

/// Where the cells are in the window. Sizes are in physical pixels.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellLayout {
    pub cell_px: u32,
    pub grid: [u32; 2],
    pub window: [u32; 2],
}

impl CellLayout {
    pub fn new(cell_px: u32, window: [u32; 2]) -> Self {
        let cells = |axis: usize| (window[axis] / cell_px).clamp(1, MAX_GRID[axis]);
        Self {
            cell_px,
            grid: [cells(0), cells(1)],
            window,
        }
    }

    /// Left and upper margin: the grid is centred.
    pub fn origin(&self) -> [u32; 2] {
        [0, 1].map(|axis| self.window[axis].saturating_sub(self.grid[axis] * self.cell_px) / 2)
    }
}

/// What the options ask for, or in a browser the size that the C++ game chooses there.
fn cell_size(options: &LaunchOptions, window: &Window) -> CellSize {
    if cfg!(target_arch = "wasm32") {
        let size = window.physical_size().as_vec2() / 1000.0;
        CellSize::Pixels(7.5 * size.length() * window.scale_factor())
    } else {
        options.cell_size
    }
}

/// Index into [`FONT_SIZES`] for a window without zoom.
fn base_font(cell_size: CellSize, window: [u32; 2]) -> usize {
    // The first of equally good fonts wins.
    let closest = |error: &dyn Fn(u32) -> f32| {
        let better = |a: &usize, b: &usize| error(FONT_SIZES[*a]).total_cmp(&error(FONT_SIZES[*b]));
        (0..FONT_SIZES.len()).min_by(better).unwrap()
    };
    match cell_size {
        CellSize::Pixels(pixels) => closest(&|size| (size as f32 - pixels).abs()),
        CellSize::FitWindow => {
            let area = window[0] as f32 * window[1] as f32;
            closest(&|size| (120.0 * 75.0 - area / (size * size) as f32).abs())
        }
    }
}

/// The size of the characters at the start.
pub fn base_cell_px(options: &LaunchOptions) -> u32 {
    FONT_SIZES[zoomed_font(options.cell_size, options.window_size, 0)]
}

/// Index into [`FONT_SIZES`] with zoom, small enough for the minimum grid.
fn zoomed_font(cell_size: CellSize, window: [u32; 2], zoom: i32) -> usize {
    let last = FONT_SIZES.len() as i32 - 1;
    let mut font = (base_font(cell_size, window) as i32 + zoom).clamp(0, last) as usize;
    let is_too_large = |font: usize| (0..2).any(|i| window[i] / FONT_SIZES[font] < MIN_GRID[i]);
    while font > 0 && is_too_large(font) {
        font -= 1;
    }
    font
}

/// The zoom after a step up or down. Stays when no other font can be shown.
fn step_zoom(cell_size: CellSize, window: [u32; 2], zoom: i32, step: i32) -> i32 {
    let font = zoomed_font(cell_size, window, zoom);
    let wanted = font as i32 + step - base_font(cell_size, window) as i32;
    if zoomed_font(cell_size, window, wanted) == font {
        zoom
    } else {
        wanted
    }
}

/// Steps from the font chosen by [`LaunchOptions::cell_size`].
#[derive(Resource, Default)]
struct FontZoom(i32);

#[derive(Resource)]
struct Fonts([Handle<Image>; FONT_SIZES.len()]);

/// The glyphs outside of code page 437, until all fonts have them.
#[derive(Resource)]
struct ExtendedGlyphs(Handle<Image>);

/// Bevy's description of the window at the start.
pub fn primary_window(options: &LaunchOptions) -> Window {
    let [width, height] = options.window_size;
    Window {
        title: title(&options.map_path()),
        resolution: WindowResolution::new(width, height),
        #[cfg(not(target_arch = "wasm32"))]
        position: WindowPosition::At(IVec2::splat(100)),
        #[cfg(target_arch = "wasm32")]
        canvas: Some("#game".to_string()),
        fit_canvas_to_parent: true,
        // The page itself keeps some keys for the browser.
        prevent_default_event_handling: false,
        ..default()
    }
}

fn title(map: &str) -> String {
    if cfg!(target_arch = "wasm32") {
        return "Asciicker".to_string();
    }
    format!(
        "GAME TERM [{}] [{}] [{}]",
        env!("ASCIICKER_GIT_HASH"),
        std::process::id(),
        map
    )
}

/// Shows [`AsciiCellGrid`] in the primary window and fits the grid to it.
pub struct GridWindowPlugin;

impl Plugin for GridWindowPlugin {
    fn build(&self, app: &mut App) {
        let assets = app.world().resource::<AssetServer>();
        let load = |path: String| {
            assets.load_with_settings(
                path,
                // The shader needs the stored values, without gamma correction.
                |settings: &mut ImageLoaderSettings| settings.is_srgb = false,
            )
        };
        let fonts = FONT_SIZES.map(|size| load(format!("fonts/cp437_{size}x{size}.png")));
        let extended = load(glyph_atlas::ATLAS.to_string());
        let options = app.world().resource::<LaunchOptions>();
        let layout = CellLayout::new(base_cell_px(options), options.window_size);
        app.insert_resource(AsciiRenderConfig {
            font_width: layout.cell_px,
            font_height: layout.cell_px,
            origin: layout.origin(),
            font_atlas_handle: fonts[0].clone(),
        })
        .insert_resource(layout)
        .insert_resource(Fonts(fonts))
        .insert_resource(ExtendedGlyphs(extended))
        .init_resource::<FontZoom>()
        .add_plugins(AsciiGpuPlugin)
        .add_systems(Startup, spawn_camera);
        // Pictures for comparisons are those of the grid.
        if options_allow_gliding(app.world().resource::<LaunchOptions>()) {
            app.add_systems(Startup, glide);
        }
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(Startup, set_icon);
        app.add_systems(
            Update,
            (obey_display_commands, fit_grid_to_window)
                .chain()
                .before(camera_update_system),
        )
        .add_systems(
            Update,
            add_extended_glyphs.run_if(resource_exists::<ExtendedGlyphs>),
        )
        .add_systems(
            Last,
            capture_frame.run_if(in_state(GameState::MainMenu).or(world_is_loaded)),
        );
    }
}

fn options_allow_gliding(options: &LaunchOptions) -> bool {
    options.observe.is_none()
}

/// The shader moves the picture by less than a cell.
fn glide(mut layers: ResMut<Layers>, mut camera: ResMut<GameCamera>) {
    layers.is_on = true;
    camera.glides = true;
}

fn add_extended_glyphs(
    mut commands: Commands,
    extended: Res<ExtendedGlyphs>,
    fonts: Res<Fonts>,
    mut images: ResMut<Assets<Image>>,
) {
    let is_loading = |font: &Handle<Image>| images.get(font).is_none();
    if is_loading(&extended.0) || fonts.0.iter().any(is_loading) {
        return;
    }
    let atlas = images.remove(&extended.0).and_then(|atlas| atlas.data);
    for (font, size) in fonts.0.iter().zip(FONT_SIZES) {
        let Some(font) = images.get_mut(font) else {
            continue;
        };
        if let (Some(pixels), Some(atlas)) = (&font.data, &atlas) {
            let pixels = with_extended_glyphs(pixels, size as usize, atlas);
            font.texture_descriptor.size.height = pixels.len() as u32 / (4 * font.width());
            font.data = Some(pixels);
        }
    }
    commands.remove_resource::<ExtendedGlyphs>();
}

/// Save the pixels of the window if [`LaunchOptions::capture_frame`] asks for it. Not before a
/// second has passed: until the shaders are compiled, the window stays grey.
fn capture_frame(
    options: Res<LaunchOptions>,
    time: Res<Time<Real>>,
    mut start: Local<Option<Duration>>,
    mut is_done: Local<bool>,
    mut commands: Commands,
) {
    let Some(path) = &options.capture_frame else {
        return;
    };
    let start = *start.get_or_insert(time.elapsed());
    if !*is_done && time.elapsed() - start >= Duration::from_secs(1) {
        *is_done = true;
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path.clone()));
    }
}

/// The output shader replaces the picture of this camera, but without a camera Bevy
/// does not run the render graph.
fn spawn_camera(mut commands: Commands) {
    commands.spawn((Camera2d, Msaa::Off));
}

/// For `Startup`.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_icon(window: Single<Entity, With<PrimaryWindow>>) {
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};

    let image = Image::from_buffer(
        include_bytes!("../assets/icons/app.png"),
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        default(),
    )
    .expect("the icon is a PNG");
    let size = image.size();
    let icon = winit::window::Icon::from_rgba(image.data.unwrap_or_default(), size.x, size.y);
    bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
        if let Some(window) = windows.get_window(*window) {
            window.set_window_icon(icon.ok());
        }
    });
}

fn obey_display_commands(
    mut commands: MessageReader<DisplayCommand>,
    mut zoom: ResMut<FontZoom>,
    options: Res<LaunchOptions>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
) {
    let cell_size = cell_size(&options, &window);
    for command in commands.read() {
        let size = [window.physical_width(), window.physical_height()];
        match command {
            DisplayCommand::GlyphIn => zoom.0 = step_zoom(cell_size, size, zoom.0, 1),
            DisplayCommand::GlyphOut => zoom.0 = step_zoom(cell_size, size, zoom.0, -1),
            DisplayCommand::ToggleFullscreen => {
                window.mode = match window.mode {
                    WindowMode::Windowed => {
                        WindowMode::BorderlessFullscreen(MonitorSelection::Current)
                    }
                    _ => WindowMode::Windowed,
                }
            }
            DisplayCommand::ZoomIn
            | DisplayCommand::ZoomOut
            | DisplayCommand::TogglePerspective
            | DisplayCommand::Screenshot => {}
        }
    }
}

/// Runs before the camera does: a camera set up for the old size would misplace the
/// whole view for one frame.
#[allow(clippy::too_many_arguments)]
fn fit_grid_to_window(
    window: Single<&Window, With<PrimaryWindow>>,
    options: Res<LaunchOptions>,
    zoom: Res<FontZoom>,
    fonts: Res<Fonts>,
    mut layout: ResMut<CellLayout>,
    mut output: ResMut<AsciiRenderConfig>,
    mut render_config: ResMut<RenderConfig>,
    mut grid: ResMut<AsciiCellGrid>,
) {
    let size = [window.physical_width(), window.physical_height()];
    if size.contains(&0) {
        // Minimized.
        return;
    }
    let font = zoomed_font(cell_size(&options, &window), size, zoom.0);
    let fitting = CellLayout::new(FONT_SIZES[font], size);
    if output.font_atlas_handle != fonts.0[font] || *layout != fitting {
        *layout = fitting;
        *output = AsciiRenderConfig {
            font_width: fitting.cell_px,
            font_height: fitting.cell_px,
            origin: fitting.origin(),
            font_atlas_handle: fonts.0[font].clone(),
        };
    }
    resize_grid(fitting.grid, &mut render_config, &mut grid);
}

/// Give the renderer and the cells a new size.
pub fn resize_grid(
    [width, height]: [u32; 2],
    render_config: &mut ResMut<RenderConfig>,
    grid: &mut ResMut<AsciiCellGrid>,
) {
    if [render_config.ascii_width, render_config.ascii_height] != [width, height] {
        render_config.ascii_width = width;
        render_config.ascii_height = height;
    }
    if [grid.width, grid.height] != [width, height] {
        **grid = AsciiCellGrid::new(width, height);
    }
}

/// What every way to show the game has in common: the keys of the display and the switch
/// for the perspective.
pub struct DisplayCommandsPlugin;

impl Plugin for DisplayCommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DisplayCommand>()
            .add_systems(PreUpdate, display_keys.after(CharacterSet::PreUpdateInput))
            .add_systems(
                Update,
                (switch_perspective, zoom_world).before(camera_update_system),
            );
    }
}

fn display_keys(mut actions: MessageReader<Action>, mut commands: MessageWriter<DisplayCommand>) {
    commands.write_batch(actions.read().filter_map(|action| match action {
        Action::GlyphSize(1..) => Some(DisplayCommand::GlyphIn),
        Action::GlyphSize(_) => Some(DisplayCommand::GlyphOut),
        Action::FullScreen => Some(DisplayCommand::ToggleFullscreen),
        Action::Screenshot => Some(DisplayCommand::Screenshot),
        _ => None,
    }));
}

fn zoom_world(mut commands: MessageReader<DisplayCommand>, mut camera: ResMut<GameCamera>) {
    for command in commands.read() {
        let factor = match command {
            DisplayCommand::ZoomIn => 1.25,
            DisplayCommand::ZoomOut => 0.8,
            _ => continue,
        };
        camera.zoom = (camera.zoom * factor).clamp(0.25, 4.0);
    }
}

fn switch_perspective(mut commands: MessageReader<DisplayCommand>, mut settings: ResMut<Settings>) {
    for command in commands.read() {
        if *command == DisplayCommand::TogglePerspective {
            settings.perspective = !settings.perspective;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::camera::GameCamera;

    const DEFAULT: CellSize = CellSize::Pixels(12.0);

    fn grid_of(cell_size: CellSize, window: [u32; 2], zoom: i32) -> (u32, [u32; 2]) {
        let layout = CellLayout::new(FONT_SIZES[zoomed_font(cell_size, window, zoom)], window);
        (layout.cell_px, layout.grid)
    }

    #[test]
    fn windows_get_the_grids_of_numabe() {
        let cases = [
            ([1280, 720], (12, [106, 60])),
            ([1920, 1080], (12, [160, 90])),
            ([2560, 1440], (12, [213, 120])),
            ([3840, 2160], (12, [320, 180])),
            // Twelve pixels would leave fewer than 36 rows.
            ([1280, 400], (10, [128, 40])),
            // No font leaves enough cells.
            ([100, 100], (4, [25, 25])),
        ];
        for (window, expected) in cases {
            assert_eq!(grid_of(DEFAULT, window, 0), expected, "{window:?}");
        }
    }

    #[test]
    fn legacy_size_aims_at_120_by_75_cells() {
        let sizes = [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]];
        let fonts = sizes.map(|window| grid_of(CellSize::FitWindow, window, 0).0);
        assert_eq!(fonts, [10, 16, 20, 32]);
    }

    #[test]
    fn large_windows_have_a_margin() {
        let layout = CellLayout::new(4, [2000, 1100]);
        assert_eq!(layout.grid, MAX_GRID);
        assert_eq!(layout.origin(), [40, 10]);
    }

    #[test]
    fn zoom_stops_where_no_other_font_fits() {
        let window = [1280, 720];
        let steps = |step: i32| {
            let mut zoom = 0;
            let mut fonts = Vec::new();
            for _ in 0..12 {
                zoom = step_zoom(DEFAULT, window, zoom, step);
                fonts.push(grid_of(DEFAULT, window, zoom).0);
            }
            fonts.dedup();
            (fonts, zoom)
        };
        // 24 pixels would leave 30 rows.
        assert_eq!(steps(1), (vec![14, 16, 18, 20], 4));
        assert_eq!(steps(-1), (vec![10, 8, 6, 4], -4));
    }

    #[test]
    fn menu_zoom_changes_world_projection_without_changing_glyph_layout() {
        let mut app = App::new();
        app.add_message::<DisplayCommand>()
            .init_resource::<RenderConfig>()
            .init_resource::<GameCamera>()
            .init_resource::<LaunchOptions>()
            .init_resource::<FontZoom>()
            .insert_resource(CellLayout::new(12, [1280, 720]))
            .insert_resource(Fonts(default()))
            .insert_resource(AsciiRenderConfig {
                font_width: 12,
                font_height: 12,
                origin: [0, 0],
                font_atlas_handle: default(),
            })
            .insert_resource(AsciiCellGrid::new(106, 60))
            .add_systems(
                Update,
                (obey_display_commands, fit_grid_to_window)
                    .chain()
                    .before(camera_update_system),
            )
            .add_systems(Update, zoom_world.before(camera_update_system))
            .add_systems(Update, camera_update_system);
        app.world_mut().spawn((
            Window {
                resolution: (1280, 720).into(),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        let layout = *app.world().resource::<CellLayout>();
        let matrix = app.world().resource::<GameCamera>().view_tm;
        app.world_mut().write_message(DisplayCommand::ZoomOut);
        app.update();
        assert!((app.world().resource::<GameCamera>().zoom - 0.8).abs() < 1e-6);
        assert_ne!(app.world().resource::<GameCamera>().view_tm, matrix);
        assert_eq!(*app.world().resource::<CellLayout>(), layout);
        assert_eq!(app.world().resource::<FontZoom>().0, 0);
        app.world_mut().write_message(DisplayCommand::GlyphIn);
        app.update();
        assert_eq!(app.world().resource::<FontZoom>().0, 1);
        assert!((app.world().resource::<GameCamera>().zoom - 0.8).abs() < 1e-6);
        assert_ne!(*app.world().resource::<CellLayout>(), layout);
    }

    #[test]
    fn the_camera_uses_the_new_grid_in_the_frame_of_the_resize() {
        let mut app = App::new();
        app.init_resource::<RenderConfig>()
            .init_resource::<GameCamera>()
            .init_resource::<LaunchOptions>()
            .init_resource::<FontZoom>()
            .insert_resource(CellLayout::new(12, [2880, 1620]))
            .insert_resource(Fonts(default()))
            .insert_resource(AsciiRenderConfig {
                font_width: 12,
                font_height: 12,
                origin: [0, 0],
                font_atlas_handle: default(),
            })
            .insert_resource(AsciiCellGrid::new(240, 135))
            .add_systems(
                Update,
                (
                    camera_update_system,
                    fit_grid_to_window.before(camera_update_system),
                ),
            );
        let window = Window {
            resolution: (1920, 1090).into(),
            ..default()
        };
        app.world_mut().spawn((window, PrimaryWindow));
        app.update();

        let resized = app.world().resource::<GameCamera>().view_ofs;
        app.update();
        let settled = app.world().resource::<GameCamera>().view_ofs;
        assert_eq!(app.world().resource::<RenderConfig>().ascii_width, 160);
        assert_eq!(app.world().resource::<AsciiCellGrid>().width, 160);
        assert_eq!(app.world().resource::<AsciiRenderConfig>().origin, [0, 5]);
        assert_eq!(resized, settled, "the first frame used the old grid size");
        assert_eq!(resized[0], 162.0, "view is centered on 2 * 160 + 4 samples");
    }
}
