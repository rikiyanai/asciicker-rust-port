//! The window: input of the system for [`App`], and its pixels on the screen.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use asciicker_editor::widgets::{Input, Key};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{self, NamedKey};
use winit::window::{Window, WindowId};

use crate::app::{App, Next};
use crate::picture::GLYPH;
use crate::server::{PORT, Request, listen};

const SIZE: LogicalSize<u32> = LogicalSize::new(1400, 900);
/// Room for the frame of the window and the task bar.
const MARGIN: LogicalSize<u32> = LogicalSize::new(40, 120);

type Failure = Box<dyn std::error::Error>;

/// Runs until the window is closed.
pub fn run(app: App) -> Result<(), Failure> {
    // A request of another program.
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let requests = match listen(PORT, move || {
        // The loop only ends together with the program.
        let _ = proxy.send_event(());
    }) {
        Ok((requests, address)) => {
            println!("XP Server started on {address}");
            Some(requests)
        }
        Err(error) => {
            println!("Failed to start server: {error}");
            None
        }
    };
    let mut program = Program {
        app,
        requests,
        context: Context::new(event_loop.owned_display_handle())?,
        surface: None,
        input: Input::default(),
        started: Instant::now(),
        failure: None,
    };
    event_loop.run_app(&mut program)?;
    program.failure.map_or(Ok(()), Err)
}

type Screen = Surface<OwnedDisplayHandle, Rc<Window>>;

struct Program {
    app: App,
    requests: Option<Receiver<Request>>,
    context: Context<OwnedDisplayHandle>,
    surface: Option<Screen>,
    /// What happened since the last frame.
    input: Input,
    started: Instant,
    failure: Option<Failure>,
}

/// Smaller than [`SIZE`] on small screens.
fn first_size(event_loop: &ActiveEventLoop) -> LogicalSize<u32> {
    let Some(monitor) = event_loop.primary_monitor() else {
        return SIZE;
    };
    let screen: LogicalSize<u32> = monitor.size().to_logical(monitor.scale_factor());
    LogicalSize::new(
        SIZE.width.min(screen.width.saturating_sub(MARGIN.width)),
        SIZE.height.min(screen.height.saturating_sub(MARGIN.height)),
    )
}

impl Program {
    fn draw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Failure> {
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let window = surface.window().clone();
        let size = window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        // Glyphs stay sharp in whole steps only.
        let zoom = (window.scale_factor().round() as usize).max(1);
        let cell = GLYPH * zoom;
        let mut input = self.input.clone();
        input.time = self.started.elapsed().as_secs_f64();
        input.cell = [GLYPH as i32; 2];
        input.size = [size.width, size.height].map(|size| (size as usize / cell) as i32);
        input.mouse = input.mouse.map(|mouse| mouse.map(|v| v / zoom as f32));
        self.input.keys.clear();
        self.input.text.clear();
        self.input.wheel = 0.0;

        self.app.frame(input);
        if self.app.quit {
            event_loop.exit();
        }
        window.set_title(&self.app.title());
        let pixels = self.app.pixels();
        surface.resize(width, height)?;
        let mut buffer = surface.buffer_mut()?;
        let width = size.width as usize;
        for (i, target) in buffer.iter_mut().enumerate() {
            let color = pixels.get(i % width / zoom, i / width / zoom);
            let [r, g, b] = color.unwrap_or_default();
            *target = u32::from_be_bytes([0, r, g, b]);
        }
        buffer.present()?;
        Ok(())
    }

    fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }
}

impl ApplicationHandler for Program {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let attributes = Window::default_attributes()
            .with_title(self.app.title())
            .with_inner_size(first_size(event_loop));
        let window = event_loop.create_window(attributes);
        let surface = window
            .map_err(Failure::from)
            .and_then(|window| Ok(Surface::new(&self.context, Rc::new(window))?));
        match surface {
            Ok(surface) => self.surface = Some(surface),
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        while let Some(request) = self.requests.as_ref().and_then(|r| r.try_recv().ok()) {
            let answer = self.app.answer(&request.command);
            request.answer(answer);
        }
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let input = &mut self.input;
        match event {
            WindowEvent::CloseRequested => self.app.go(Next::Quit),
            WindowEvent::DroppedFile(path) => self.app.go(Next::Open(path)),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw(event_loop) {
                    self.failure = Some(error);
                    event_loop.exit();
                }
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                input.mouse = Some([position.x as f32, position.y as f32]);
            }
            WindowEvent::CursorLeft { .. } if !input.left => input.mouse = None,
            WindowEvent::MouseInput { state, button, .. } => {
                let is_down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => input.left = is_down,
                    MouseButton::Right => input.right = is_down,
                    MouseButton::Middle => input.middle = is_down,
                    _ => {}
                }
                // A click that ends before the next frame would be lost.
                if let Err(error) = self.draw(event_loop) {
                    self.failure = Some(error);
                    event_loop.exit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                input.wheel += match delta {
                    MouseScrollDelta::LineDelta(_, lines) => lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 40.0,
                };
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                input.shift = state.shift_key();
                input.ctrl = state.control_key() || state.super_key();
                input.alt = state.alt_key();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                input.keys.extend(key(&event.logical_key));
                if !input.ctrl {
                    input.text += event.text.as_deref().unwrap_or_default();
                }
            }
            WindowEvent::Focused(false) => {
                *input = Input {
                    mouse: input.mouse,
                    ..Input::default()
                };
            }
            WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Focused(true) => {}
            _ => return,
        }
        self.redraw();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let next = self.app.next_change();
        let next = next.map(|time| self.started + Duration::from_secs_f64(time));
        event_loop.set_control_flow(match next {
            None => ControlFlow::Wait,
            Some(next) if next > Instant::now() => ControlFlow::WaitUntil(next),
            Some(_) => {
                self.redraw();
                ControlFlow::Wait
            }
        });
    }
}

fn key(key: &keyboard::Key) -> Option<Key> {
    Some(match key {
        keyboard::Key::Character(text) => Key::Letter(text.chars().next()?.to_ascii_lowercase()),
        keyboard::Key::Named(named) => match named {
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            _ => return None,
        },
        _ => return None,
    })
}
