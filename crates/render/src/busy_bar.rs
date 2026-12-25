//! GPU 着色器驱动的平滑流光/不确定进度条动画（WGSL）。
//!
//! 特点：
//! - 仅传递 64 字节 uniform（矩形区域、屏幕尺寸、单调时间、强调色与轨道色）
//! - 全部光晕、双彗星波、抗锯齿圆角与 sRGB→Linear 色彩空间转换均在片元着色器内完成
//! - 即使在 SSH 握手、AI 等待、SFTP 拉取目录或设置保存期间也保持 60fps 顺滑动画，零 CPU 顶点重建

use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, Device, Queue, RenderPipeline, TextureFormat,
};

use crate::color::Color;

/// 传给 WGSL 着色器的进度条参数（64 bytes，16 字节对齐）。
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BusyBarUniform {
    /// 目标矩形 `[x, y, w, h]`（物理像素）
    pub rect: [f32; 4],
    /// 视口尺寸 `[screen_w, screen_h]`（物理像素）
    pub screen: [f32; 2],
    /// 单调递增秒数
    pub time: f32,
    /// 亮度/脉冲强度（默认 `1.0`）
    pub intensity: f32,
    /// 主流光色（sRGB RGBA）
    pub accent: [f32; 4],
    /// 轨道底色（sRGB RGBA）
    pub track: [f32; 4],
}

impl BusyBarUniform {
    pub fn new(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        screen_w: u32,
        screen_h: u32,
        time: f32,
        accent: Color,
        track: Color,
    ) -> Self {
        Self {
            rect: [x, y, w.max(0.0), h.max(0.0)],
            screen: [screen_w.max(1) as f32, screen_h.max(1) as f32],
            time,
            intensity: 1.0,
            accent: accent.0,
            track: track.0,
        }
    }
}

/// GPU 着色器流光进度条渲染器。
pub struct BusyBarRenderer {
    pipeline: RenderPipeline,
    uniform_buffer: Buffer,
    bind_group: BindGroup,
    #[allow(dead_code)]
    bind_group_layout: BindGroupLayout,
    active: bool,
}

impl BusyBarRenderer {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tether busy bar shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let init = BusyBarUniform::new(
            0.0,
            0.0,
            0.0,
            0.0,
            1,
            1,
            0.0,
            Color([0.35, 0.72, 1.0, 1.0]),
            Color([0.15, 0.17, 0.22, 0.45]),
        );

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tether busy bar uniform"),
            contents: bytemuck::bytes_of(&init),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("tether busy bar bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tether busy bar bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tether busy bar pipeline layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tether busy bar pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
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

        Self {
            pipeline,
            uniform_buffer,
            bind_group,
            bind_group_layout,
            active: false,
        }
    }

    pub fn prepare(&mut self, queue: &Queue, uniform: &BusyBarUniform) {
        self.active = uniform.rect[2] > 0.0 && uniform.rect[3] > 0.0;
        if self.active {
            queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniform));
        }
    }

    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.active {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..1);
    }
}

/// 纯函数：计算不确定进度条双彗星在 `[0, 1]` 上的归一化中心位置，供单测校验周期连续性。
pub fn comet_positions(time_secs: f32) -> (f32, f32) {
    let p1 = (time_secs * 0.72).rem_euclid(1.45) - 0.22;
    let p2 = (time_secs * 1.18 + 0.55).rem_euclid(1.65) - 0.30;
    (p1, p2)
}

const SHADER: &str = r#"
struct BusyBarUniform {
    rect: vec4<f32>,
    screen: vec2<f32>,
    time: f32,
    intensity: f32,
    accent: vec4<f32>,
    track: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: BusyBarUniform;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local_px: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let pad_y = 2.0;
    let rx = u.rect.x;
    let ry = u.rect.y - pad_y;
    let rw = u.rect.z;
    let rh = u.rect.w + pad_y * 2.0;

    let px = rx + c.x * rw;
    let py = ry + c.y * rh;
    let ndc_x = (px / u.screen.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (py / u.screen.y) * 2.0;

    var out: VertexOutput;
    out.clip_position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = vec2<f32>(c.x, (py - u.rect.y) / max(u.rect.w, 1.0));
    out.local_px = vec2<f32>((c.x - 0.5) * rw, (py - (u.rect.y + u.rect.w * 0.5)));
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
    let half_s = vec2<f32>(u.rect.z * 0.5, u.rect.w * 0.5);
    let radius = min(half_s.x, half_s.y);
    let dist = sd_rounded_box(in.local_px, half_s, radius);

    // 轨道主体抗锯齿覆盖率
    let bar_mask = clamp(0.5 - dist, 0.0, 1.0);
    // 柔和外发光晕
    let glow_mask = exp(-max(dist, 0.0) * 0.85) * 0.35;

    // 双彗星流光（主彗星 + 高速辅光波）
    let t = u.time;
    let p1 = (t * 0.72) % 1.45 - 0.22;
    let p2 = (t * 1.18 + 0.55) % 1.65 - 0.30;

    let d1 = abs(in.uv.x - p1);
    let d2 = abs(in.uv.x - p2);
    let comet1 = smoothstep(0.24, 0.0, d1);
    let comet2 = smoothstep(0.16, 0.0, d2) * 0.72;
    // 微微呼吸的全局流光
    let shimmer = 0.08 + 0.06 * sin(t * 4.2 + in.uv.x * 10.0);
    // 彗星头部高亮白光
    let core = smoothstep(0.065, 0.0, d1) * 0.55;

    let energy = clamp((comet1 + comet2 + shimmer) * u.intensity, 0.0, 1.0);

    let track_lin = to_linear(u.track);
    let accent_lin = to_linear(u.accent);
    let bright_lin = mix(accent_lin.rgb, vec3<f32>(1.0, 1.0, 1.0), core);

    let bar_rgb = mix(track_lin.rgb, bright_lin, energy);
    let bar_a = mix(track_lin.a, accent_lin.a, energy) * bar_mask;

    let out_rgb = mix(bright_lin, bar_rgb, bar_mask);
    let out_a = clamp(bar_a + glow_mask * energy * accent_lin.a, 0.0, 1.0);
    if (out_a <= 0.002) {
        discard;
    }
    return vec4<f32>(out_rgb, out_a);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_layout_is_64_bytes_aligned() {
        assert_eq!(std::mem::size_of::<BusyBarUniform>(), 64);
        assert_eq!(std::mem::size_of::<BusyBarUniform>() % 16, 0);
    }

    #[test]
    fn comet_positions_advance_smoothly_and_wrap() {
        let (a1, a2) = comet_positions(0.0);
        let (b1, b2) = comet_positions(0.5);
        assert!(b1 > a1);
        assert!(b2 > a2);
        // 超过完整周期后保持在合理可视区间附近
        let (c1, c2) = comet_positions(100.0);
        assert!((-0.35..=1.40).contains(&c1));
        assert!((-0.35..=1.40).contains(&c2));
    }
}
