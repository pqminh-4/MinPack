//! Real-time DirectX 12 (`wgpu`) WGSL Fragment Shader for Iced 0.14.
//! Renders silky iridescent aurora/prism light ribbons with exact sRGB -> Linear conversion,
//! aspect-ratio correction, and proper viewport/scissor clipping for Obsidian Prism & Welcome.

use crate::theme::ThemePreset;
use iced::Rectangle;
use iced::mouse;
use iced::wgpu;
use iced::widget::shader::{self, Viewport};

#[derive(Debug, Clone)]
pub struct PrismBackdrop {
    pub time: f32,
    pub preset: ThemePreset,
}

impl PrismBackdrop {
    pub fn new(time: f32, preset: ThemePreset) -> Self {
        Self { time, preset }
    }
}

#[derive(Debug)]
pub struct PrismPrimitive {
    time: f32,
    preset_id: f32,
    bounds_x: f32,
    bounds_y: f32,
    bounds_w: f32,
    bounds_h: f32,
}

pub struct PrismPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    is_srgb_target: bool,
}

const WGSL_SRC: &str = r#"
struct Uniforms {
    time: f32,
    preset: f32,
    width: f32,
    height: f32,
    is_srgb: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 3.0,  1.0)
    );
    var out: VsOut;
    let p = positions[idx];
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn srgb_to_linear_channel(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn encode_target(srgb: vec3<f32>) -> vec3<f32> {
    if (u.is_srgb > 0.5) {
        return vec3<f32>(
            srgb_to_linear_channel(clamp(srgb.r, 0.0, 1.0)),
            srgb_to_linear_channel(clamp(srgb.g, 0.0, 1.0)),
            srgb_to_linear_channel(clamp(srgb.b, 0.0, 1.0))
        );
    }
    return clamp(srgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let diag = clamp(uv.x * 0.60 + uv.y * 0.40, 0.0, 1.0);
    let px = uv * vec2<f32>(max(u.width, 1.0), max(u.height, 1.0));

    var srgb = vec3<f32>(0.072, 0.068, 0.076);
    if (u.preset < 0.5) {
        // Preset 0: Sequoia Terracotta (Warm Terracotta Amber top-left -> Cool Bronze Slate bottom-right)
        let tl = vec3<f32>(0.145, 0.102, 0.088);
        let mid = vec3<f32>(0.078, 0.074, 0.082);
        let br = vec3<f32>(0.088, 0.102, 0.128);
        srgb = mix(tl, mid, smoothstep(0.0, 0.50, diag));
        srgb = mix(srgb, br, smoothstep(0.46, 1.0, diag));
    } else if (u.preset < 1.5) {
        // Preset 1: Obsidian Slate (Neutral Graphite -> Cool Indigo Slate)
        let tl = vec3<f32>(0.095, 0.102, 0.145);
        let mid = vec3<f32>(0.070, 0.072, 0.086);
        let br = vec3<f32>(0.102, 0.096, 0.098);
        srgb = mix(tl, mid, smoothstep(0.0, 0.50, diag));
        srgb = mix(srgb, br, smoothstep(0.46, 1.0, diag));
    } else if (u.preset < 2.5) {
        // Preset 2: Warm Porcelain (Soft Terracotta Warmth -> Alabaster -> Cool Mist Slate)
        let tl = vec3<f32>(0.968, 0.946, 0.925);
        let mid = vec3<f32>(0.962, 0.956, 0.944);
        let br = vec3<f32>(0.924, 0.938, 0.956);
        srgb = mix(tl, mid, smoothstep(0.0, 0.50, diag));
        srgb = mix(srgb, br, smoothstep(0.46, 1.0, diag));
    } else {
        // Preset 3: Vault Bronze (Champagne Bronze -> Charcoal -> Muted Plum)
        let tl = vec3<f32>(0.135, 0.114, 0.082);
        let mid = vec3<f32>(0.078, 0.074, 0.068);
        let br = vec3<f32>(0.106, 0.096, 0.134);
        srgb = mix(tl, mid, smoothstep(0.0, 0.50, diag));
        srgb = mix(srgb, br, smoothstep(0.46, 1.0, diag));
    }

    // Ultra-subtle architectural hairline grid (64px)
    let pitch = 64.0;
    let gx = abs(fract(px.x / pitch) - 0.5) * pitch;
    let gy = abs(fract(px.y / pitch) - 0.5) * pitch;
    let line = 1.0 - smoothstep(0.0, 1.15, min(gx, gy));
    let is_light = (u.preset >= 1.5 && u.preset < 2.5);
    let grid_col = select(vec3<f32>(0.16, 0.155, 0.17), vec3<f32>(0.84, 0.83, 0.81), is_light);
    srgb = mix(srgb, grid_col, line * 0.12);

    return vec4<f32>(encode_target(srgb), 1.0);
}
"#;

impl shader::Pipeline for PrismPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MinPack Prism WGSL"),
            source: wgpu::ShaderSource::Wgsl(WGSL_SRC.into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("MinPack Prism Uniforms"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("MinPack Prism BGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("MinPack Prism BG"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("MinPack Prism Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        // Opaque shader output — `blend: None` avoids redundant GPU framebuffer read-modify-write
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MinPack Prism Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            uniform_buf,
            bind_group,
            is_srgb_target: format.is_srgb(),
        }
    }
}

impl shader::Primitive for PrismPrimitive {
    type Pipeline = PrismPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let w = (bounds.width * scale).max(1.0);
        let h = (bounds.height * scale).max(1.0);
        let is_srgb: f32 = if pipeline.is_srgb_target { 1.0 } else { 0.0 };
        let mut bytes = [0u8; 32];
        bytes[0..4].copy_from_slice(&self.time.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.preset_id.to_le_bytes());
        bytes[8..12].copy_from_slice(&w.to_le_bytes());
        bytes[12..16].copy_from_slice(&h.to_le_bytes());
        bytes[16..20].copy_from_slice(&is_srgb.to_le_bytes());
        queue.write_buffer(&pipeline.uniform_buf, 0, &bytes);
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        if clip_bounds.width == 0 || clip_bounds.height == 0 {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("MinPack Prism Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_scissor_rect(
            clip_bounds.x,
            clip_bounds.y,
            clip_bounds.width,
            clip_bounds.height,
        );
        // Set viewport from actual widget bounds (clamped to >= 1px) so scrolling/clipping never warps UV
        let vp_w = self.bounds_w.max(clip_bounds.width as f32).max(1.0);
        let vp_h = self.bounds_h.max(clip_bounds.height as f32).max(1.0);
        pass.set_viewport(
            self.bounds_x.min(clip_bounds.x as f32),
            self.bounds_y.min(clip_bounds.y as f32),
            vp_w,
            vp_h,
            0.0,
            1.0,
        );
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl<M> shader::Program<M> for PrismBackdrop {
    type State = ();
    type Primitive = PrismPrimitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        bounds: Rectangle,
    ) -> Self::Primitive {
        let preset_id = match self.preset {
            ThemePreset::CosmicAurora => 0.0,
            ThemePreset::ObsidianPrism => 1.0,
            ThemePreset::SwissPorcelain => 2.0,
            ThemePreset::HyperionVault => 3.0,
        };
        PrismPrimitive {
            time: self.time,
            preset_id,
            bounds_x: bounds.x,
            bounds_y: bounds.y,
            bounds_w: bounds.width,
            bounds_h: bounds.height,
        }
    }
}
