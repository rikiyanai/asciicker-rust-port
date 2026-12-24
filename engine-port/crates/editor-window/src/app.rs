//! The window of the editor.

use asciicker_editor::canvas::Cell;
use asciicker_editor::remote::write_out;
use asciicker_editor::widgets::{Input, Key};
use asciicker_editor::workbench;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::output::gpu_plugin::AsciiGpuPlugin;
use asciicker_engine::output::gpu_types::AsciiRenderConfig;
use asciicker_engine::render::extended_cells::ExtendedCells;
use asciicker_engine::window::set_icon;
use bevy::app::AppExit;
use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key as BevyKey, KeyboardInput};
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{MonitorSelection, PrimaryWindow, WindowEvent, WindowMode, WindowResolution};

use crate::desk::Desk;

/// Pixels of the wheel that count as one step.
const WHEEL_STEP: f32 = 100.0;

/// Show the editor until it is closed.
pub fn run(desk: Desk, size: [u32; 2]) -> AppExit {
    let window = Window {
        title: format!("ASCIIID Edit [PID {}]", std::process::id()),
        resolution: WindowResolution::new(size[0], size[1]),
        position: WindowPosition::At(IVec2::splat(100)),
        ..default()
    };
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(window),
            ..default()
        }))
        .insert_resource(AsciiCellGrid::new(1, 1))
        .init_resource::<ExtendedCells>()
        .insert_resource(AsciiRenderConfig {
            font_width: 1,
            font_height: 1,
            origin: [0, 0],
            font_atlas_handle: Handle::default(),
        })
        .add_plugins(AsciiGpuPlugin)
        .insert_non_send_resource(desk)
        .add_systems(Startup, (set_icon, spawn_camera))
        .add_systems(Update, update)
        .run()
}

/// The shader replaces its picture, but without a camera nothing is drawn.
fn spawn_camera(mut commands: Commands) {
    commands.spawn((Camera2d, Msaa::Off));
}

#[derive(SystemParam)]
struct Devices<'w, 's> {
    buttons: Res<'w, ButtonInput<MouseButton>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    typed: MessageReader<'w, 's, KeyboardInput>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    time: Res<'w, Time<Real>>,
}

impl Devices<'_, '_> {
    /// Also returns the keys as the game wants them.
    fn read(&mut self, window: &Window) -> (Input, Vec<WindowEvent>) {
        let is_down = |keys: [KeyCode; 2]| self.keys.any_pressed(keys);
        let mut input = Input {
            time: self.time.elapsed_secs_f64(),
            mouse: window.physical_cursor_position().map(|v| v.to_array()),
            left: self.buttons.pressed(MouseButton::Left),
            right: self.buttons.pressed(MouseButton::Right),
            middle: self.buttons.pressed(MouseButton::Middle),
            shift: is_down([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            ctrl: is_down([KeyCode::ControlLeft, KeyCode::ControlRight]),
            alt: is_down([KeyCode::AltLeft, KeyCode::AltRight]),
            arrows: [
                KeyCode::ArrowLeft,
                KeyCode::ArrowRight,
                KeyCode::ArrowUp,
                KeyCode::ArrowDown,
            ]
            .map(|key| self.keys.pressed(key)),
            ..default()
        };
        for wheel in self.wheel.read() {
            input.wheel += match wheel.unit {
                MouseScrollUnit::Line => wheel.y,
                MouseScrollUnit::Pixel => wheel.y / WHEEL_STEP,
            };
        }
        let mut events = Vec::new();
        for event in self.typed.read() {
            if event.state == ButtonState::Pressed {
                input.keys.extend(key(&event.logical_key));
                // AltGr counts as both, but types something.
                if input.ctrl == input.alt
                    && let Some(text) = &event.text
                {
                    input.text.extend(text.chars().filter(|c| !c.is_control()));
                }
            }
            events.push(event.clone().into());
        }
        (input, events)
    }
}

fn key(key: &BevyKey) -> Option<Key> {
    Some(match key {
        BevyKey::Enter => Key::Enter,
        BevyKey::Escape => Key::Escape,
        BevyKey::Backspace => Key::Backspace,
        BevyKey::Delete => Key::Delete,
        BevyKey::ArrowLeft => Key::Left,
        BevyKey::ArrowRight => Key::Right,
        BevyKey::ArrowUp => Key::Up,
        BevyKey::ArrowDown => Key::Down,
        BevyKey::Home => Key::Home,
        BevyKey::End => Key::End,
        BevyKey::F5 => Key::Reload,
        BevyKey::Space => Key::Letter(' '),
        BevyKey::Character(text) => Key::Letter(text.chars().next()?.to_ascii_lowercase()),
        _ => return None,
    })
}

fn update(
    mut desk: NonSendMut<Desk>,
    mut devices: Devices,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut output: Output,
    mut exit: MessageWriter<AppExit>,
) {
    let (input, keys) = devices.read(&window);
    let pixels = [window.physical_width(), window.physical_height()];
    let is_minimized = pixels.contains(&0);
    if !is_minimized {
        desk.pixels = pixels;
    }
    let cells = desk.frame(input, keys);
    if desk.is_done {
        exit.write(AppExit::Success);
    }
    if let Some(mode) = desk.bench.window_mode.take() {
        set_mode(&mut window, mode);
    }
    if !is_minimized {
        output.show(&desk, &cells);
    }
}

/// What the renderer of the window reads.
#[derive(SystemParam)]
struct Output<'w, 's> {
    grid: ResMut<'w, AsciiCellGrid>,
    config: ResMut<'w, AsciiRenderConfig>,
    images: ResMut<'w, Assets<Image>>,
    sheet: Local<'s, Option<(usize, u64)>>,
}

impl Output<'_, '_> {
    fn show(&mut self, desk: &Desk, cells: &[Cell]) {
        let Some(sheet) = desk.sheet() else {
            return;
        };
        if *self.sheet != desk.sheet_version() {
            *self.sheet = desk.sheet_version();
            let [width, height] = sheet.size();
            let size = Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let image = Image::new(
                size,
                TextureDimension::D2,
                sheet.pixels.clone(),
                // The shader needs the stored values.
                TextureFormat::Rgba8Unorm,
                RenderAssetUsages::RENDER_WORLD,
            );
            let [font_width, font_height] = sheet.glyph.map(|v| v as u32);
            // The image before is dropped with its handle.
            *self.config = AsciiRenderConfig {
                font_width,
                font_height,
                origin: [0, 0],
                font_atlas_handle: self.images.add(image),
            };
        }
        *self.grid = sheet.grid(cells, desk.size());
    }
}

fn set_mode(window: &mut Window, mode: workbench::WindowMode) {
    let full = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
    (window.mode, window.decorations) = match mode {
        workbench::WindowMode::Full => (full, window.decorations),
        workbench::WindowMode::Normal => (WindowMode::Windowed, true),
        workbench::WindowMode::Pure => (WindowMode::Windowed, false),
        workbench::WindowMode::Keep => (WindowMode::Windowed, window.decorations),
    };
}

/// Read commands from the standard input until it ends or one of them ends the editor.
pub fn run_batch(desk: &mut Desk) {
    for line in std::io::stdin().lines().map_while(Result::ok) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let output = desk.command(&line);
        write_out(output.as_deref().unwrap_or_default());
        if output.is_none() || desk.is_done || line.starts_with("CAPTURE_CLEAN_FRAME") {
            return;
        }
    }
}
