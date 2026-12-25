//! wgpu 渲染器：初始化 GPU 设备 + surface，每帧渲染 Tab 栏 + Grid 到屏幕。

use std::sync::Arc;

use anyhow::Result;
use tether_core::terminal::grid::Grid;
use tether_render::quad::{Quad, QuadRenderer};
use tether_render::{BusyBarRenderer, BusyBarUniform, Color, TextEngine, Theme};
use wgpu::{
    Backends, DeviceDescriptor, Instance, InstanceDescriptor, LoadOp, Operations, PowerPreference,
    PresentMode, RenderPassColorAttachment, RenderPassDescriptor, RequestAdapterOptions,
    SurfaceConfiguration, TextureUsages, TextureViewDescriptor,
};
use winit::window::Window;

/// 单个分屏窗格的渲染描述。
pub struct PaneFrame<'a> {
    pub pane_id: u64,
    pub grid: &'a Grid,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub is_focused: bool,
    pub selection: Option<((usize, usize), (usize, usize))>,
    pub search_highlights: Vec<(usize, usize, usize, bool)>,
}

/// 一帧的渲染描述。
pub struct FrameDescriptor<'a> {
    pub tab_quads: Vec<Quad>,
    pub tab_texts: Vec<TextSpan>,
    pub grid: Option<&'a Grid>,
    pub grid_offset_y: f32,
    pub theme: Theme,
    /// Overlay 层的 quads（半透明遮罩 + 对话框背景等）。
    pub overlay_quads: Vec<Quad>,
    /// Overlay 层的文本。
    pub overlay_texts: Vec<TextSpan>,
    /// 下拉列表 / 右键菜单，画在 overlay 文字之上。
    pub popup_quads: Vec<Quad>,
    pub popup_texts: Vec<TextSpan>,
    /// 窗口透明度（0.0=完全透明, 1.0=不透明）。所有 quad/text 的 alpha 都会被乘以此值。
    pub opacity: f32,
    /// 主题窗口底色透明度。毛玻璃开启时低于 `opacity`，避免主题底色盖住 Mica/Acrylic。
    pub window_bg_opacity: f32,
    /// 鼠标框选范围（已规范化：min(start,end), max(start,end)）。
    /// None 或空选区时不高亮。单位：grid cell 坐标。
    pub selection: Option<((usize, usize), (usize, usize))>,
    /// 搜索命中高亮：`(visible_row, col, len, is_current)`。
    pub search_highlights: Vec<(usize, usize, usize, bool)>,
    /// 多窗格分屏列表（非空时优先于单 `grid` 路径渲染）。
    pub panes: Vec<PaneFrame<'a>>,
    /// 分屏分割线 quads。
    pub pane_dividers: Vec<Quad>,
    /// GPU 着色器驱动的流光进度条动画（SSH 连接 / Settings Apply / AI 等待 / SFTP 加载）。
    pub busy_bar: Option<BusyBarUniform>,
}

pub struct TextSpan {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub color: Color,
    pub bold: bool,
    /// 最大宽度（像素）。Some 时文本会在该宽度按词换行。
    /// None 时文本不换行（保留旧的单行语义）。
    pub max_width: Option<f32>,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: SurfaceConfiguration,
    text_engine: TextEngine,
    quad_renderer: QuadRenderer,
    busy_bar_renderer: BusyBarRenderer,
    width: u32,
    height: u32,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Self {
        pollster::block_on(Self::new_async(window))
    }

    async fn new_async(window: Arc<Window>) -> Self {
        let size = window.inner_size();

        let backends = wgpu::Backends::from_env().unwrap_or(Backends::PRIMARY);
        let instance = Instance::new(&InstanceDescriptor {
            backends,
            ..Default::default()
        });

        let surface = instance.create_surface(window).unwrap();

        let adapter = instance
            .request_adapter(&RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .expect("failed to find a suitable GPU adapter");

        let (device, queue) = adapter
            .request_device(&DeviceDescriptor::default())
            .await
            .expect("failed to create GPU device");

        let caps = surface.get_capabilities(&adapter);
        let adapter_info = adapter.get_info();
        let format = caps
            .formats
            .iter()
            .find(|f| f.is_srgb())
            .copied()
            .unwrap_or(caps.formats[0]);

        // 优先选能透明合成的 alpha_mode（PreMultiplied / PostMultiplied / Auto），
        // adapter 不支持时退回 cap[0]（通常为 Opaque，不会崩溃）。
        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| {
                matches!(
                    m,
                    wgpu::CompositeAlphaMode::PreMultiplied
                        | wgpu::CompositeAlphaMode::PostMultiplied
                        | wgpu::CompositeAlphaMode::Auto
                )
            })
            .unwrap_or(caps.alpha_modes[0]);
        tracing::info!(
            backend = ?adapter_info.backend,
            adapter = %adapter_info.name,
            ?format,
            supported_alpha_modes = ?caps.alpha_modes,
            chosen_alpha_mode = ?alpha_mode,
            "wgpu surface initialized"
        );

        // 显式从 adapter 支持的 present_modes 中选择（避免不兼容模式触发驱动警告）
        let present_mode = if caps.present_modes.contains(&PresentMode::Fifo) {
            PresentMode::Fifo
        } else if caps.present_modes.contains(&PresentMode::AutoVsync) {
            PresentMode::AutoVsync
        } else {
            caps.present_modes.first().copied().unwrap_or(PresentMode::AutoVsync)
        };

        let surface_config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &surface_config);

        let mut text_engine = TextEngine::new(&device, &queue, format);
        text_engine.update_resolution(&queue, size.width, size.height);

        let quad_renderer = QuadRenderer::new(&device, format);
        let busy_bar_renderer = BusyBarRenderer::new(&device, format);

        Self {
            device,
            queue,
            surface,
            surface_config,
            text_engine,
            quad_renderer,
            busy_bar_renderer,
            width: size.width,
            height: size.height,
        }
    }

    /// 更新主题默认颜色（切换主题时调用）。
    pub fn set_theme(&mut self, theme: &Theme) {
        self.text_engine
            .set_theme_defaults(theme.default_fg.to_core(), theme.default_bg.to_core());
    }

    /// 动态调整字号（设置面板改字号时调用）。
    pub fn set_font_size(&mut self, font_size: f32) {
        self.text_engine.set_font_size(font_size);
    }

    /// 动态切换 ASCII 字体族（设置面板改字体名时调用）。
    pub fn set_ascii_font(&mut self, name: &str) {
        self.text_engine.set_ascii_font(name);
    }

    /// 动态切换 CJK 字体族。
    pub fn set_cjk_font(&mut self, name: &str) {
        self.text_engine.set_cjk_font(name);
    }

    /// 单字符单元格尺寸 (宽, 高)，由 TextEngine 暴露给 app 算 cols/rows。
    pub fn cell_size(&self) -> (f32, f32) {
        self.text_engine.cell_size()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.width = width;
        self.height = height;
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        self.text_engine
            .update_resolution(&self.queue, width, height);
    }

    pub fn render(&mut self, frame: FrameDescriptor<'_>) -> Result<()> {
        let frame_tex = self.surface.get_current_texture()?;
        let view = frame_tex
            .texture
            .create_view(&TextureViewDescriptor::default());

        // 透明度作用窗口主题底色与终端背景；Overlay / 下拉列表保持不透明。
        let opacity = frame.opacity.clamp(0.0, 1.0);
        let scale_a_grid = |c: &mut Color| c.0[3] *= opacity;

        let mut all_quads = frame.tab_quads;
        let tab_texts = frame.tab_texts;

        // 设置 grid 透明度（仅 grid 文本/背景 quad 受影响）
        self.text_engine.set_grid_opacity(opacity);

        self.text_engine.clear_frame();
        for ts in &tab_texts {
            // Tab 标题/按钮 label 跨帧内容基本不变 → 走 static cache 跳过 shaping
            self.text_engine.prepare_static_text(
                &ts.text,
                ts.x,
                ts.y,
                ts.color,
                ts.bold,
                ts.max_width,
            );
        }
        if !frame.panes.is_empty() {
            let keep_ids: Vec<u64> = frame.panes.iter().map(|p| p.pane_id).collect();
            self.text_engine.retain_panes(&keep_ids);
            let show_focus_indicator = frame.panes.len() > 1;
            let (cell_w, cell_h) = self.text_engine.cell_size();

            for pane in &frame.panes {
                let cursor_pos = pane.grid.cursor();
                let cursor_visible = pane.grid.cursor_visible() && pane.grid.scroll_offset() == 0;
                let rows = pane.grid.snapshot();
                let clip_rect = Some([
                    pane.x.floor() as i32,
                    pane.y.floor() as i32,
                    (pane.x + pane.w).ceil() as i32,
                    (pane.y + pane.h).ceil() as i32,
                ]);

                // 1) per-pane 背景 quads
                let bg_quads = self
                    .text_engine
                    .prepare_grid_backgrounds_pane(pane.pane_id, &rows, pane.x, pane.y);
                for mut q in bg_quads {
                    if let Some(clamped) = clamp_quad_to_rect(q, pane.x, pane.y, pane.w, pane.h) {
                        q = clamped;
                        scale_a_grid(&mut q.color);
                        all_quads.push(q);
                    }
                }

                // 2) 搜索命中高亮
                for &(vis_row, col, len, is_current) in &pane.search_highlights {
                    let q = Quad::rounded(
                        pane.x + col as f32 * cell_w,
                        pane.y + vis_row as f32 * cell_h,
                        len.max(1) as f32 * cell_w,
                        cell_h,
                        if is_current {
                            Color([1.0, 0.55, 0.1, 0.55])
                        } else {
                            Color([1.0, 0.85, 0.2, 0.28])
                        },
                        2.0,
                    );
                    if let Some(clamped) = clamp_quad_to_rect(q, pane.x, pane.y, pane.w, pane.h) {
                        all_quads.push(clamped);
                    }
                }

                // 3) 流式选区高亮
                if let Some(((x0, y0), (x1, y1))) = pane.selection {
                    let last_row = y1.min(rows.len().saturating_sub(1));
                    for y in y0..=last_row {
                        let row_cols = rows.get(y).map(|r| r.len()).unwrap_or(0);
                        if row_cols == 0 {
                            continue;
                        }
                        let max_col = row_cols - 1;
                        let (start_col, end_col) = if y0 == y1 {
                            (x0.min(max_col), x1.min(max_col))
                        } else if y == y0 {
                            (x0.min(max_col), max_col)
                        } else if y == y1 {
                            (0, x1.min(max_col))
                        } else {
                            (0, max_col)
                        };
                        if start_col > end_col {
                            continue;
                        }
                        let sel_quad = Quad::rounded(
                            pane.x + start_col as f32 * cell_w,
                            pane.y + y as f32 * cell_h,
                            (end_col - start_col + 1) as f32 * cell_w,
                            cell_h,
                            frame.theme.tab_highlight.with_alpha(0.32),
                            2.0,
                        );
                        if let Some(clamped) =
                            clamp_quad_to_rect(sel_quad, pane.x, pane.y, pane.w, pane.h)
                        {
                            all_quads.push(clamped);
                        }
                    }
                }

                // 4) 光标 quad（仅焦点窗格绘制实心光标）
                if pane.is_focused {
                    if let Some(mut cq) = self.text_engine.prepare_cursor_at(
                        &rows,
                        cursor_pos,
                        cursor_visible,
                        pane.x,
                        pane.y,
                    ) {
                        scale_a_grid(&mut cq.color);
                        if let Some(clamped) =
                            clamp_quad_to_rect(cq, pane.x, pane.y, pane.w, pane.h)
                        {
                            all_quads.push(clamped);
                        }
                    }
                }

                // 5) 多窗格焦点顶部 accent 细条
                if show_focus_indicator && pane.is_focused {
                    all_quads.push(Quad::rect(
                        pane.x,
                        pane.y,
                        pane.w,
                        2.0,
                        frame.theme.tab_highlight,
                    ));
                }

                // 6) per-pane 文本缓存 + TextBounds 硬件裁切
                self.text_engine.prepare_grid_pane(
                    pane.pane_id,
                    &rows,
                    cursor_pos,
                    pane.is_focused && cursor_visible,
                    pane.x,
                    pane.y,
                    clip_rect,
                );
            }

            // 分屏分割线
            all_quads.extend(frame.pane_dividers);
        } else if let Some(grid) = frame.grid {
            let cursor_pos = grid.cursor();
            let cursor_visible = grid.cursor_visible() && grid.scroll_offset() == 0;
            let rows = grid.snapshot();
            let mut bg_quads = self
                .text_engine
                .prepare_grid_backgrounds(&rows, frame.grid_offset_y);
            // 仅 grid 背景 quad 缩 alpha
            for q in bg_quads.iter_mut() {
                scale_a_grid(&mut q.color);
            }
            all_quads.extend(bg_quads);
            // 鼠标框选高亮：在 grid 背景 quad 之后、text 之前叠一层半透明 quad。
            // 颜色用 tab_highlight（通常为青色/蓝色）。
            //
            // **关键修复**：选区是 UI 反馈（chrome），不应被窗口 opacity 缩放。
            // 之前用 `scale_a_grid + *0.4` 让选区 alpha = `opacity * 0.4`，
            // 在 opacity=0.3 时选区只有 12% alpha，几乎看不见，与仍可读的内容
            // 形成强烈反差。tab 栏的代码就是不缩放 opacity（renderer.rs 上面那段），
            // 选区应当与 tab 栏一致：固定 0.4 alpha，不透明度 1.0 跟 0.3 都看得见。
            // 搜索命中高亮（普通匹配淡黄、当前匹配醒目橙色）
            if !frame.search_highlights.is_empty() {
                let (cell_w, cell_h) = self.text_engine.cell_size();
                for &(vis_row, col, len, is_current) in &frame.search_highlights {
                    let color = if is_current {
                        Color([1.0, 0.55, 0.1, 0.55])
                    } else {
                        Color([1.0, 0.85, 0.2, 0.28])
                    };
                    all_quads.push(Quad::rounded(
                        col as f32 * cell_w,
                        frame.grid_offset_y + vis_row as f32 * cell_h,
                        len.max(1) as f32 * cell_w,
                        cell_h,
                        color,
                        2.0,
                    ));
                }
            }

            // 流式选区高亮：按阅读顺序逐行生成 quad（单行=x0..=x1；多行=首行到行尾、中间整行、末行从行首到 x1）
            if let Some(((x0, y0), (x1, y1))) = frame.selection {
                let (cell_w, cell_h) = self.text_engine.cell_size();
                let last_row = y1.min(rows.len().saturating_sub(1));
                for y in y0..=last_row {
                    let row_cols = rows.get(y).map(|r| r.len()).unwrap_or(0);
                    if row_cols == 0 {
                        continue;
                    }
                    let max_col = row_cols - 1;
                    let (start_col, end_col) = if y0 == y1 {
                        (x0.min(max_col), x1.min(max_col))
                    } else if y == y0 {
                        (x0.min(max_col), max_col)
                    } else if y == y1 {
                        (0, x1.min(max_col))
                    } else {
                        (0, max_col)
                    };
                    if start_col > end_col {
                        continue;
                    }
                    let mut sel_quad = Quad::rounded(
                        start_col as f32 * cell_w,
                        frame.grid_offset_y + y as f32 * cell_h,
                        (end_col - start_col + 1) as f32 * cell_w,
                        cell_h,
                        frame.theme.tab_highlight.with_alpha(0.32),
                        2.0,
                    );
                    let _ = &mut sel_quad;
                    all_quads.push(sel_quad);
                }
            }
            // 光标作为独立 quad 渲染（用 default_fg 强对比色，绕过 cell.bg == default_bg 时
            // 光标不可见的老 bug）。quad 在 text 之前绘制 → 光标颜色作为底色，原字符显示在上层
            // （prepare_grid 已将光标 cell 的 char 替换为空格，避免字符穿透）。
            if let Some(cursor_quad) = self.text_engine.prepare_cursor(
                &rows,
                cursor_pos,
                cursor_visible,
                frame.grid_offset_y,
            ) {
                let mut q = cursor_quad;
                scale_a_grid(&mut q.color);
                all_quads.push(q);
            }
            self.text_engine
                .prepare_grid(&rows, cursor_pos, cursor_visible, frame.grid_offset_y);
        }

        // ── Pass 1：基础层（Tab 栏 / 终端 Grid / FileTransfer / Mermaid）────────
        // 必须在绘制 Overlay 弹窗之前完成 Pass 1 的 text_engine.render() 并提交 GPU，
        // 否则基础层文字会穿透不透明弹窗（如 SftpPathPicker / Settings / SSH Dialog），
        // 且同一 encoder 内复用 vertex_buffer 进行多次 queue.write_buffer 会相互覆写。
        let has_overlay = !frame.overlay_quads.is_empty() || !frame.overlay_texts.is_empty();
        let has_popup = !frame.popup_quads.is_empty() || !frame.popup_texts.is_empty();

        self.text_engine.flush(&self.device, &self.queue)?;
        self.quad_renderer.prepare(
            &self.device,
            &self.queue,
            &all_quads,
            self.width,
            self.height,
        );
        {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("tether base encoder"),
                });
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("tether base pass"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(clear_color(
                                frame.theme.default_bg,
                                frame.window_bg_opacity,
                                self.surface_config.alpha_mode,
                            )),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                self.quad_renderer.render(&mut pass);
                self.text_engine.render(&mut pass);
            }
            self.queue.submit(std::iter::once(encoder.finish()));
        }

        // ── Pass 2：Overlay 弹窗 / 分屏预览层（完全盖住基础层 quad 与文字）────
        if has_overlay {
            self.text_engine.clear_frame_keep_cache();
            for ts in &frame.overlay_texts {
                self.text_engine.prepare_static_text(
                    &ts.text,
                    ts.x,
                    ts.y,
                    ts.color,
                    ts.bold,
                    ts.max_width,
                );
            }
            self.text_engine.flush(&self.device, &self.queue)?;
            self.quad_renderer.prepare(
                &self.device,
                &self.queue,
                &frame.overlay_quads,
                self.width,
                self.height,
            );
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("tether overlay encoder"),
                });
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("tether overlay pass"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                self.quad_renderer.render(&mut pass);
                self.text_engine.render(&mut pass);
            }
            self.queue.submit(std::iter::once(encoder.finish()));
        }

        // ── Pass 3：下拉菜单 / 右键菜单（完全盖住基础层与 Overlay 层）─────────
        if has_popup {
            self.text_engine.clear_frame_keep_cache();
            for ts in &frame.popup_texts {
                self.text_engine.prepare_static_text(
                    &ts.text,
                    ts.x,
                    ts.y,
                    ts.color,
                    ts.bold,
                    ts.max_width,
                );
            }
            self.text_engine.flush(&self.device, &self.queue)?;
            self.quad_renderer.prepare(
                &self.device,
                &self.queue,
                &frame.popup_quads,
                self.width,
                self.height,
            );
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("tether popup encoder"),
                });
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("tether popup pass"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                self.quad_renderer.render(&mut pass);
                self.text_engine.render(&mut pass);
            }
            self.queue.submit(std::iter::once(encoder.finish()));
        }

        // ── Pass 4：GPU 着色器进度条流光动画（仅等待态激活，空闲零开销）─────
        if let Some(ref bar) = frame.busy_bar {
            self.busy_bar_renderer.prepare(&self.queue, bar);
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("tether busy bar encoder"),
                });
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("tether busy bar pass"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                self.busy_bar_renderer.render(&mut pass);
            }
            self.queue.submit(std::iter::once(encoder.finish()));
        }

        self.text_engine.gc_static_cache();
        frame_tex.present();

        Ok(())
    }
}

fn clear_color(
    bg: Color,
    opacity: f32,
    alpha_mode: wgpu::CompositeAlphaMode,
) -> wgpu::Color {
    let mut c = bg.to_wgpu();
    let a = opacity as f64;
    if matches!(alpha_mode, wgpu::CompositeAlphaMode::PreMultiplied) {
        c.r *= a;
        c.g *= a;
        c.b *= a;
    }
    c.a = a;
    c
}

/// 将 quad 裁切到窗格矩形边界内；完全在边界外则返回 None。
fn clamp_quad_to_rect(q: Quad, rx: f32, ry: f32, rw: f32, rh: f32) -> Option<Quad> {
    let x0 = q.x.max(rx);
    let y0 = q.y.max(ry);
    let x1 = (q.x + q.w).min(rx + rw);
    let y1 = (q.y + q.h).min(ry + rh);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some(Quad {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
            color: q.color,
            ..Quad::default()
        })
    }
}
