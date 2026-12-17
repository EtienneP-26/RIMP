//! A full-window RGBA8 image drawn on the GPU.

use egui_wgpu::wgpu;
use glam::{Mat3, Vec2};
use std::cell::Cell;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::{
    AddressMode, BindGroup, BindGroupDescriptor, BindGroupEntry, BindingResource, Buffer,
    BufferUsages, ColorTargetState, Device, Extent3d, FilterMode, FragmentState, MipmapFilterMode,
    MultisampleState, Origin3d, PrimitiveState, Queue, RenderPass, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerDescriptor, ShaderModule, ShaderModuleDescriptor,
    ShaderSource, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
    VertexState,
};

use crate::core::mipmap::build_mip_chain;
use crate::core::viewport::Viewport;

/// Side in pixels of the aligned tiles the mip chain is rebuilt from.
const TILE: u32 = 64;

/// Maximum number of mip levels of the canvas texture.
const MAX_MIPS: u32 = 7;

/// Zoom from which pixels are shown sharp (nearest) instead of smoothed.
const NEAREST_ZOOM: f32 = 2.0;

/// An RGBA8 image drawn over the whole window.
pub struct Canvas {
    pipeline: RenderPipeline,
    nearest_group: BindGroup,
    linear_group: BindGroup,
    filter: Cell<FilterMode>,
    texture: Texture,
    size: Extent3d,
    view_buffer: Buffer,
}

impl Canvas {
    /// Uploads an image to the GPU and prepares to draw it full screen.
    pub fn new(
        device: &Device,
        queue: &Queue,
        target_format: TextureFormat,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Self {
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = create_texture(device, size);
        write_pixels(queue, &texture, size, rgba);
        write_all_mips(queue, &texture, size, rgba);
        let pipeline = create_pipeline(device, target_format);
        let view_buffer = create_view_buffer(device, width, height);
        let group = |mode| create_bind_group(device, &pipeline, &texture, &view_buffer, mode);
        let nearest_group = group(FilterMode::Nearest);
        let linear_group = group(FilterMode::Linear);
        Self {
            pipeline,
            nearest_group,
            linear_group,
            filter: Cell::new(filter_for_zoom(Viewport::default().zoom)),
            texture,
            size,
            view_buffer,
        }
    }

    /// Replaces one clipped `(x, y, w, h)` rectangle of the image on the GPU.
    pub fn update_region(&self, queue: &Queue, rect: (u32, u32, u32, u32), rgba: &[u8]) {
        let (x, y, w, h) = rect;
        let w = w.min(self.size.width.saturating_sub(x));
        let h = h.min(self.size.height.saturating_sub(y));
        if w == 0 || h == 0 || rgba.len() < (4 * w * h) as usize {
            return;
        }
        let origin = Origin3d { x, y, z: 0 };
        let extent = Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        write_region(queue, &self.texture, 0, origin, extent, rgba);
        write_tile_mips(queue, &self.texture, self.size, (x, y), (w, h), rgba);
    }

    /// Sends the viewport and the window size (pixels) to the shader, and picks the filter.
    pub fn set_viewport(&self, queue: &Queue, viewport: &Viewport, screen: Vec2) {
        self.filter.set(filter_for_zoom(viewport.zoom));
        let canvas = Vec2::new(self.size.width as f32, self.size.height as f32);
        let bytes = view_bytes(viewport, screen, canvas);
        queue.write_buffer(&self.view_buffer, 0, &bytes);
    }

    /// Draws the image over the whole render target.
    pub fn draw(&self, pass: &mut RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        let group = match self.filter.get() {
            FilterMode::Linear => &self.linear_group,
            FilterMode::Nearest => &self.nearest_group,
        };
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Chooses smooth filtering when zoomed out and nearest when zoomed in.
fn filter_for_zoom(zoom: f32) -> FilterMode {
    if zoom < NEAREST_ZOOM {
        FilterMode::Linear
    } else {
        FilterMode::Nearest
    }
}

/// Builds the matrix taking a screen uv to a canvas uv: window pixels, then canvas pixels.
fn uv_matrix(viewport: &Viewport, screen: Vec2, canvas: Vec2) -> Mat3 {
    Mat3::from_diagonal(canvas.max(Vec2::ONE).recip().extend(1.0))
        * viewport.matrix().inverse()
        * Mat3::from_diagonal(screen.extend(1.0))
}

/// Builds the uniform bytes: a mat3x3 as three columns padded to 16 bytes.
fn view_bytes(viewport: &Viewport, screen: Vec2, canvas: Vec2) -> [u8; 48] {
    let m = uv_matrix(viewport, screen, canvas);
    let mut bytes = [0u8; 48];
    for (i, col) in [m.x_axis, m.y_axis, m.z_axis].iter().enumerate() {
        for (j, v) in col.to_array().iter().enumerate() {
            bytes[i * 16 + j * 4..][..4].copy_from_slice(&v.to_ne_bytes());
        }
    }
    bytes
}

/// Creates an empty GPU texture of the given size.
fn create_texture(device: &Device, size: Extent3d) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("canvas texture"),
        size,
        mip_level_count: mip_levels(size.width, size.height),
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8UnormSrgb,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Creates the sampler with the given filter that clamps at the edges.
fn create_sampler(device: &Device, filter: FilterMode) -> Sampler {
    device.create_sampler(&SamplerDescriptor {
        address_mode_u: AddressMode::ClampToEdge,
        address_mode_v: AddressMode::ClampToEdge,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: match filter {
            FilterMode::Linear => MipmapFilterMode::Linear,
            FilterMode::Nearest => MipmapFilterMode::Nearest,
        },
        ..Default::default()
    })
}

/// Creates the uniform buffer holding the default viewport.
fn create_view_buffer(device: &Device, width: u32, height: u32) -> Buffer {
    let size = Vec2::new(width as f32, height as f32);
    device.create_buffer_init(&BufferInitDescriptor {
        label: Some("canvas view"),
        contents: &view_bytes(&Viewport::default(), size, size),
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
    })
}

/// Binds the texture, sampler and view buffer to the pipeline.
fn create_bind_group(
    device: &Device,
    pipeline: &RenderPipeline,
    texture: &Texture,
    view_buffer: &Buffer,
    filter: FilterMode,
) -> BindGroup {
    let view = texture.create_view(&TextureViewDescriptor::default());
    let sampler = create_sampler(device, filter);
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("canvas bind group"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            bind_entry(0, BindingResource::TextureView(&view)),
            bind_entry(1, BindingResource::Sampler(&sampler)),
            bind_entry(2, view_buffer.as_entire_binding()),
        ],
    })
}

/// Makes one bind group entry.
fn bind_entry(binding: u32, resource: BindingResource<'_>) -> BindGroupEntry<'_> {
    BindGroupEntry { binding, resource }
}

/// Copies RGBA8 pixels into a whole texture.
fn write_pixels(queue: &Queue, texture: &Texture, size: Extent3d, rgba: &[u8]) {
    write_region(queue, texture, 0, Origin3d::ZERO, size, rgba);
}

/// Fills every mip level of the texture, tile by tile.
fn write_all_mips(queue: &Queue, texture: &Texture, size: Extent3d, rgba: &[u8]) {
    for y in (0..size.height).step_by(TILE as usize) {
        for x in (0..size.width).step_by(TILE as usize) {
            let w = TILE.min(size.width - x);
            let h = TILE.min(size.height - y);
            let tile = crop(rgba, size.width, (x, y), (w, h));
            write_tile_mips(queue, texture, size, (x, y), (w, h), &tile);
        }
    }
}

/// Writes mip levels 1.. of one aligned tile (at most 64x64) of the image.
fn write_tile_mips(
    queue: &Queue,
    texture: &Texture,
    size: Extent3d,
    pos: (u32, u32),
    dim: (u32, u32),
    rgba: &[u8],
) {
    if !pos.0.is_multiple_of(TILE) || !pos.1.is_multiple_of(TILE) || dim.0 > TILE || dim.1 > TILE {
        return;
    }
    let chain = build_mip_chain(&pad_tile(rgba, dim.0, dim.1), TILE as usize, TILE as usize);
    for (i, data) in chain.iter().enumerate().take(MAX_MIPS as usize - 1) {
        let level = i as u32 + 1;
        if let Some((x, y, w, h)) = level_rect(pos, level, (size.width, size.height)) {
            let origin = Origin3d { x, y, z: 0 };
            let extent = Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
            let stride = (TILE >> level).max(1);
            write_level(queue, texture, level, origin, extent, stride, data);
        }
    }
}

/// Number of mip levels for a texture size, capped at `MAX_MIPS`.
fn mip_levels(width: u32, height: u32) -> u32 {
    (32 - width.max(height).max(1).leading_zeros()).min(MAX_MIPS)
}

/// Clipped `(x, y, w, h)` of a tile at a mip level, or None if outside it.
fn level_rect(pos: (u32, u32), level: u32, size: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (x, y) = (pos.0 >> level, pos.1 >> level);
    let (lw, lh) = ((size.0 >> level).max(1), (size.1 >> level).max(1));
    let side = (TILE >> level).max(1);
    let (w, h) = (
        side.min(lw.saturating_sub(x)),
        side.min(lh.saturating_sub(y)),
    );
    (w > 0 && h > 0).then_some((x, y, w, h))
}

/// Pads a `w`x`h` RGBA8 image to a transparent `TILE`x`TILE` one.
fn pad_tile(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (w, h, t) = (w as usize, h as usize, TILE as usize);
    let mut out = vec![0u8; 4 * t * t];
    for row in 0..h.min(t) {
        out[4 * row * t..][..4 * w.min(t)].copy_from_slice(&rgba[4 * row * w..][..4 * w.min(t)]);
    }
    out
}

/// Copies a `(w, h)` rectangle at `pos` out of an image of the given width.
fn crop(rgba: &[u8], width: u32, pos: (u32, u32), dim: (u32, u32)) -> Vec<u8> {
    let row = 4 * dim.0 as usize;
    let mut out = Vec::with_capacity(row * dim.1 as usize);
    for y in pos.1..pos.1 + dim.1 {
        let start = 4 * (y as usize * width as usize + pos.0 as usize);
        out.extend_from_slice(&rgba[start..start + row]);
    }
    out
}

/// Copies RGBA8 rows of `stride` pixels into a rectangle of a mip level.
fn write_level(
    queue: &Queue,
    texture: &Texture,
    level: u32,
    origin: Origin3d,
    size: Extent3d,
    stride: u32,
    rgba: &[u8],
) {
    let layout = TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(4 * stride),
        rows_per_image: Some(stride),
    };
    queue.write_texture(texture_target(texture, level, origin), rgba, layout, size);
}

/// Copies RGBA8 pixels into a rectangle of a texture.
fn write_region(
    queue: &Queue,
    texture: &Texture,
    level: u32,
    origin: Origin3d,
    size: Extent3d,
    rgba: &[u8],
) {
    let layout = TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(4 * size.width),
        rows_per_image: Some(size.height),
    };
    queue.write_texture(texture_target(texture, level, origin), rgba, layout, size);
}

/// Describes the destination of a texture copy.
fn texture_target(texture: &Texture, level: u32, origin: Origin3d) -> TexelCopyTextureInfo<'_> {
    TexelCopyTextureInfo {
        texture,
        mip_level: level,
        origin,
        aspect: TextureAspect::All,
    }
}

/// Compiles the canvas shader.
fn create_shader(device: &Device) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some("canvas shader"),
        source: ShaderSource::Wgsl(include_str!("canvas.wgsl").into()),
    })
}

/// Creates the pipeline that draws a texture over the whole screen.
fn create_pipeline(device: &Device, target_format: TextureFormat) -> RenderPipeline {
    let shader = create_shader(device);
    let targets = [Some(ColorTargetState::from(target_format))];
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("canvas pipeline"),
        layout: None,
        vertex: VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(fragment_state(&shader, &targets)),
        primitive: PrimitiveState::default(),
        depth_stencil: None,
        multisample: MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// Describes the fragment stage writing to the given targets.
fn fragment_state<'a>(
    shader: &'a ShaderModule,
    targets: &'a [Option<ColorTargetState>],
) -> FragmentState<'a> {
    FragmentState {
        module: shader,
        entry_point: Some("fs_main"),
        compilation_options: Default::default(),
        targets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Low zooms are smoothed, high zooms stay sharp.
    #[test]
    fn filter_switches_at_threshold() {
        assert_eq!(filter_for_zoom(1.0), FilterMode::Linear);
        assert_eq!(filter_for_zoom(1.99), FilterMode::Linear);
        assert_eq!(filter_for_zoom(2.0), FilterMode::Nearest);
        assert_eq!(filter_for_zoom(64.0), FilterMode::Nearest);
    }

    /// Mip count follows the size and is capped.
    #[test]
    fn mip_levels_capped() {
        assert_eq!(mip_levels(1, 1), 1);
        assert_eq!(mip_levels(64, 64), 7);
        assert_eq!(mip_levels(4000, 3000), 7);
        assert_eq!(mip_levels(32, 8), 6);
    }

    /// Tile rects shrink per level and are clipped to the level extent.
    #[test]
    fn level_rect_clips() {
        assert_eq!(level_rect((64, 0), 1, (200, 100)), Some((32, 0, 32, 32)));
        assert_eq!(level_rect((192, 0), 0, (200, 100)), Some((192, 0, 8, 64)));
        assert_eq!(level_rect((192, 0), 2, (200, 100)), Some((48, 0, 2, 16)));
        assert_eq!(level_rect((64, 0), 0, (64, 64)), None);
        assert_eq!(level_rect((0, 0), 6, (64, 64)), Some((0, 0, 1, 1)));
    }

    /// Padding keeps pixels and fills the rest with transparent black.
    #[test]
    fn pad_tile_fills_transparent() {
        let out = pad_tile(&[9u8; 4 * 2 * 3], 2, 3);
        assert_eq!(out.len(), 4 * 64 * 64);
        assert_eq!(out[..8], [9; 8]);
        assert_eq!(out[8..12], [0; 4]);
        assert_eq!(out[4 * 64 * 3], 0);
        assert_eq!(out[4 * 64 * 2], 9);
    }

    /// Cropping extracts the right rows.
    #[test]
    fn crop_extracts_rect() {
        let img: Vec<u8> = (0..16).flat_map(|p| [p as u8; 4]).collect();
        assert_eq!(crop(&img, 4, (1, 2), (2, 1)), [9, 9, 9, 9, 10, 10, 10, 10]);
    }

    /// An identity viewport leaves the uv unchanged.
    #[test]
    fn identity_viewport_keeps_uv() {
        let size = Vec2::new(1024.0, 768.0);
        let m = uv_matrix(&Viewport::default(), size, size);
        let uv = m.transform_point2(Vec2::new(0.25, 0.75));
        assert!((uv - Vec2::new(0.25, 0.75)).length() < 1e-5);
    }

    /// A canvas of another size than the window is not stretched: one pixel stays one pixel.
    #[test]
    fn canvas_is_not_stretched_to_window() {
        let screen = Vec2::new(800.0, 600.0);
        let canvas = Vec2::new(1000.0, 1000.0);
        let m = uv_matrix(&Viewport::default(), screen, canvas);
        let uv = m.transform_point2(Vec2::new(0.5, 0.5));
        assert!((uv - Vec2::new(0.4, 0.3)).length() < 1e-5);
    }

    /// Zooming maps the uv around the offset.
    #[test]
    fn zoom_maps_uv_around_offset() {
        let v = Viewport {
            zoom: 2.0,
            ..Default::default()
        };
        let size = Vec2::new(100.0, 100.0);
        let uv = uv_matrix(&v, size, size).transform_point2(Vec2::new(0.5, 0.5));
        assert!((uv - Vec2::new(0.25, 0.25)).length() < 1e-5);
    }
}
