//! The application: window, event handling and drawing loop.

mod canvas;
mod cli;
mod debug;
mod drawing;
mod gpu;
mod overlay;
mod pen;
mod view_input;

use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::wgpu;
use glam::Vec2;
use octotablet::Manager;
use octotablet::builder::Builder;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::brush::Tool;
use crate::core::viewport::Viewport;
use debug::DebugStats;
use drawing::Drawing;
use gpu::Gpu;
use pen::PenEvent;
use view_input::ViewInput;

/// Pixels of a touchpad scroll that count as one wheel line.
const PIXELS_PER_LINE: f32 = 50.0;

/// Dark grey behind the canvas.
const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.1,
    g: 0.1,
    b: 0.12,
    a: 1.0,
};

/// Pressure used when the device reports none (a mouse).
const FULL_PRESSURE: f32 = 1.0;

/// How often the pen events are read when nothing else wakes the loop.
const PEN_POLL: Duration = Duration::from_millis(10);

/// The application state: window, GPU and drawing.
struct App {
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    tablet: Option<Manager>,
    drawing: Drawing,
    viewport: Viewport,
    fitted: Viewport,
    view_input: ViewInput,
    cursor: (f32, f32),
    pressed: bool,
    canvas_dirty: bool,
    stats: DebugStats,
}

impl App {
    /// Creates the application with an empty drawing of `(width, height)` pixels.
    fn new(size: (usize, usize)) -> Self {
        Self {
            window: None,
            gpu: None,
            tablet: None,
            drawing: Drawing::new(size.0, size.1),
            viewport: Viewport::default(),
            fitted: Viewport::default(),
            view_input: ViewInput::default(),
            cursor: (0.0, 0.0),
            pressed: false,
            canvas_dirty: false,
            stats: DebugStats::default(),
        }
    }

    /// Returns the window's inner size in physical pixels.
    fn window_size(&self) -> Vec2 {
        self.window.as_ref().map_or(Vec2::ONE, |window| {
            let size = window.inner_size();
            Vec2::new(size.width as f32, size.height as f32)
        })
    }

    /// Returns the image size in pixels.
    fn image_size(&self) -> Vec2 {
        let (width, height) = self.drawing.size();
        Vec2::new(width as f32, height as f32)
    }

    /// Shows the whole image centred in the window, and remembers that view.
    fn fit_view(&mut self) {
        self.viewport = Viewport::fit(self.image_size(), self.window_size());
        self.fitted = self.viewport;
        self.request_redraw();
    }

    /// Converts a position in the window (physical pixels) into a position on the image.
    fn to_image(&self, position: (f32, f32)) -> (f32, f32) {
        pen::to_canvas(position, &self.viewport)
    }

    /// Pans or rotates the view if a trigger is held; returns `true` if the move navigated.
    fn pan_to(&mut self, position: (f32, f32)) -> bool {
        self.view_input.set_center(self.window_size() / 2.0);
        let moved = self
            .view_input
            .cursor_moved(position.into(), &mut self.viewport);
        if moved {
            self.request_redraw();
        }
        self.view_input.is_navigating()
    }

    /// Updates the view triggers (Space, R, M keys, middle button, Ctrl).
    fn track_pan_trigger(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. }
                if event.logical_key == Key::Named(NamedKey::Space) =>
            {
                self.view_input.set_space(event.state.is_pressed());
            }
            WindowEvent::KeyboardInput { event, .. } => self.track_letter_key(event),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Middle,
                ..
            } => self.view_input.set_middle(state.is_pressed()),
            WindowEvent::ModifiersChanged(mods) => {
                self.view_input.set_ctrl(mods.state().control_key());
            }
            _ => {}
        }
    }

    /// Handles R (hold to rotate), M (mirror), B (brush) and P (pencil).
    fn track_letter_key(&mut self, event: &KeyEvent) {
        let letter = event.logical_key.to_text().map(str::to_lowercase);
        let pressed = event.state.is_pressed() && !event.repeat;
        match letter.as_deref() {
            Some("r") => self.view_input.set_rotate(event.state.is_pressed()),
            Some("m") if pressed => {
                self.view_input.toggle_mirror(&mut self.viewport);
                self.request_redraw();
            }
            Some("b") if pressed => self.pick_tool(Tool::Brush),
            Some("p") if pressed => self.pick_tool(Tool::Pencil),
            _ => {}
        }
    }

    /// Switches the painting tool and refreshes the debug window.
    fn pick_tool(&mut self, tool: Tool) {
        self.drawing.set_tool(tool);
        self.request_redraw();
    }

    /// Zooms the view on Ctrl + wheel (line or pixel deltas).
    fn wheel_zoom(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / PIXELS_PER_LINE,
        };
        if self.view_input.wheel(lines, &mut self.viewport) {
            self.request_redraw();
        }
    }

    /// Paints at an image point and asks for a new frame.
    fn paint(&mut self, point: (f32, f32), pressure: f32) {
        self.drawing.paint(point, pressure);
        self.stats.record_event(pressure);
        self.canvas_dirty = true;
        self.request_redraw();
    }

    /// Ends the stroke in progress.
    fn release(&mut self) {
        self.pressed = false;
        self.drawing.lift();
    }

    /// Asks the window for a new frame.
    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Lets the interface see an event first; true if it consumed it.
    fn interface_takes(&mut self, event: &WindowEvent) -> bool {
        let (Some(gpu), Some(window)) = (&mut self.gpu, &self.window) else {
            return false;
        };

        let response = gpu.on_window_event(window, event);
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            window.request_redraw();
        }

        let is_release = matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Released,
                ..
            }
        );
        response.consumed && !is_release
    }

    /// Applies one pen event to the drawing.
    fn handle_pen(&mut self, event: PenEvent) {
        match event {
            PenEvent::Down => self.pressed = true,
            PenEvent::Up => self.release(),
            PenEvent::Move { position, pressure } if self.pressed => {
                self.pen_move(position, pressure);
            }
            PenEvent::Move { .. } => {}
        }
    }

    /// Rotates or pans the view with the pen, or paints a point.
    fn pen_move(&mut self, position: (f32, f32), pressure: f32) {
        let scale = self
            .window
            .as_ref()
            .map_or(1.0, |w| w.scale_factor() as f32);
        let physical = pen::to_physical(position, scale);
        if self.pan_to(physical) {
            return;
        }
        let point = self.to_image(physical);
        self.paint(point, pressure);
    }

    /// Resizes the GPU surface, refits the view if the user has not moved it, and redraws.
    fn on_resized(&mut self, width: u32, height: u32) {
        if let (Some(gpu), Some(window)) = (&mut self.gpu, &self.window) {
            gpu.resize(width, height);
            window.request_redraw();
        }
        if self.viewport == self.fitted {
            self.fit_view();
        }
    }

    /// Pans, or tracks the cursor and paints while the button is down.
    fn on_cursor_moved(&mut self, position: (f32, f32)) {
        if self.pan_to(position) {
            return;
        }
        self.cursor = self.to_image(position);
        if self.pressed {
            self.paint(self.cursor, FULL_PRESSURE);
        }
    }

    /// Starts or ends a stroke on a left button change.
    fn on_left_button(&mut self, state: ElementState) {
        match state {
            ElementState::Pressed if self.view_input.is_navigating() => {}
            ElementState::Pressed => {
                self.pressed = true;
                self.paint(self.cursor, FULL_PRESSURE);
            }
            ElementState::Released => self.release(),
        }
    }

    /// Sends the drawing to the GPU if it changed, then draws one frame.
    fn redraw(&mut self) {
        let (Some(gpu), Some(window)) = (&mut self.gpu, &self.window) else {
            return;
        };

        if self.canvas_dirty {
            gpu.update_canvas(self.drawing.take_dirty_rgba8());
            self.canvas_dirty = false;
        }

        gpu.set_viewport(&self.viewport);
        self.stats.begin_frame();
        let start = Instant::now();
        let tool = self.drawing.tool();
        gpu.render(BACKGROUND, window, |ctx| self.stats.show(ctx, tool));
        self.stats.end_frame(start.elapsed());
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        match create_window_and_gpu(event_loop, &self.drawing) {
            Ok((window, gpu)) => {
                self.tablet = connect_tablet(&window);
                self.window = Some(window);
                self.gpu = Some(gpu);
                self.fit_view();
            }
            Err(error) => {
                eprintln!("rimp: cannot start the window: {error}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.interface_takes(&event) {
            return;
        }

        self.track_pan_trigger(&event);

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.on_resized(size.width, size.height),
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved((position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.on_left_button(state),
            WindowEvent::MouseWheel { delta, .. } => self.wheel_zoom(delta),
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(tablet) = &mut self.tablet else {
            return;
        };

        for event in pen::poll(tablet) {
            self.handle_pen(event);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + PEN_POLL));
    }
}

/// Reads the command line, opens the RIMP window and runs until it is closed.
pub fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let size = cli::parse_size(&args)?;
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    event_loop.run_app(&mut App::new(size))?;
    Ok(())
}

/// Connects to the graphics tablet, reporting failure without stopping.
fn connect_tablet(window: &Arc<Window>) -> Option<Manager> {
    match Builder::default().build_shared(window) {
        Ok(manager) => Some(manager),
        Err(error) => {
            eprintln!("rimp: no tablet support: {error}");
            None
        }
    }
}

/// Creates the window and connects the GPU to it.
fn create_window_and_gpu(
    event_loop: &ActiveEventLoop,
    drawing: &Drawing,
) -> Result<(Arc<Window>, Gpu), Box<dyn Error>> {
    let window =
        Arc::new(event_loop.create_window(Window::default_attributes().with_title("RIMP"))?);
    let (width, height) = drawing.size();
    let gpu = Gpu::new(
        window.clone(),
        &drawing.to_rgba8(),
        width as u32,
        height as u32,
    )?;

    Ok((window, gpu))
}
