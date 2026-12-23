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
}

pub struct PrismPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    is_srgb_target: bool,
    phys_viewport: [f32; 4],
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
    let aspect = max(u.width, 1.0) / max(u.height, 1.0);
    let uv = in.uv;
    // Aspect-corrected coordinates prevent stretching across ultrawide / square panes
    let auv = vec2<f32>((uv.x - 0.5) * aspect + 0.5, uv.y);
    let t = u.time * 0.32;

    let w1 = sin(auv.x * 3.8 + t + cos(auv.y * 2.4 - t * 0.55)) * 0.5 + 0.5;
    let w2 = cos(auv.x * 2.9 - auv.y * 3.5 + t * 0.65) * 0.5 + 0.5;
    let ribbon = smoothstep(0.24, 0.96, w1 * 0.64 + w2 * 0.36);

    var srgb = vec3<f32>(0.04, 0.05, 0.08);
    // Preset 0: COSMIC Aurora (Teal + Sapphire)
    if (u.preset < 0.5) {
        let base = vec3<f32>(0.043, 0.062, 0.105);
        let teal = vec3<f32>(0.18, 0.76, 0.84);
        let blue = vec3<f32>(0.14, 0.36, 0.86);
        srgb = base + mix(blue, teal, uv.x) * (ribbon * 0.22);
    } else if (u.preset < 1.5) {
        // Preset 1: Obsidian Prism (Indigo + Cyan + Subtle Violet Refraction)
        let base = vec3<f32>(0.036, 0.042, 0.072);
        let indigo = vec3<f32>(0.45, 0.48, 0.96);
        let cyan = vec3<f32>(0.16, 0.72, 0.96);
        let violet = vec3<f32>(0.68, 0.32, 0.94);
        let sheen = pow(max(0.0, sin((auv.x * 2.1 - auv.y * 0.95) * 3.14159 + t * 0.75)), 4.0);
        srgb = base + mix(indigo, cyan, w1) * (ribbon * 0.21) + violet * (sheen * 0.15);
    } else if (u.preset < 2.5) {
        // Preset 2: Swiss Porcelain (Sunlit Pearl & Soft Silver-Orange Warmth)
        let base = vec3<f32>(0.955, 0.964, 0.980);
        let sky = vec3<f32>(0.85, 0.91, 0.98);
        let warm = vec3<f32>(0.99, 0.93, 0.90);
        srgb = mix(base, mix(sky, warm, uv.x), ribbon * 0.42);
    } else {
        // Preset 3: Hyperion Vault (Nocturnal Slate + Gold & Cipher Violet)
        let base = vec3<f32>(0.046, 0.058, 0.092);
        let gold = vec3<f32>(0.94, 0.70, 0.22);
        let cipher = vec3<f32>(0.48, 0.42, 0.95);
        srgb = base + mix(cipher, gold, smoothstep(0.32, 0.86, uv.x)) * (ribbon * 0.20);
    }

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
            phys_viewport: [0.0, 0.0, 1.0, 1.0],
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
        let x = (bounds.x * scale).max(0.0);
        let y = (bounds.y * scale).max(0.0);
        let w = (bounds.width * scale).max(1.0);
        let h = (bounds.height * scale).max(1.0);
        pipeline.phys_viewport = [x, y, w, h];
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
        // Use strictly physical pixels from `prepare()` (scaled by `viewport.scale_factor()`)
        let [px, py, pw, ph] = pipeline.phys_viewport;
        let vp_w = pw.max(clip_bounds.width as f32).max(1.0);
        let vp_h = ph.max(clip_bounds.height as f32).max(1.0);
        pass.set_viewport(
            px.min(clip_bounds.x as f32),
            py.min(clip_bounds.y as f32),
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
        _bounds: Rectangle,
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
        }
    }
}
