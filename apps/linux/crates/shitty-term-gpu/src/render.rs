//! The iced shader widget: a [`Program`] that turns a terminal snapshot
//! into premultiplied-alpha instances, a [`Primitive`] that uploads them,
//! and a [`Pipeline`] that draws them with the terminal WGSL.
//!
//! Instance order is background → images → glyphs → decorations → cursor →
//! preedit, so images sit over backgrounds but under text and overlays.

use std::sync::{Arc, Mutex};

use iced::widget::shader::{self, Program};
use iced::wgpu;
use iced::{Color, Rectangle, mouse};
use shitty_vt::{Cell, ColorSource, Rgb, TerminalSnapshot, ffi};
use wgpu::util::DeviceExt;

use crate::atlas::{FontSystem, GlyphAtlas, GlyphKey};
use crate::metrics::{CellMetrics, cell_rect};
use crate::shader::WGSL;
use crate::sixel::SixelCache;
use crate::theme::TerminalTheme;

/// One drawable quad. Matches the WGSL `VertexInput` locations.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub uv: [f32; 4],
    pub kind: u32,
    pub style: u32,
    pub _pad: [u32; 2],
}

impl Instance {
    fn quad(rect: Rectangle, color: [f32; 4], kind: u32, style: u32) -> Instance {
        Instance {
            rect: [rect.x, rect.y, rect.width, rect.height],
            color,
            uv: [0.0; 4],
            kind,
            style,
            _pad: [0; 2],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    viewport: [f32; 2],
    scale: f32,
    _pad: f32,
}

/// The terminal shader program. Owns the snapshot and shared font/atlas
/// state; input is handled separately through [`crate::input`].
pub struct TerminalProgram {
    pub snapshot: TerminalSnapshot,
    pub theme: TerminalTheme,
    pub metrics: CellMetrics,
    pub fonts: Arc<Mutex<FontSystem>>,
    pub atlas: Arc<Mutex<GlyphAtlas>>,
    pub focused: bool,
    pub blink_on: bool,
    pub hover_link: Option<(u16, u16)>,
}

impl<Message> Program<Message> for TerminalProgram {
    type State = ();
    type Primitive = TerminalPrimitive;

    fn draw(&self, _: &(), _: mouse::Cursor, bounds: Rectangle) -> TerminalPrimitive {
        let instances = self.build_instances(bounds);
        let mut atlas = self.atlas.lock().unwrap();
        let atlas_pixels = if atlas.take_dirty() {
            let (w, h) = atlas.size();
            Some((atlas.pixels().to_vec(), w, h))
        } else {
            None
        };
        let images = self
            .snapshot
            .images
            .iter()
            .map(|i| (i.id, i.rgba.clone(), i.width_px, i.height_px))
            .collect();
        TerminalPrimitive {
            instances,
            atlas_pixels,
            images,
        }
    }

    fn mouse_interaction(&self, _: &(), _: Rectangle, _: mouse::Cursor) -> mouse::Interaction {
        mouse::Interaction::Text
    }
}

impl TerminalProgram {
    fn build_instances(&self, bounds: Rectangle) -> Vec<Instance> {
        let alpha = self.theme.effective_bg_alpha();
        let mut fonts = self.fonts.lock().unwrap();
        let mut atlas = self.atlas.lock().unwrap();

        let mut background = Vec::new();
        let mut glyphs = Vec::new();
        let mut decorations = Vec::new();
        let mut cursor = Vec::new();
        let mut preedit = Vec::new();

        for (row_index, snapshot_row) in self.snapshot.rows_data.iter().enumerate() {
            let row = row_index as u16;
            for positioned in &snapshot_row.cells {
                let cell = &positioned.cell;
                let rect = cell_rect(bounds, self.metrics, positioned.column, row);
                let (bg, fg) = resolve_colors(cell, &self.theme, alpha);
                background.push(Instance::quad(rect, bg, 0, 0));

                if !cell.text.is_empty() {
                    let italic = u32::from(cell.attributes) & ffi::ATTR_ITALIC != 0;
                    if let Some(instance) = glyph_instance(
                        &mut fonts, &mut atlas, &cell.text, cell.is_bold(), italic, rect, fg,
                        self.metrics.height,
                    ) {
                        glyphs.push(instance);
                    }
                }

                let underline = rgba(cell.underline_color, 1.0);
                if cell.underline_style > 0 {
                    decorations.push(Instance::quad(rect, underline, 2, u32::from(cell.underline_style)));
                }
                if u32::from(cell.attributes) & ffi::ATTR_STRIKE != 0 {
                    decorations.push(Instance::quad(rect, fg, 5, 0));
                }
                if u32::from(cell.attributes) & ffi::ATTR_OVERLINE != 0 {
                    decorations.push(Instance::quad(rect, fg, 5, 1));
                }
                if cell.is_hyperlink() && self.hover_link == Some((positioned.column, row)) {
                    decorations.push(Instance::quad(rect, underline, 2, 1));
                }
            }
        }

        let mut images = Vec::new();
        for image in &self.snapshot.images {
            let origin = cell_rect(bounds, self.metrics, image.column, image.row);
            let rect = Rectangle {
                x: origin.x,
                y: origin.y,
                width: f32::from(image.cell_columns) * self.metrics.width,
                height: f32::from(image.cell_rows) * self.metrics.height,
            };
            let mut instance = Instance::quad(rect, [1.0; 4], 4, 0);
            instance.uv = [0.0, 0.0, 1.0, 1.0];
            images.push(instance);
        }

        let state = self.snapshot.cursor;
        if state.visible && state.style > 0 && state.row < self.snapshot.rows {
            let style = if self.focused {
                if self.blink_on { state.style } else { 0 }
            } else {
                2 // unfocused: hollow block
            };
            if style > 0 {
                let rect = cell_rect(bounds, self.metrics, state.column, state.row);
                cursor.push(Instance::quad(rect, color_rgba(self.theme.cursor, 1.0), 3, u32::from(style)));
            }
        }

        for pre in &self.snapshot.preedit {
            let rect = cell_rect(bounds, self.metrics, pre.column, pre.row);
            let (bg, fg) = resolve_colors(&pre.cell, &self.theme, alpha);
            preedit.push(Instance::quad(rect, bg, 0, 0));
            if !pre.cell.text.is_empty() {
                let italic = u32::from(pre.cell.attributes) & ffi::ATTR_ITALIC != 0;
                if let Some(instance) = glyph_instance(
                    &mut fonts, &mut atlas, &pre.cell.text, pre.cell.is_bold(), italic, rect, fg,
                    self.metrics.height,
                ) {
                    preedit.push(instance);
                }
            }
        }

        let mut out = background;
        out.extend(images);
        out.extend(glyphs);
        out.extend(decorations);
        out.extend(cursor);
        out.extend(preedit);
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn glyph_instance(
    fonts: &mut FontSystem,
    atlas: &mut GlyphAtlas,
    text: &str,
    bold: bool,
    italic: bool,
    rect: Rectangle,
    fg: [f32; 4],
    height: f32,
) -> Option<Instance> {
    let face = fonts.face_for(text, bold, italic)?;
    let raster = fonts.rasterize(text, face, height)?;
    let key = GlyphKey {
        cluster: text.to_string(),
        face,
        size_tenths: (height * 10.0).round() as u32,
    };
    let entry = atlas.get_or_insert(key, &raster);
    let (aw, ah) = atlas.size();
    // Baseline approximated at 80% of the cell height; bearings place the
    // raster relative to the pen.
    let baseline = rect.y + height * 0.8;
    let glyph_rect = Rectangle {
        x: rect.x + entry.bearing_x as f32,
        y: baseline - entry.bearing_y as f32,
        width: entry.w as f32,
        height: entry.h as f32,
    };
    let mut instance = Instance::quad(glyph_rect, fg, 1, 0);
    instance.uv = [
        entry.x as f32 / aw as f32,
        entry.y as f32 / ah as f32,
        entry.w as f32 / aw as f32,
        entry.h as f32 / ah as f32,
    ];
    Some(instance)
}

fn rgba(rgb: Rgb, a: f32) -> [f32; 4] {
    [
        f32::from(rgb.0) / 255.0,
        f32::from(rgb.1) / 255.0,
        f32::from(rgb.2) / 255.0,
        a,
    ]
}

fn color_rgba(c: Color, a: f32) -> [f32; 4] {
    [c.r, c.g, c.b, a]
}

fn swap_rgb(a: &mut [f32; 4], b: &mut [f32; 4]) {
    for i in 0..3 {
        std::mem::swap(&mut a[i], &mut b[i]);
    }
}

/// Resolve a cell's background and foreground to premultiplied-ready rgba.
/// Returns `(background, foreground)`.
fn resolve_colors(cell: &Cell, theme: &TerminalTheme, alpha: f32) -> ([f32; 4], [f32; 4]) {
    let base_fg = rgba(cell.foreground, 1.0);
    let base_bg = rgba(cell.background, alpha);
    let mut fg = base_fg;
    let mut bg = base_bg;
    if cell.is_inverse() {
        swap_rgb(&mut fg, &mut bg);
    }
    if cell.is_selected() {
        bg = theme
            .selection_bg
            .map(|c| color_rgba(c, alpha))
            .unwrap_or([base_fg[0], base_fg[1], base_fg[2], alpha]);
        fg = theme
            .selection_fg
            .map(|c| color_rgba(c, 1.0))
            .unwrap_or([base_bg[0], base_bg[1], base_bg[2], 1.0]);
    }
    if cell.is_conceal() {
        fg = bg;
    }
    if cell.is_faint() {
        fg[3] *= 0.5;
    }
    if theme.bold_colors && cell.is_bold() {
        if let ColorSource::Indexed(i) = cell.foreground_source {
            if i < 8 {
                fg = color_rgba(theme.palette[usize::from(i) + 8], fg[3]);
            }
        }
    }
    (bg, fg)
}

/// The CPU-built draw list handed to the GPU pipeline.
#[derive(Debug)]
pub struct TerminalPrimitive {
    instances: Vec<Instance>,
    atlas_pixels: Option<(Vec<u8>, u32, u32)>,
    images: Vec<(u64, Vec<u8>, u32, u32)>,
}

impl shader::Primitive for TerminalPrimitive {
    type Pipeline = TerminalPipeline;

    fn prepare(
        &self,
        pipeline: &mut TerminalPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        if let Some((pixels, w, h)) = &self.atlas_pixels {
            let (w, h) = (*w, *h);
            if pipeline.atlas.2 != w || pipeline.atlas.3 != h {
                let (texture, bind) = make_atlas(
                    device,
                    &pipeline.atlas_layout,
                    &pipeline.uniform_buf,
                    &pipeline.sampler,
                    w,
                    h,
                );
                pipeline.atlas = (texture, bind, w, h);
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &pipeline.atlas.0,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }

        let image_layout = &pipeline.image_layout;
        for (id, rgba, w, h) in &self.images {
            pipeline.images.get_or_insert(*id, || {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("shitty-term-gpu sixel"),
                    size: wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(*h),
                    },
                    wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
                );
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("shitty-term-gpu sixel bind"),
                    layout: image_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    }],
                });
                (texture, bind)
            });
        }

        if !self.instances.is_empty() {
            let bytes = bytemuck::cast_slice(&self.instances);
            if pipeline.instance_cap < bytes.len() {
                pipeline.instance_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("shitty-term-gpu instances"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                pipeline.instance_cap = bytes.len();
            }
            if let Some(buffer) = &pipeline.instance_buf {
                queue.write_buffer(buffer, 0, bytes);
            }
        }

        let physical = viewport.physical_size();
        let uniforms = Uniforms {
            viewport: [physical.width as f32, physical.height as f32],
            scale: viewport.scale_factor(),
            _pad: 0.0,
        };
        queue.write_buffer(&pipeline.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
    }

    fn draw(&self, pipeline: &TerminalPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let count = self.instances.len();
        if count == 0 {
            return true;
        }
        let Some(instance_buf) = &pipeline.instance_buf else {
            return true;
        };
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.atlas.1, &[]);
        pass.set_vertex_buffer(0, instance_buf.slice(..));

        let mut i = 0;
        let mut image_index = 0;
        while i < count {
            if self.instances[i].kind == 4 {
                let id = self.images[image_index].0;
                let start = i;
                while i < count && self.instances[i].kind == 4 {
                    if self.images[image_index].0 != id {
                        break;
                    }
                    image_index += 1;
                    i += 1;
                }
                let bind = pipeline
                    .images
                    .peek(id)
                    .map(|(_, bind)| bind)
                    .unwrap_or(&pipeline.dummy_image);
                pass.set_bind_group(1, bind, &[]);
                pass.draw(0..6, start as u32..i as u32);
            } else {
                let start = i;
                while i < count && self.instances[i].kind != 4 {
                    i += 1;
                }
                pass.set_bind_group(1, &pipeline.dummy_image, &[]);
                pass.draw(0..6, start as u32..i as u32);
            }
        }
        true
    }
}

/// Shared GPU renderer for [`TerminalPrimitive`].
pub struct TerminalPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    atlas_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    atlas: (wgpu::Texture, wgpu::BindGroup, u32, u32),
    dummy_image: wgpu::BindGroup,
    images: SixelCache<(wgpu::Texture, wgpu::BindGroup)>,
    instance_buf: Option<wgpu::Buffer>,
    instance_cap: usize,
}

impl shader::Pipeline for TerminalPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shitty-term-gpu group0"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shitty-term-gpu group1"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shitty-term-gpu layout"),
            bind_group_layouts: &[&atlas_layout, &image_layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shitty-term-gpu shader"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shitty-term-gpu pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4,
                        1 => Float32x4,
                        2 => Float32x4,
                        3 => Uint32,
                        4 => Uint32,
                    ],
                }],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Cw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shitty-term-gpu uniforms"),
            contents: bytemuck::bytes_of(&Uniforms { viewport: [1.0, 1.0], scale: 1.0, _pad: 0.0 }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let (atlas_texture, atlas_bind) =
            make_atlas(device, &atlas_layout, &uniform_buf, &sampler, 1, 1);
        let dummy_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shitty-term-gpu dummy image"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy_view = dummy_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let dummy_image = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shitty-term-gpu dummy image bind"),
            layout: &image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&dummy_view),
            }],
        });

        TerminalPipeline {
            pipeline,
            uniform_buf,
            sampler,
            atlas_layout,
            image_layout,
            atlas: (atlas_texture, atlas_bind, 1, 1),
            dummy_image,
            images: SixelCache::new(64),
            instance_buf: None,
            instance_cap: 0,
        }
    }

    fn trim(&mut self) {}
}

fn make_atlas(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shitty-term-gpu atlas"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("shitty-term-gpu atlas bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniform_buf,
                    offset: 0,
                    size: None,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    (texture, bind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> TerminalTheme {
        TerminalTheme {
            default_fg: Color::WHITE,
            default_bg: Color::BLACK,
            cursor: Color::WHITE,
            palette: [Color::from_rgb8(200, 0, 0); 16],
            selection_fg: Some(Color::from_rgb8(255, 255, 255)),
            selection_bg: Some(Color::from_rgb8(0, 0, 255)),
            background_opacity: 1.0,
            reduce_transparency: false,
            bold_colors: false,
        }
    }

    fn cell(fg: Rgb, bg: Rgb, attributes: u16) -> Cell {
        Cell {
            text: "X".into(),
            foreground: fg,
            background: bg,
            underline_color: Rgb(0, 0, 0),
            attributes,
            underline_style: 0,
            width: 1,
            foreground_source: ColorSource::Direct,
            background_source: ColorSource::Direct,
            underline_source: ColorSource::Direct,
        }
    }

    #[test]
    fn selected_uses_selection_colors() {
        let c = cell(Rgb(255, 0, 0), Rgb(0, 0, 0), ffi::ATTR_SELECTED as u16);
        let (bg, fg) = resolve_colors(&c, &theme(), 1.0);
        assert_eq!(bg, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(fg, [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn selected_without_colors_swaps() {
        let mut t = theme();
        t.selection_fg = None;
        t.selection_bg = None;
        let c = cell(Rgb(255, 0, 0), Rgb(0, 0, 0), ffi::ATTR_SELECTED as u16);
        let (bg, fg) = resolve_colors(&c, &t, 0.6);
        // bg takes the original fg (red) at effective alpha; fg takes bg (black).
        assert_eq!(bg, [1.0, 0.0, 0.0, 0.6]);
        assert_eq!(fg, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn inverse_swaps_fg_bg() {
        let c = cell(Rgb(255, 0, 0), Rgb(0, 0, 0), ffi::ATTR_INVERSE as u16);
        let (bg, fg) = resolve_colors(&c, &theme(), 0.6);
        assert_eq!(fg, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(bg, [1.0, 0.0, 0.0, 0.6]);
    }

    #[test]
    fn conceal_makes_fg_equal_bg() {
        let c = cell(Rgb(255, 0, 0), Rgb(0, 0, 0), ffi::ATTR_CONCEAL as u16);
        let (bg, fg) = resolve_colors(&c, &theme(), 1.0);
        assert_eq!(fg, bg);
    }

    #[test]
    fn faint_halves_fg_alpha() {
        let c = cell(Rgb(255, 0, 0), Rgb(0, 0, 0), ffi::ATTR_FAINT as u16);
        let (_, fg) = resolve_colors(&c, &theme(), 1.0);
        assert_eq!(fg[3], 0.5);
    }

    #[test]
    fn bold_colors_brightens_low_indexed() {
        let mut t = theme();
        t.bold_colors = true;
        t.palette[9] = Color::from_rgb8(255, 80, 80);
        let mut c = cell(Rgb(120, 0, 0), Rgb(0, 0, 0), ffi::ATTR_BOLD as u16);
        c.foreground_source = ColorSource::Indexed(1);
        let (_, fg) = resolve_colors(&c, &t, 1.0);
        assert_eq!(&fg[..3], &[255.0 / 255.0, 80.0 / 255.0, 80.0 / 255.0]);
    }

    #[test]
    fn instance_carries_resolved_background() {
        let c = cell(Rgb(255, 0, 0), Rgb(0, 255, 0), 0);
        let (bg, _) = resolve_colors(&c, &theme(), 1.0);
        let rect = Rectangle { x: 0.0, y: 0.0, width: 8.0, height: 16.0 };
        let instance = Instance::quad(rect, bg, 0, 0);
        assert_eq!(instance.color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(instance.kind, 0);
        assert_eq!(instance.rect, [0.0, 0.0, 8.0, 16.0]);
    }
}
