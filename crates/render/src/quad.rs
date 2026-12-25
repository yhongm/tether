//! QuadRenderer：基于 SDF WGSL 着色器的 GPU 矩形渲染器。
//!
//! 支持：
//! - 锐利直角纯色矩形（终端背景单元格、分隔线、矢量图标）
//! - 抗锯齿圆角矩形（`radius`）
//! - 单次 draw call 内描边（`border_width` / `border_color`）
//! - 柔和 SDF 投影（`shadow_blur`）
//! - 准确的 sRGB → Linear 色彩空间转换（匹配 sRGB surface）

use bytemuck::{Pod, Zeroable};
use wgpu::{Device, Queue, TextureFormat};

use crate::Color;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct QuadVertex {
    /// 顶点 NDC 坐标
    pub position: [f32; 2],
    /// 当前像素相对矩形中心的偏移（px）
    pub local_pos: [f32; 2],
    /// 矩形半宽高（px）
    pub half_size: [f32; 2],
    /// 填充色（sRGB 0..1，着色器内转 Linear）
    pub color: [f32; 4],
    /// 描边色（sRGB 0..1，着色器内转 Linear）
    pub border_color: [f32; 4],
    /// `[radius, border_width, shadow_blur, _reserved]`
    pub params: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct Quad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: Color,
    /// 四角圆角半径（px）。0 = 直角。
    pub radius: f32,
    /// 内描边宽度（px）。0 = 无描边。
    pub border_width: f32,
    /// 内描边颜色。
    pub border_color: Color,
    /// 柔和投影模糊半径（px）。>0 时按 SDF 投影渲染。
    pub shadow_blur: f32,
}

impl Default for Quad {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            color: Color::TRANSPARENT,
            radius: 0.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow_blur: 0.0,
        }
    }
}

impl Quad {
    /// 锐利纯色矩形。
    pub const fn rect(x: f32, y: f32, w: f32, h: f32, color: Color) -> Self {
        Self {
            x,
            y,
            w,
            h,
            color,
            radius: 0.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow_blur: 0.0,
        }
    }

    /// 抗锯齿圆角填充矩形。
    pub const fn rounded(x: f32, y: f32, w: f32, h: f32, color: Color, radius: f32) -> Self {
        Self {
            x,
            y,
            w,
            h,
            color,
            radius,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow_blur: 0.0,
        }
    }

    /// 带圆角与内描边的现代卡片/控件矩形（单次 draw call 完成填充 + 抗锯齿描边）。
    pub const fn panel(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        radius: f32,
        border_width: f32,
        border_color: Color,
    ) -> Self {
        Self {
            x,
            y,
            w,
            h,
            color,
            radius,
            border_width,
            border_color,
            shadow_blur: 0.0,
        }
    }

    /// 柔和 SDF 投影。
    pub const fn shadow(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        radius: f32,
        blur: f32,
    ) -> Self {
        Self {
            x,
            y,
            w,
            h,
            color,
            radius,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow_blur: blur,
        }
    }
}

pub struct QuadRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    vertices: Vec<QuadVertex>,
    capacity: usize,
}

impl QuadRenderer {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sdf quad shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad pipeline layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });

        let stride = std::mem::size_of::<QuadVertex>() as u64;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sdf quad pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: stride,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 16,
                            shader_location: 2,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 24,
                            shader_location: 3,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 40,
                            shader_location: 4,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 56,
                            shader_location: 5,
                        },
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let initial_cap = 4096;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("quad vertex buffer"),
            size: (initial_cap * std::mem::size_of::<QuadVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            vertex_buffer,
            vertices: Vec::new(),
            capacity: initial_cap,
        }
    }

    fn to_ndc(x: f32, y: f32, sw: f32, sh: f32) -> [f32; 2] {
        [(x / sw) * 2.0 - 1.0, 1.0 - (y / sh) * 2.0]
    }

    /// 准备本帧 SDF 矩形顶点。
    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        quads: &[Quad],
        screen_w: u32,
        screen_h: u32,
    ) {
        self.vertices.clear();
        let sw = screen_w as f32;
        let sh = screen_h as f32;
        for q in quads {
            if q.w <= 0.0 || q.h <= 0.0 {
                continue;
            }
            let half_w = q.w * 0.5;
            let half_h = q.h * 0.5;
            let radius = q.radius.max(0.0).min(half_w.min(half_h));
            let pad = if q.shadow_blur > 0.0 {
                q.shadow_blur
            } else if radius > 0.0 || q.border_width > 0.0 {
                1.0
            } else {
                0.0
            };

            let x0 = q.x - pad;
            let y0 = q.y - pad;
            let x1 = q.x + q.w + pad;
            let y1 = q.y + q.h + pad;
            let lx0 = -half_w - pad;
            let ly0 = -half_h - pad;
            let lx1 = half_w + pad;
            let ly1 = half_h + pad;

            let half_size = [half_w, half_h];
            let color = q.color.0;
            let border_color = q.border_color.0;
            let params = [radius, q.border_width.max(0.0), q.shadow_blur.max(0.0), 0.0];

            let v = |px: f32, py: f32, lx: f32, ly: f32| QuadVertex {
                position: Self::to_ndc(px, py, sw, sh),
                local_pos: [lx, ly],
                half_size,
                color,
                border_color,
                params,
            };

            self.vertices.push(v(x0, y0, lx0, ly0));
            self.vertices.push(v(x1, y0, lx1, ly0));
            self.vertices.push(v(x0, y1, lx0, ly1));
            self.vertices.push(v(x1, y0, lx1, ly0));
            self.vertices.push(v(x1, y1, lx1, ly1));
            self.vertices.push(v(x0, y1, lx0, ly1));
        }

        if self.vertices.len() > self.capacity {
            self.capacity = self.vertices.len().next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("quad vertex buffer"),
                size: (self.capacity * std::mem::size_of::<QuadVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }

        if !self.vertices.is_empty() {
            queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&self.vertices));
        }
    }

    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.vertices.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..self.vertices.len() as u32, 0..1);
    }
}

const SHADER: &str = r#"
struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) local_pos: vec2<f32>,
    @location(2) half_size: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) params: vec4<f32>, // x=radius, y=border_width, z=shadow_blur
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = vec4<f32>(in.position, 0.0, 1.0);
    out.local_pos = in.local_pos;
    out.half_size = in.half_size;
    out.color = in.color;
    out.border_color = in.border_color;
    out.params = in.params;
    return out;
}

fn srgb_to_linear_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn to_linear(col: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(
        srgb_to_linear_ch(col.r),
        srgb_to_linear_ch(col.g),
        srgb_to_linear_ch(col.b),
        col.a,
    );
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let radius = in.params.x;
    let border_w = in.params.y;
    let shadow_blur = in.params.z;

    // 快速通道：纯锐利直角矩形（无圆角/描边/阴影）
    if (radius <= 0.0 && border_w <= 0.0 && shadow_blur <= 0.0) {
        return to_linear(in.color);
    }

    let dist = sd_rounded_box(in.local_pos, in.half_size, radius);
    let fill = to_linear(in.color);

    // 柔和 SDF 投影
    if (shadow_blur > 0.0) {
        let a = 1.0 - smoothstep(-shadow_blur * 0.2, shadow_blur, dist);
        return vec4<f32>(fill.rgb, fill.a * a * a);
    }

    // 抗锯齿外边缘覆盖率
    let outer_alpha = clamp(0.5 - dist, 0.0, 1.0);
    if (outer_alpha <= 0.001) {
        discard;
    }

    if (border_w > 0.0) {
        let inner_alpha = clamp(0.5 - (dist + border_w), 0.0, 1.0);
        let bc = to_linear(in.border_color);
        let rgb = mix(bc.rgb, fill.rgb, inner_alpha);
        let a = mix(bc.a, fill.a, inner_alpha) * outer_alpha;
        return vec4<f32>(rgb, a);
    }

    return vec4<f32>(fill.rgb, fill.a * outer_alpha);
}
"#;
