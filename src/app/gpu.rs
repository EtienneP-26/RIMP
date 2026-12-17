//! The GPU surface, canvas and interface drawn into one window.

use egui_wgpu::wgpu;
use std::error::Error;
use std::sync::Arc;

use wgpu::{
    Adapter, Color, CommandEncoder, CurrentSurfaceTexture, Device, DeviceDescriptor, Instance,
    InstanceDescriptor, LoadOp, Operations, Queue, RenderPassColorAttachment, RenderPassDescriptor,
    RequestAdapterOptions, StoreOp, Surface, SurfaceConfiguration, SurfaceTexture, TextureView,
    TextureViewDescriptor,
};
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::window::Window;

use super::canvas::Canvas;
use super::drawing::TileUpdate;
use super::overlay::{Overlay, OverlayFrame};
use crate::core::viewport::Viewport;
use glam::Vec2;

/// The GPU objects needed to draw into one window.
pub struct Gpu {
    surface: Surface<'static>,
    device: Device,
    queue: Queue,
    config: SurfaceConfiguration,
    canvas: Canvas,
    overlay: Overlay,
}

impl Gpu {
    /// Connects to the GPU and prepares the window to be drawn on.
    pub fn new(
        window: Arc<Window>,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Self, Box<dyn Error>> {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone())?;
        let (adapter, device, queue) = request_device(&instance, &surface)?;
        let config = configure_surface(&surface, &adapter, &device, window.inner_size())?;
        let canvas = Canvas::new(&device, &queue, config.format, rgba, width, height);
        let overlay = Overlay::new(&window, &device, config.format);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            canvas,
            overlay,
        })
    }

    /// Adapts the drawing surface to a new window size.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }

        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    /// Sends the changed tiles to the image shown in the window.
    pub fn update_canvas(&self, tiles: Vec<TileUpdate>) {
        for ((x, y, w, h), rgba) in tiles {
            let rect = (x as u32, y as u32, w as u32, h as u32);
            self.canvas.update_region(&self.queue, rect, &rgba);
        }
    }

    /// Sends the viewport and the window size to the canvas shader.
    pub fn set_viewport(&self, viewport: &Viewport) {
        let screen = Vec2::new(self.config.width as f32, self.config.height as f32);
        self.canvas.set_viewport(&self.queue, viewport, screen);
    }

    /// Gives a window event to the interface.
    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> egui_winit::EventResponse {
        self.overlay.on_event(window, event)
    }

    /// Draws one frame: the background colour, the image over the whole window, then the interface.
    pub fn render(&mut self, color: Color, window: &Window, show: impl FnMut(&egui::Context)) {
        let Some(frame) = self.acquire_frame() else {
            return;
        };
        let view = frame.texture.create_view(&TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let overlay_frame =
            self.overlay
                .prepare(window, &self.device, &self.queue, &mut encoder, show);
        self.record_pass(&mut encoder, &view, color, &overlay_frame);

        let mut commands = self.overlay.finish(overlay_frame);
        commands.push(encoder.finish());
        self.queue.submit(commands);
        frame.present();
    }

    /// Gets the next surface texture, reconfiguring an outdated surface.
    fn acquire_frame(&mut self) -> Option<SurfaceTexture> {
        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) | CurrentSurfaceTexture::Suboptimal(frame) => {
                Some(frame)
            }
            CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                None
            }
            _ => None,
        }
    }

    /// Records the clear, the canvas and the interface into one render pass.
    fn record_pass(
        &self,
        encoder: &mut CommandEncoder,
        view: &TextureView,
        color: Color,
        overlay_frame: &OverlayFrame,
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(color),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        self.canvas.draw(&mut pass);
        self.overlay
            .paint(&mut pass.forget_lifetime(), overlay_frame);
    }
}

/// Requests an adapter compatible with the surface, then its device and queue.
fn request_device(
    instance: &Instance,
    surface: &Surface<'static>,
) -> Result<(Adapter, Device, Queue), Box<dyn Error>> {
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        compatible_surface: Some(surface),
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
    Ok((adapter, device, queue))
}

/// Configures the surface with its default settings for the given size.
fn configure_surface(
    surface: &Surface<'static>,
    adapter: &Adapter,
    device: &Device,
    size: PhysicalSize<u32>,
) -> Result<SurfaceConfiguration, Box<dyn Error>> {
    let config = surface
        .get_default_config(adapter, size.width.max(1), size.height.max(1))
        .ok_or("the surface is not supported by this graphics adapter")?;
    surface.configure(device, &config);
    Ok(config)
}
