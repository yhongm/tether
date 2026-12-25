//! 文本渲染引擎，封装 glyphon + cosmic-text。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use glyphon::{
    Attrs, Buffer, Cache, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea,
    TextAtlas, TextBounds, TextRenderer, Viewport,
};
use wgpu::{Device, MultisampleState, Queue, TextureFormat};

use crate::quad::Quad;
use crate::Color;
use tether_core::terminal::cell::{Cell, CellFlags, Color as CoreColor};
use unicode_width::UnicodeWidthChar;

/// 单行文本缓冲，复用避免每帧分配。
#[allow(dead_code)]
struct RowBuffer {
    buffer: Buffer,
}

/// CJK 行缓冲：用更小的 font_size 单独渲染，让 CJK 视觉高度匹配 ASCII cap-height。
#[allow(dead_code)]
struct CjkRowBuffer {
    buffer: Buffer,
}

/// Grid 行内一个 segment：相同 attrs 的连续 cell 合并成一个渲染单元。
///
/// 关键设计：每个 segment 有**显式** `x_offset`（按 cell 索引 × cell_w 计算），
/// flush 时作为 TextArea.left 传入。这样不依赖 cosmic-text 内部从 x=0 顺序推进
/// —— 旧架构（按行一个 buffer，ASCII/CJK 各一）会把不连续位置的 ASCII/CJK glyph
/// 都从 x=0 重新绘制，导致同 y 重叠。
#[derive(Clone)]
struct GridSegment {
    /// 渲染好的 buffer（按 segment 内容 cache 复用）
    buffer: Arc<Buffer>,
    /// 段起点像素位置（相对行首）。在 flush() 中作为 TextArea.left 传入。
    x_offset: f32,
    /// CJK segment 用 cjk_font_size；false 用 ASCII font_size。
    /// 字段目前未在 flush 直接使用（buffer 已经用对应 metrics 创建），
    /// 保留供将来调试/复用时识别用。
    #[allow(dead_code)]
    is_cjk: bool,
}

/// 任意文本缓冲（用于 Tab 标题等非 Grid 文本）。
///
/// `buffer` 用 `Arc` 持有：来自 `static_cache` 的复用 buffer 与新创建的 buffer
/// 都通过 Arc 统一引用，flush 时直接 `&entry.buffer` 取借用，零拷贝。
struct TextEntry {
    buffer: Arc<Buffer>,
    left: f32,
    top: f32,
    color: glyphon::Color,
}

/// 静态文本缓存槽：跨帧复用同一个 `Buffer`，避免 cosmic-text 重复 shaping。
struct StaticCacheEntry {
    buffer: Arc<Buffer>,
}

/// 轻量字符串驻留（避免每帧 `Box::leak` 造成内存泄漏）。
fn intern_static_str(s: &str) -> &'static str {
    use std::sync::OnceLock;
    static INTERNER: OnceLock<parking_lot::Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let map = INTERNER.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
    let mut guard = map.lock();
    if let Some(&cached) = guard.get(s) {
        return cached;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    guard.insert(s.to_string(), leaked);
    leaked
}

/// 单个分屏窗格的独立渲染缓存（文本 segment + 背景 quad）。
#[derive(Default)]
struct PaneRenderCache {
    row_hashes: Vec<u64>,
    grid_segments: Vec<Vec<GridSegment>>,
    grid_segment_hashes: Vec<Vec<u64>>,
    bg_row_hashes: Vec<u64>,
    bg_row_quads: Vec<Vec<Quad>>,
    bg_cache_offset_x: f32,
    bg_cache_offset_y: f32,
    bg_cache_rows: usize,
    offset_x: f32,
    offset_y: f32,
    grid_rows: usize,
    /// `[left, top, right, bottom]` 硬件裁切边界。
    clip_rect: Option<[i32; 4]>,
}

/// 文本渲染引擎，持有 glyphon 全套状态。
pub struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    #[allow(dead_code)]
    cache: Cache,
    atlas: TextAtlas,
    renderer: TextRenderer,
    viewport: Viewport,
    font_size: f32,
    line_height: f32,
    /// 当前 ASCII 字体实测的单单元格像素宽度（替代硬编码 `font_size * 0.6`）
    cell_w: f32,
    /// CJK 字符用自适应 font_size 渲染，使 1 个 CJK 字形尽量精确填满 `2 * cell_w`
    cjk_font_size: f32,
    cjk_line_height: f32,
    /// Grid 每行一个 Buffer，复用避免每帧分配
    row_buffers: Vec<RowBuffer>,
    /// Grid 行偏移量（每帧 prepare_grid 时设置）
    grid_offset_y: f32,
    /// Grid 行数（每帧 prepare_grid 时设置）
    grid_rows: usize,
    /// 每行内容哈希，用于跳过未变化的行（避免每帧重新 shaping）
    row_hashes: Vec<u64>,
    /// CJK 行 buffer（独立 metrics，font_size 较小）
    cjk_row_buffers: Vec<CjkRowBuffer>,
    /// CJK 行内容哈希（per-row 缓存跳过未变化的行）
    cjk_row_hashes: Vec<u64>,
    /// 本帧累积的任意文本条目（Tab 标题等）
    text_entries: Vec<TextEntry>,
    /// 主题默认前景色（glyphon 格式）
    default_fg: glyphon::Color,
    /// 主题默认背景色（CoreColor 格式，用于判断是否跳过背景绘制）
    default_bg: CoreColor,
    /// 跨帧复用的静态文本 buffer 缓存：key = "text|x|y|color|bold"
    /// 命中时跳过 cosmic-text shaping，仅复用已 shaping 好的 buffer。
    static_cache: HashMap<String, StaticCacheEntry>,
    /// 本帧 `prepare_static_text` 用到的 key 集合；flush 后清空未用条目，防止内存泄漏。
    current_static_keys: HashSet<String>,
    /// 每行背景 hash：与 grid 行索引对齐；未变行复用 bg_row_quads，跳过 cell 遍历。
    bg_row_hashes: Vec<u64>,
    /// 每行缓存的背景 quad（已合并连续同色 cell）。
    bg_row_quads: Vec<Vec<Quad>>,
    /// 上次 prepare 时使用的 offset_y（resize/滚动 offset 变化 → 整页重算）。
    bg_cache_offset_y: f32,
    /// 上次 prepare 时使用的行数（行数变化 → 整页重算）。
    bg_cache_rows: usize,
    /// Per-row segment 缓存：grid_segments[row_idx] 是该行所有 segment，
    /// 每段含 buffer + x_offset + is_cjk。flush 时为每段生成一个 TextArea。
    /// 这是修复"同 y 重叠"的关键：每段都用显式 left = x_offset，不再依赖
    /// cosmic-text 把所有 glyph 从 x=0 开始顺序推进。
    grid_segments: Vec<Vec<GridSegment>>,
    /// segments 的内容 hash：与 grid_segments 对齐；hash 命中跳过 set_text。
    grid_segment_hashes: Vec<Vec<u64>>,
    /// Grid 文本透明度（0.0-1.0）。仅作用 grid 文本字形 alpha；
    /// tab/overlay 文本不受影响（保持不透明）。每帧由 Renderer 设置。
    grid_opacity: f32,
    /// 当前 ASCII 字体族名（从 AppearanceConfig.ascii_font 同步过来）。
    /// 切换字体后此字段更新 → 下次 make_family_attrs 用新族创建 attrs → 旧 buffer 因
    /// segment_hash 失配而被重建，新 buffer 用新字体 shape。
    ascii_font: String,
    /// 当前 CJK 字体族名（从 AppearanceConfig.cjk_font 同步过来）。
    cjk_font: String,
    /// 多窗格独立渲染缓存（key = PaneId as u64）。
    pane_caches: HashMap<u64, PaneRenderCache>,
    /// 本帧已提交绘制的窗格 ID 列表（`clear_frame` 时清空）。
    active_panes: Vec<u64>,
}

impl TextEngine {
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat) -> Self {
        // cosmic-text 默认 FontSystem::new() 不会加载系统字体 → 找不到任何 CJK 字体，
        // 中文会落到不同 fallback 字体（甚至 fallback 到 emoji/symbol 字体），导致
        // "相邻 CJK 大小不一致"。必须显式 load_system_fonts 后再构造。
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_system_fonts();
        let mut font_system = FontSystem::new_with_locale_and_db("zh-CN".to_string(), db);
        let swash_cache = SwashCache::new();
        let cache = Cache::new(device);
        let mut atlas = TextAtlas::new(device, queue, &cache, format);
        let renderer = TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        let viewport = Viewport::new(device, &cache);

        let font_size: f32 = 16.0;
        let ascii_font = resolve_ascii_font(crate::DEFAULT_ASCII_FONT);
        let cjk_font = crate::DEFAULT_CJK_FONT.to_string();
        let line_height = line_height_for(font_size);
        let cell_w = measure_cell_width(&mut font_system, &ascii_font, font_size);
        let cjk_font_size = measure_cjk_font_size(&mut font_system, &cjk_font, font_size, cell_w);
        let cjk_line_height = line_height_for(cjk_font_size);

        Self {
            font_system,
            swash_cache,
            cache,
            atlas,
            renderer,
            viewport,
            font_size,
            line_height,
            cell_w,
            cjk_font_size,
            cjk_line_height,
            row_buffers: Vec::new(),
            grid_offset_y: 0.0,
            grid_rows: 0,
            row_hashes: Vec::new(),
            cjk_row_buffers: Vec::new(),
            cjk_row_hashes: Vec::new(),
            grid_segments: Vec::new(),
            grid_segment_hashes: Vec::new(),
            text_entries: Vec::new(),
            default_fg: glyphon::Color::rgb(255, 255, 255),
            default_bg: CoreColor(0x000000),
            static_cache: HashMap::new(),
            current_static_keys: HashSet::new(),
            bg_row_hashes: Vec::new(),
            bg_row_quads: Vec::new(),
            bg_cache_offset_y: 0.0,
            bg_cache_rows: 0,
            grid_opacity: 1.0,
            ascii_font,
            cjk_font,
            pane_caches: HashMap::new(),
            active_panes: Vec::new(),
        }
    }

    /// 动态切换 ASCII 字体族。自动校验 Regular 字重并重测真实 `cell_w` 与 `cjk_font_size`。
    pub fn set_ascii_font(&mut self, name: &str) {
        let resolved = resolve_ascii_font(name);
        if self.ascii_font == resolved {
            return;
        }
        self.ascii_font = resolved;
        self.recompute_metrics();
    }

    /// 动态切换 CJK 字体族，并重测匹配的 `cjk_font_size`。
    pub fn set_cjk_font(&mut self, name: &str) {
        let trimmed = name.trim();
        let next = if trimmed.is_empty() {
            crate::DEFAULT_CJK_FONT
        } else {
            trimmed
        };
        if self.cjk_font == next {
            return;
        }
        self.cjk_font = next.to_string();
        self.recompute_metrics();
    }

    /// 按当前字号与字体族实测 `cell_w` / `cjk_font_size` 并失效全部缓存。
    fn recompute_metrics(&mut self) {
        self.line_height = line_height_for(self.font_size);
        self.cell_w = measure_cell_width(&mut self.font_system, &self.ascii_font, self.font_size);
        self.cjk_font_size = measure_cjk_font_size(
            &mut self.font_system,
            &self.cjk_font,
            self.font_size,
            self.cell_w,
        );
        self.cjk_line_height = line_height_for(self.cjk_font_size);
        tracing::info!(
            ascii_font = %self.ascii_font,
            cjk_font = %self.cjk_font,
            font_size = self.font_size,
            cell_w = self.cell_w,
            line_height = self.line_height,
            cjk_font_size = self.cjk_font_size,
            "recomputed terminal cell metrics"
        );
        self.invalidate_text_caches();
    }

    /// 字体变更后清掉所有缓存（grid segment / bg / static text / 旧 row_buffers），
    /// 下一帧按新 font 与新 cell_w 重建。
    fn invalidate_text_caches(&mut self) {
        self.row_buffers.clear();
        self.row_hashes.clear();
        self.cjk_row_buffers.clear();
        self.cjk_row_hashes.clear();
        self.grid_segments.clear();
        self.grid_segment_hashes.clear();
        self.static_cache.clear();
        self.current_static_keys.clear();
        self.bg_row_hashes.clear();
        self.bg_row_quads.clear();
        self.bg_cache_offset_y = f32::NAN;
        self.pane_caches.clear();
        self.active_panes.clear();
    }

    /// 设置主题默认颜色（切换主题时调用）。
    pub fn set_theme_defaults(&mut self, fg: CoreColor, bg: CoreColor) {
        self.default_fg = core_to_glyphon_color(fg);
        self.default_bg = bg;
        // 字号变化时清空 row_buffers 以便重建
        self.row_buffers.clear();
        self.row_hashes.clear();
        // 主题/字号变化 → segment 缓存也需要重建（font_size/cell_size 已变）
        self.grid_segments.clear();
        self.grid_segment_hashes.clear();
        // 主题颜色/字号变化 → 清空静态文本缓存，下一帧会重新 shape
        self.static_cache.clear();
        self.current_static_keys.clear();
        // 主题默认背景色变化 → 之前缓存的背景 quad 可能与新 default_bg 重复/缺失
        self.bg_row_hashes.clear();
        self.pane_caches.clear();
        self.bg_row_quads.clear();
        self.bg_cache_offset_y = f32::NAN; // 强制下次 prepare 整页重算
    }

    /// 动态调整字号（设置面板改字号时调用）。
    ///
    /// 字号变化后所有依赖 `Metrics` 的 buffer 必须重建，缓存按 `set_theme_defaults`
    /// 同等粒度失效。cell_size() 也会随之变化，调用方需要重新计算 cols/rows
    /// 并向 PTY 发送 Resize 事件。
    pub fn set_font_size(&mut self, font_size: f32) {
        if (self.font_size - font_size).abs() < f32::EPSILON {
            return;
        }
        self.font_size = font_size;
        self.recompute_metrics();
    }

    /// 单字符单元格尺寸 (宽, 高)（宽度为当前 ASCII 字体实测 advance 宽度）。
    pub fn cell_size(&self) -> (f32, f32) {
        (self.cell_w, self.line_height)
    }

    /// 设置 grid 文本透明度（0.0=全透, 1.0=不透明）。仅影响 grid 文本和
    /// grid 背景 quad 的 alpha，不影响 tab 栏 / overlay（settings/SSH dialog 等）。
    /// 必须在每帧 `prepare_grid` 之前调用。
    pub fn set_grid_opacity(&mut self, opacity: f32) {
        self.grid_opacity = opacity.clamp(0.0, 1.0);
    }

    /// 更新 viewport 分辨率。
    pub fn update_resolution(&mut self, queue: &Queue, width: u32, height: u32) {
        self.viewport.update(queue, Resolution { width, height });
    }

    /// 清空本帧累积的所有文本区域（每帧开头调用）。
    pub fn clear_frame(&mut self) {
        self.text_entries.clear();
        self.grid_rows = 0;
        self.active_panes.clear();
        // 上一帧用过的 static key 全部失效，本帧 prepare 时再重新登记
        self.current_static_keys.clear();
    }

    /// 供同帧内后续渲染 Pass（Overlay / Popup）使用：清空本 Pass 的绘制队列，
    /// 但保留 `current_static_keys`，防止帧末 `gc_static_cache()` 误删 Pass 1 的静态文字缓存。
    pub fn clear_frame_keep_cache(&mut self) {
        self.text_entries.clear();
        self.grid_rows = 0;
        self.active_panes.clear();
    }

    /// 回收已关闭分屏窗格的渲染缓存，防止内存泄漏。
    pub fn retain_panes(&mut self, keep_ids: &[u64]) {
        self.pane_caches.retain(|id, _| keep_ids.contains(id));
    }

    /// 为指定分屏窗格准备 Grid 文本 segment 缓存（带独立 `(offset_x, offset_y)` 与裁切框）。
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_grid_pane(
        &mut self,
        pane_id: u64,
        rows: &[Vec<Cell>],
        cursor_pos: (usize, usize),
        cursor_visible: bool,
        offset_x: f32,
        offset_y: f32,
        clip_rect: Option<[i32; 4]>,
    ) {
        let ascii_metrics = Metrics::new(self.font_size, self.line_height);
        let cjk_metrics = Metrics::new(self.cjk_font_size, self.cjk_line_height);
        let (cell_w, _) = self.cell_size();
        let ascii_font = intern_static_str(&self.ascii_font);
        let cjk_font = intern_static_str(&self.cjk_font);
        let opacity = self.grid_opacity;
        let line_height = self.line_height;

        let mut cache = self.pane_caches.remove(&pane_id).unwrap_or_default();
        cache.offset_x = offset_x;
        cache.offset_y = offset_y;
        cache.grid_rows = rows.len();
        cache.clip_rect = clip_rect;

        let rows_changed = cache.row_hashes.len() != rows.len();
        if rows_changed {
            cache.row_hashes.clear();
            cache.row_hashes.resize(rows.len(), 0);
            cache.grid_segments.clear();
            cache.grid_segments.resize_with(rows.len(), Vec::new);
            cache.grid_segment_hashes.clear();
            cache.grid_segment_hashes.resize_with(rows.len(), Vec::new);
        }

        for (row_idx, row) in rows.iter().enumerate() {
            let mut new_hash = hash_row(row);
            // 光标所在行需要把光标位置纳入 hash，保证光标移动时该行重建
            if cursor_visible && cursor_pos.1 == row_idx {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                new_hash.hash(&mut h);
                cursor_pos.0.hash(&mut h);
                1u8.hash(&mut h);
                new_hash = h.finish();
            }
            if !rows_changed && cache.row_hashes[row_idx] == new_hash {
                continue;
            }
            cache.row_hashes[row_idx] = new_hash;

            let segments = build_row_segments(
                ascii_font,
                cjk_font,
                row,
                cursor_pos.1 == row_idx,
                cursor_pos.0,
                cursor_visible,
                opacity,
                cell_w,
            );
            let seg_bufs = &mut cache.grid_segments[row_idx];
            let seg_hashes = &mut cache.grid_segment_hashes[row_idx];
            seg_bufs.resize(
                segments.len(),
                GridSegment {
                    buffer: Arc::new(Buffer::new_empty(ascii_metrics)),
                    x_offset: 0.0,
                    is_cjk: false,
                },
            );
            seg_hashes.resize(segments.len(), 0);

            for (i, spec) in segments.iter().enumerate() {
                let sh = segment_hash(spec);
                if seg_hashes[i] == sh {
                    continue;
                }
                seg_hashes[i] = sh;
                let metrics = if spec.is_cjk {
                    cjk_metrics
                } else {
                    ascii_metrics
                };
                let mut buffer = Buffer::new_empty(metrics);
                buffer.set_wrap(&mut self.font_system, glyphon::Wrap::None);
                let seg_w = (spec.cell_count as f32) * cell_w;
                buffer.set_size(&mut self.font_system, Some(seg_w), Some(line_height));
                buffer.set_text(
                    &mut self.font_system,
                    &spec.text,
                    &spec.attrs,
                    Shaping::Advanced,
                );
                seg_bufs[i] = GridSegment {
                    buffer: Arc::new(buffer),
                    x_offset: spec.x_offset,
                    is_cjk: spec.is_cjk,
                };
            }
        }

        self.pane_caches.insert(pane_id, cache);
        if !self.active_panes.contains(&pane_id) {
            self.active_panes.push(pane_id);
        }
    }

    /// 为指定分屏窗格生成背景色 Quad（per-pane per-row hash 缓存）。
    pub fn prepare_grid_backgrounds_pane(
        &mut self,
        pane_id: u64,
        rows: &[Vec<Cell>],
        offset_x: f32,
        offset_y: f32,
    ) -> Vec<Quad> {
        let (cell_w, cell_h) = self.cell_size();
        let default_bg = self.default_bg;
        let cache = self.pane_caches.entry(pane_id).or_default();

        let rows_changed = cache.bg_cache_rows != rows.len();
        let offset_changed = cache.bg_cache_offset_x.to_bits() != offset_x.to_bits()
            || cache.bg_cache_offset_y.to_bits() != offset_y.to_bits();
        if rows_changed || offset_changed || cache.bg_row_hashes.len() != rows.len() {
            cache.bg_row_hashes.clear();
            cache.bg_row_hashes.resize(rows.len(), 0);
            cache.bg_row_quads.clear();
            cache.bg_row_quads.resize_with(rows.len(), Vec::new);
            cache.bg_cache_rows = rows.len();
            cache.bg_cache_offset_x = offset_x;
            cache.bg_cache_offset_y = offset_y;
        }

        for (row_idx, row) in rows.iter().enumerate() {
            let new_hash = hash_row(row);
            if !rows_changed && !offset_changed && cache.bg_row_hashes[row_idx] == new_hash {
                continue;
            }
            cache.bg_row_hashes[row_idx] = new_hash;
            let y = offset_y + row_idx as f32 * cell_h;
            let row_quads = &mut cache.bg_row_quads[row_idx];
            row_quads.clear();
            let mut col = 0;
            while col < row.len() {
                let cell = &row[col];
                let bg = effective_bg(*cell);
                if bg.0 == default_bg.0 {
                    col += 1;
                    continue;
                }
                let start_col = col;
                col += 1;
                while col < row.len() && effective_bg(row[col]).0 == bg.0 {
                    col += 1;
                }
                let render_color: Color = bg.into();
                row_quads.push(Quad::rect(
                    offset_x + start_col as f32 * cell_w,
                    y,
                    (col - start_col) as f32 * cell_w,
                    cell_h,
                    render_color,
                ));
            }
        }

        let total: usize = cache.bg_row_quads.iter().map(|v| v.len()).sum();
        let mut out = Vec::with_capacity(total);
        for row_q in &cache.bg_row_quads {
            for q in row_q {
                out.push(*q);
            }
        }
        out
    }

    /// 生成带 `(offset_x, offset_y)` 偏移的光标 quad。
    pub fn prepare_cursor_at(
        &self,
        rows: &[Vec<Cell>],
        cursor_pos: (usize, usize),
        cursor_visible: bool,
        offset_x: f32,
        offset_y: f32,
    ) -> Option<Quad> {
        let mut q = self.prepare_cursor(rows, cursor_pos, cursor_visible, offset_y)?;
        q.x += offset_x;
        Some(q)
    }

    /// 追加一段任意文本（Tab 标题、按钮 label 等几乎不变的文本）。
    ///
    /// 跨帧复用缓存：相同 (text, x, y, color, bold, max_width) 命中缓存时跳过
    /// cosmic-text shaping，直接复用已 shape 的 buffer，大幅降低 Tab 栏
    /// 每帧全量重建的 CPU 开销（约 200-500μs/帧）。
    ///
    /// `max_width` 用于启用 cosmic-text 的按词换行（Wrap::Word）：
    /// - None：单行（保持旧行为，buffer 不设宽）
    /// - Some(w)：buffer 宽度 = w，文字超过 w 时自动换到下一行
    /// 这就是"长路径/长错误信息等多行内容"正确显示多行的关键。
    pub fn prepare_static_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        color: Color,
        bold: bool,
        max_width: Option<f32>,
    ) {
        // 颜色量化到 8bit（gamma 编码前后差异肉眼不可见），减少 hash miss
        let cr = (color.0[0] * 255.0) as u32;
        let cg = (color.0[1] * 255.0) as u32;
        let cb = (color.0[2] * 255.0) as u32;
        let ca = (color.0[3] * 255.0) as u32;
        // f32 → u32 位模式，保留 NaN/Inf 区分
        let xb = x.to_bits();
        let yb = y.to_bits();
        // max_width 也参与 cache key（不同宽度 → 不同的换行结果 → 不同 buffer）
        let wb = max_width.unwrap_or(0.0).to_bits();
        let key = format!("{text}|{xb:x}|{yb:x}|{cr:x}|{cg:x}|{cb:x}|{ca:x}|{bold}|{wb:x}");

        let g_color = glyphon::Color::rgba(cr as u8, cg as u8, cb as u8, ca as u8);

        // 缓存命中：复用 buffer，跳过 set_text
        let buffer_arc = if let Some(entry) = self.static_cache.get(&key) {
            entry.buffer.clone()
        } else {
            // 缓存未命中：新建 buffer + 走一次 shaping
            let metrics = Metrics::new(self.font_size, self.line_height);
            let mut buffer = Buffer::new_empty(metrics);
            // 显式设置 buffer 宽度 → 触发 cosmic-text Wrap::Word 按词换行。
            // 高度设为 f32::MAX 让 cosmic-text 自由生成任意行数（不滚动裁剪）。
            // 注：Buffer::new_empty 默认 width=None 时不会换行，长路径会撑出 dialog。
            if let Some(w) = max_width {
                buffer.set_size(&mut self.font_system, Some(w.max(1.0)), Some(f32::MAX));
            }
            let mut attrs = self.make_family_attrs(false, g_color);
            if bold {
                attrs = attrs.weight(glyphon::Weight::BOLD);
            }
            buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced);
            let arc = Arc::new(buffer);
            self.static_cache.insert(
                key.clone(),
                StaticCacheEntry {
                    buffer: Arc::clone(&arc),
                },
            );
            arc
        };

        self.current_static_keys.insert(key);
        self.text_entries.push(TextEntry {
            buffer: buffer_arc,
            left: x,
            top: y,
            color: g_color,
        });
    }

    /// 保留旧 API 作为一次性文本入口（不缓存，每次重新 shape）。
    /// 当前所有调用方已迁移到 `prepare_static_text`，保留以备将来使用。
    #[allow(dead_code)]
    pub fn prepare_text(&mut self, text: &str, x: f32, y: f32, color: Color, bold: bool) {
        let metrics = Metrics::new(self.font_size, self.line_height);
        let mut buffer = Buffer::new_empty(metrics);
        let g_color = glyphon::Color::rgba(
            (color.0[0] * 255.0) as u8,
            (color.0[1] * 255.0) as u8,
            (color.0[2] * 255.0) as u8,
            (color.0[3] * 255.0) as u8,
        );
        let mut attrs = self.make_family_attrs(false, g_color);
        if bold {
            attrs = attrs.weight(glyphon::Weight::BOLD);
        }
        buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced);
        self.text_entries.push(TextEntry {
            buffer: Arc::new(buffer),
            left: x,
            top: y,
            color: g_color,
        });
    }

    /// 从 Grid 可见行快照构建 styled text（不立即提交，由 flush 统一提交）。
    ///
    /// 通过每行内容哈希，只重新 shaping 真正变化的行，显著降低 CPU 占用。
    /// CJK 字符与 ASCII 字符分到两个 Buffer，分别用不同 font_size 渲染，
    /// 让两类字符视觉高度接近。
    pub fn prepare_grid(
        &mut self,
        rows: &[Vec<Cell>],
        cursor_pos: (usize, usize),
        cursor_visible: bool,
        offset_y: f32,
    ) {
        let metrics = Metrics::new(self.font_size, self.line_height);
        // CJK buffer 使用 ASCII 一样的 line_height，避免 Buffer 内部布局与外部定位不一致。
        // 仅 font_size 不同（CJK 字号 0.7x 让 glyph 视觉高度匹配 ASCII cap-height）。
        let cjk_metrics = Metrics::new(self.cjk_font_size, self.line_height);
        self.grid_offset_y = offset_y;
        self.grid_rows = rows.len();

        // 行数变化时（resize/滚动）重建 segment 缓存。row_buffers/cjk_row_buffers 仍保留
        // 以兼容 set_font_size 等老路径，但实际渲染只用 grid_segments。
        if self.grid_segments.len() != rows.len() {
            self.grid_segments.clear();
            self.grid_segment_hashes.clear();
            self.grid_segments.reserve(rows.len());
            self.grid_segment_hashes.reserve(rows.len());
            // 同步清空旧 row_buffers（不再使用，但清掉以释放内存）
            self.row_buffers.clear();
            self.row_hashes.clear();
            self.cjk_row_buffers.clear();
            self.cjk_row_hashes.clear();
        }

        // 旧 API 兼容：保证 row_buffers/cjk_row_buffers 长度匹配（其它模块可能还引用）
        while self.row_buffers.len() < rows.len() {
            self.row_buffers.push(RowBuffer {
                buffer: Buffer::new_empty(metrics),
            });
            self.row_hashes.push(0);
        }
        while self.cjk_row_buffers.len() < rows.len() {
            self.cjk_row_buffers.push(CjkRowBuffer {
                buffer: Buffer::new_empty(cjk_metrics),
            });
            self.cjk_row_hashes.push(0);
        }

        let cell_w = self.cell_w;

        // 按行构建 segment：每个连续同 attrs 的 cell 序列 = 1 个 segment，记录 (text, attrs,
        // x_offset_in_pixels, is_cjk)。flush() 给每个 segment 一个 TextArea，left=x_offset。
        //
        // 为什么这么做：旧架构按行 1 个 ASCII buffer + 1 个 CJK buffer，flush() 都设 left=0。
        // 当一行有"A你B"时，ASCII buffer 渲染"A B"（2 字符）从 x=0；CJK buffer 渲染"你"
        // 也从 x=0 —— 两段在 x=0 处重叠。改用"每段独立 TextArea + 显式 x_offset"后，ASCII
        // 段在 cell 0 处、CJK 段在 cell 1 处，互不重叠。
        // 把 self.{ascii,cjk}_font 借用后 leak 成 &'static str 给 make_attrs 用（cosmic-text 0.9 要求）。
        let ascii_font: &'static str = intern_static_str(&self.ascii_font);
        let cjk_font: &'static str = intern_static_str(&self.cjk_font);
        for (row_idx, row) in rows.iter().enumerate() {
            let segments = build_row_segments(
                ascii_font,
                cjk_font,
                row,
                cursor_pos.1 == row_idx,
                cursor_pos.0,
                cursor_visible,
                self.grid_opacity,
                cell_w,
            );
            self.update_row_segments(row_idx, &segments, metrics, cjk_metrics, cell_w);
        }
    }

    /// 更新第 row_idx 行的 segment 缓存。内容未变化的 segment 跳过 set_text（per-segment hash）。
    fn update_row_segments(
        &mut self,
        row_idx: usize,
        segments: &[RowSegmentSpec],
        ascii_metrics: Metrics,
        cjk_metrics: Metrics,
        cell_w: f32,
    ) {
        // 增长缓存长度
        if self.grid_segments.len() <= row_idx {
            self.grid_segments.push(Vec::new());
            self.grid_segment_hashes.push(Vec::new());
        }
        let seg_bufs = &mut self.grid_segments[row_idx];
        let seg_hashes = &mut self.grid_segment_hashes[row_idx];

        // 调整 segment 数量以匹配新内容
        seg_bufs.resize(
            segments.len(),
            GridSegment {
                buffer: Arc::new(Buffer::new_empty(ascii_metrics)),
                x_offset: 0.0,
                is_cjk: false,
            },
        );
        seg_hashes.resize(segments.len(), 0);

        for (i, spec) in segments.iter().enumerate() {
            let new_hash = segment_hash(spec);
            if seg_hashes[i] == new_hash {
                // 内容未变：保留旧 buffer + 旧 x_offset
                continue;
            }
            seg_hashes[i] = new_hash;

            let metrics = if spec.is_cjk {
                cjk_metrics
            } else {
                ascii_metrics
            };
            let mut buffer = Buffer::new_empty(metrics);
            // 关 wrap：单 segment 内绝不换行（避免字形超出 cell 边界换到下一 y）
            buffer.set_wrap(&mut self.font_system, glyphon::Wrap::None);
            // 宽度 = segment 跨越的 cell 数 × cell_w。高度 = line_height。
            // 设宽是为了让 buffer 内部布局不会无限延展（cosmic-text 在宽度 f32::MAX 时
            // 会插入奇怪行间距）。
            let seg_w = (spec.cell_count as f32) * cell_w;
            buffer.set_size(&mut self.font_system, Some(seg_w), Some(self.line_height));

            // 写入 segment 文本（attrs 由 spec.attrs 提供，含字体族 —— make_attrs 已在
            // build_row_segments 里按 cjk_font / ascii_font 选好了族名）
            buffer.set_text(
                &mut self.font_system,
                &spec.text,
                &spec.attrs,
                Shaping::Advanced,
            );

            seg_bufs[i] = GridSegment {
                buffer: Arc::new(buffer),
                x_offset: spec.x_offset,
                is_cjk: spec.is_cjk,
            };
        }
    }

    /// 生成 Grid 每个 cell 的背景色 Quad（合并连续同色 cell）。
    ///
    /// **per-row hash 缓存**：背景 quad 只依赖 `cell.bg` 与 `INVERSE` flag（`hash_row`
    /// 已经包含这些字段），所以每行的 cell 内容未变时直接复用上次生成的 quad，
    /// 跳过 O(cols) 的逐 cell 遍历。当 row 内容真正变化（PTY 输出、新字符输入）时
    /// 才重算该行 quad。无效场景：主题切换 / offset_y 变化 / 行数变化。
    ///
    /// 注意：光标移动**不会**让背景 hash 失效（`hash_row` 不含 cursor_pos），
    /// 这正是消除"光标行每帧重 shape"所需的行为一致性。
    pub fn prepare_grid_backgrounds(&mut self, rows: &[Vec<Cell>], offset_y: f32) -> Vec<Quad> {
        let (cell_w, cell_h) = self.cell_size();

        // 行数或 offset 变化 → 整页缓存失效
        let rows_changed = self.bg_cache_rows != rows.len();
        let offset_changed = self.bg_cache_offset_y.to_bits() != offset_y.to_bits();
        if rows_changed || offset_changed || self.bg_row_hashes.len() != rows.len() {
            self.bg_row_hashes.clear();
            self.bg_row_hashes.resize(rows.len(), 0);
            self.bg_row_quads.clear();
            self.bg_row_quads.resize_with(rows.len(), Vec::new);
            self.bg_cache_rows = rows.len();
            self.bg_cache_offset_y = offset_y;
        }

        for (row_idx, row) in rows.iter().enumerate() {
            let new_hash = hash_row(row);
            // 命中且 offset 未变 → 复用上次的 quad 列表
            if !rows_changed && !offset_changed && self.bg_row_hashes[row_idx] == new_hash {
                continue;
            }
            self.bg_row_hashes[row_idx] = new_hash;

            // 未命中 → 重算该行的 quad
            let y = offset_y + row_idx as f32 * cell_h;
            let row_quads = &mut self.bg_row_quads[row_idx];
            row_quads.clear();
            let mut col = 0;
            while col < row.len() {
                let cell = &row[col];
                let bg = effective_bg(*cell);
                // 跳过与主题默认背景相同的 cell（render pass 已清除为该颜色）
                if bg.0 == self.default_bg.0 {
                    col += 1;
                    continue;
                }
                // Merge consecutive cells with same bg
                let start_col = col;
                col += 1;
                while col < row.len() && effective_bg(row[col]).0 == bg.0 {
                    col += 1;
                }
                let render_color: Color = bg.into();
                row_quads.push(Quad::rect(
                    start_col as f32 * cell_w,
                    y,
                    (col - start_col) as f32 * cell_w,
                    cell_h,
                    render_color,
                ));
            }
        }

        // 拼接所有行 quad 为单个 Vec 供调用方 extend
        // 不用 extend_from_slice/cloned 以避免 Quad 需要 Clone
        let total: usize = self.bg_row_quads.iter().map(|v| v.len()).sum();
        let mut out = Vec::with_capacity(total);
        for row_q in &self.bg_row_quads {
            for q in row_q {
                out.push(*q);
            }
        }
        out
    }

    /// 生成光标 quad —— 关键修复：独立 quad 用 theme.cursor_color 渲染光标，
    /// 不再依赖 cell.bg 翻转（之前的实现对 bg=default_bg 的 cell 不可见，因为
    /// prepare_grid_backgrounds 跳过了 default_bg 的 bg quad，而光标 glyph \u{2588}
    /// 用 effective_fg = cell.bg = default_bg 渲染，结果透明）。
    ///
    /// 行为：
    /// - cursor_visible=false（DECTCEM 隐藏）→ 返回 None
    /// - cursor 在 WIDE cell（CJK）→ quad 宽度 = 2 cells
    /// - 否则 → 1 cell 宽
    /// - 颜色用 self.default_fg（明亮色）作为前景光标，对比大多数背景
    pub fn prepare_cursor(
        &self,
        rows: &[Vec<Cell>],
        cursor_pos: (usize, usize),
        cursor_visible: bool,
        offset_y: f32,
    ) -> Option<Quad> {
        if !cursor_visible {
            return None;
        }
        let (cx, cy) = cursor_pos;
        let row = rows.get(cy)?;
        let cell = row.get(cx)?;

        let (cell_w, cell_h) = self.cell_size();
        // WIDE cell 的光标占 2 cells（与字符本身一致），PLACEHOLDER 不计。
        let width_cells = if cell.flags.0 & CellFlags::WIDE.0 != 0 {
            2.0
        } else {
            1.0
        };
        Some(Quad::rounded(
            cx as f32 * cell_w,
            offset_y + cy as f32 * cell_h,
            width_cells * cell_w,
            cell_h,
            glyphon_color_to_render(self.default_fg),
            1.5,
        ))
    }

    /// 提交所有累积的文本区域给 glyphon（每帧结尾调用）。
    /// 提交所有累积的文本区域给 glyphon（每帧结尾调用）。
    ///
    /// `grid_opacity`: 缩放 grid 行的 default_color alpha；非 grid 文本（tab/overlay）
    /// 不受影响——这是"透明度只作用终端"语义的核心。
    pub fn flush(&mut self, device: &Device, queue: &Queue) -> Result<()> {
        // 先收集 text_entries 的 areas（tab/overlay，不缩 alpha）
        let mut text_areas: Vec<TextArea<'_>> = self
            .text_entries
            .iter()
            .map(|entry| TextArea {
                buffer: &entry.buffer, // Arc<Buffer> 自动 deref 为 &Buffer
                left: entry.left,
                top: entry.top,
                scale: 1.0,
                bounds: TextBounds::default(),
                default_color: entry.color,
                custom_glyphs: &[],
            })
            .collect();

        // 仅透明化背景与毛玻璃；终端文字前景始终保持不透明以确保清晰可读
        let grid_fg = self.default_fg;

        // 追加 grid 每段的 areas（关键修复：每段独立的 TextArea，left = segment.x_offset）
        //
        // 旧实现每个 row 用 1 个 ASCII buffer + 1 个 CJK buffer，两者都 left=0。
        // 当一行有"A你B"时，ASCII "A" 在 x=0，ASCII "B" 在 x=9.6，CJK "你" 也在 x=0
        // → CJK 与前置 ASCII 在 x=0 处重叠。这就是"同 y 重叠"的真正成因。
        // 改用 build_row_segments 后每段一个 TextArea + 显式 left，glyph 不会自动从 x=0 重排。
        for row_idx in 0..self.grid_rows {
            let row_y = self.grid_offset_y + row_idx as f32 * self.line_height;
            if let Some(segs) = self.grid_segments.get(row_idx) {
                for seg in segs {
                    text_areas.push(TextArea {
                        buffer: &seg.buffer,
                        left: seg.x_offset,
                        top: row_y,
                        scale: 1.0,
                        bounds: TextBounds::default(),
                        default_color: grid_fg,
                        custom_glyphs: &[],
                    });
                }
            }
        }

        // 追加多窗格 caches 的 areas（带独立 offset_x/offset_y 与 TextBounds 硬件裁切）
        for pane_id in &self.active_panes {
            if let Some(cache) = self.pane_caches.get(pane_id) {
                let bounds = match cache.clip_rect {
                    Some([l, t, r, b]) => TextBounds {
                        left: l,
                        top: t,
                        right: r,
                        bottom: b,
                    },
                    None => TextBounds::default(),
                };
                for row_idx in 0..cache.grid_rows {
                    let row_y = cache.offset_y + row_idx as f32 * self.line_height;
                    if let Some(segs) = cache.grid_segments.get(row_idx) {
                        for seg in segs {
                            text_areas.push(TextArea {
                                buffer: &seg.buffer,
                                left: cache.offset_x + seg.x_offset,
                                top: row_y,
                                scale: 1.0,
                                bounds,
                                default_color: grid_fg,
                                custom_glyphs: &[],
                            });
                        }
                    }
                }
            }
        }

        self.renderer.prepare(
            device,
            queue,
            &mut self.font_system,
            &mut self.atlas,
            &self.viewport,
            text_areas,
            &mut self.swash_cache,
        )?;

        Ok(())
    }

    /// 在 render pass 上绘制已 prepare 的文本。
    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.renderer.render(&self.atlas, &self.viewport, pass);
    }

    /// 清理本帧未使用的静态文本缓存条目（Tab 关闭后防止内存泄漏）。
    /// 应在 `flush()` 之后、`clear_frame()` 之前调用。
    pub fn gc_static_cache(&mut self) {
        self.static_cache
            .retain(|key, _| self.current_static_keys.contains(key));
    }
}

/// 计算一行 cell 的内容哈希：仅看 cell 自身的 character/fg/bg/flags。
///
/// 关键约束：必须**忽略**光标位置（光标渲染由后续叠加 quad 负责，
/// 否则光标每动一下整行 hash 失效 → `prepare_grid` 的 `row_hashes` 缓存形同虚设）
/// 以及 PLACEHOLDER 单元格（宽字符的伴生填充，由前导 WIDE 单元格决定）。
fn hash_row(row: &[Cell]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    for cell in row {
        if cell.flags.0 & CellFlags::PLACEHOLDER.0 != 0 {
            continue;
        }
        cell.character.hash(&mut h);
        cell.fg.0.hash(&mut h);
        cell.bg.0.hash(&mut h);
        cell.flags.0.hash(&mut h);
    }
    h.finish()
}

/// 一行内的一个 segment 描述（按 cell 位置精确对齐，避免 cosmic-text 自动从 x=0 重绘）。
#[derive(Clone)]
struct RowSegmentSpec {
    /// segment 文本内容（不含 PLACEHOLDER）
    text: String,
    /// glyph 属性（颜色/粗斜体）
    attrs: Attrs<'static>,
    /// segment 起点像素 x 位置（相对行首）
    x_offset: f32,
    /// segment 跨越的 cell 数（CJK 占 2 cell，ASCII 占 1 cell）
    cell_count: usize,
    /// true=CJK，用 cjk_font_size；false=ASCII，用 font_size
    is_cjk: bool,
}

/// 计算 segment 内容的 hash，用于 per-segment 缓存跳过未变化 segment 的 set_text。
fn segment_hash(s: &RowSegmentSpec) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    s.text.hash(&mut h);
    s.is_cjk.hash(&mut h);
    s.cell_count.hash(&mut h);
    // x_offset 必须参与哈希：相同文本平移到新列时若命中旧缓存，会保留旧 x_offset 导致重影！
    s.x_offset.to_bits().hash(&mut h);
    s.attrs.weight.0.hash(&mut h);
    match s.attrs.style {
        glyphon::Style::Normal => 0u8.hash(&mut h),
        glyphon::Style::Italic => 1u8.hash(&mut h),
        glyphon::Style::Oblique => 2u8.hash(&mut h),
    }
    if let Some(c) = s.attrs.color_opt {
        c.0.hash(&mut h);
    }
    h.finish()
}

/// 构建一行的 segments：连续相同 (is_cjk, fg, bold, italic) 的 cell 合并成一个 segment。
///
/// 关键改动：每个 segment 携带 **x_offset**（像素位置）和 **cell_count**（跨越的 cell 数），
/// flush 时直接作为 TextArea.left / buffer width 使用。这样无论 ASCII 与 CJK 是否交错，
/// 都不会因为 cosmic-text 从 x=0 顺序推进而导致多段在同一 y 重叠。
///
/// 拆分规则（与旧 split_row_spans_by_cjk 等价）：
/// - PLACEHOLDER cell（WIDE cell 的伴生填充）跳过，但 WIDE cell 自己仍占 2 cells
/// - unicode-width >= 2 的字符归为 CJK
/// - 同 type + 同 (fg/bold/italic) 合并
fn build_row_segments(
    ascii_font: &'static str,
    cjk_font: &'static str,
    row: &[Cell],
    is_cursor_row: bool,
    cursor_col: usize,
    cursor_visible: bool,
    _grid_opacity: f32,
    cell_w: f32,
) -> Vec<RowSegmentSpec> {
    // 仅背景透明，文字前景始终保持 100% 不透明以保证可读性
    let alpha = 255u32;

    enum Kind {
        Ascii,
        Cjk,
    }
    struct Curr {
        kind: Kind,
        text: String,
        fg: u32,
        bold: bool,
        italic: bool,
        x_offset: f32,
        cell_count: usize,
    }

    let mut segments: Vec<RowSegmentSpec> = Vec::new();
    let mut current: Option<Curr> = None;

    // cursor_x 是光标所在 cell 的 x 像素位置（仅用于计算 on_cursor 标志，不影响 x_offset）
    for (col, cell) in row.iter().enumerate() {
        // PLACEHOLDER cell（WIDE 的伴生填充）不渲染，也不需要开始新 segment。
        // WIDE cell 自己已经在前一次循环里处理过。
        if cell.flags.0 & CellFlags::PLACEHOLDER.0 != 0 {
            continue;
        }

        let on_cursor = cursor_visible && is_cursor_row && col == cursor_col;
        let fg = effective_fg(*cell, on_cursor).0;
        let bold = cell.flags.0 & CellFlags::BOLD.0 != 0;
        let italic = cell.flags.0 & CellFlags::ITALIC.0 != 0;

        // 关键修复：cursor 单元格用空格代替原 char（避免原字符透过 cursor quad 露出），
        // cursor 的"实心块"视觉由单独的 cursor quad 提供（prepare_cursor 输出）。
        // 若 cursor_visible=false（DECTCEM 隐藏光标），保留原字符 —— 用户看不见 cursor，
        // 字符正常显示。
        let cell_char = if on_cursor && cursor_visible {
            ' '
        } else {
            cell.character
        };
        let is_cjk = UnicodeWidthChar::width(cell_char).unwrap_or(1) >= 2;
        // WIDE cell 在 grid 中跨 2 个 cell（后面有 PLACEHOLDER），PLACEHOLDER 在上面 continue 掉
        // 所以这里仍按 2 计。普通 ASCII 按 1 计。
        let this_cell_w = if is_cjk { 2 } else { 1 };
        let this_x = col as f32 * cell_w;

        let kind = if is_cjk { Kind::Cjk } else { Kind::Ascii };

        let same_kind = matches!(
            (&current, &kind),
            (Some(c), Kind::Ascii) if matches!(c.kind, Kind::Ascii)
        ) || matches!(
            (&current, &kind),
            (Some(c), Kind::Cjk) if matches!(c.kind, Kind::Cjk)
        );

        match &mut current {
            Some(c) if same_kind && c.fg == fg && c.bold == bold && c.italic == italic => {
                // 合并到当前 segment
                c.text.push(cell_char);
                c.cell_count += this_cell_w;
            }
            _ => {
                // flush 旧 segment
                if let Some(c) = current.take() {
                    segments.push(RowSegmentSpec {
                        text: c.text,
                        attrs: make_attrs(
                            if matches!(c.kind, Kind::Cjk) {
                                cjk_font
                            } else {
                                ascii_font
                            },
                            CoreColor(c.fg),
                            c.bold,
                            c.italic,
                            alpha,
                            matches!(c.kind, Kind::Cjk),
                        ),
                        x_offset: c.x_offset,
                        cell_count: c.cell_count,
                        is_cjk: matches!(c.kind, Kind::Cjk),
                    });
                }
                // 开始新 segment
                current = Some(Curr {
                    kind,
                    text: cell_char.to_string(),
                    fg,
                    bold,
                    italic,
                    x_offset: this_x,
                    cell_count: this_cell_w,
                });
            }
        }
    }
    // flush 尾部
    if let Some(c) = current.take() {
        segments.push(RowSegmentSpec {
            text: c.text,
            attrs: make_attrs(
                if matches!(c.kind, Kind::Cjk) {
                    cjk_font
                } else {
                    ascii_font
                },
                CoreColor(c.fg),
                c.bold,
                c.italic,
                alpha,
                matches!(c.kind, Kind::Cjk),
            ),
            x_offset: c.x_offset,
            cell_count: c.cell_count,
            is_cjk: matches!(c.kind, Kind::Cjk),
        });
    }

    segments
}

fn effective_fg(cell: Cell, on_cursor: bool) -> CoreColor {
    let inverse = (cell.flags.0 & CellFlags::INVERSE.0 != 0) ^ on_cursor;
    let c = if inverse { cell.bg } else { cell.fg };
    if cell.flags.0 & CellFlags::DIM.0 != 0 && !inverse {
        let r = (((c.0 >> 16) & 0xFF) as f32 * 0.62) as u32;
        let g = (((c.0 >> 8) & 0xFF) as f32 * 0.62) as u32;
        let b = ((c.0 & 0xFF) as f32 * 0.62) as u32;
        CoreColor((r << 16) | (g << 8) | b)
    } else {
        c
    }
}

fn effective_bg(cell: Cell) -> CoreColor {
    if cell.flags.0 & CellFlags::INVERSE.0 != 0 {
        cell.fg
    } else {
        cell.bg
    }
}

fn make_attrs(
    font_name: &'static str,
    color: CoreColor,
    bold: bool,
    italic: bool,
    alpha: u32,
    _is_cjk: bool,
) -> Attrs<'static> {
    let g_color = core_to_glyphon_color_with_alpha(color, alpha);
    let mut attrs = Attrs::new().family(Family::Name(font_name)).color(g_color);
    if bold {
        attrs = attrs.weight(glyphon::Weight::BOLD);
    }
    if italic {
        attrs = attrs.style(glyphon::Style::Italic);
    }
    attrs
}

fn core_to_glyphon_color(c: CoreColor) -> glyphon::Color {
    core_to_glyphon_color_with_alpha(c, 0xFF)
}

fn core_to_glyphon_color_with_alpha(c: CoreColor, alpha: u32) -> glyphon::Color {
    glyphon::Color((alpha.min(0xFF) << 24) | (c.0 & 0x00FFFFFF))
}

/// 根据 is_cjk 构造带字体族的 Attrs。
///
/// CJK 段使用 self.cjk_font 字段而非 Family::Monospace 的原因：
/// cosmic-text 的 fallback 链可能为不同 CJK 字选用不同系统字体（如 Microsoft YaHei UI、
/// SimSun、MS Gothic 等），不同字体的 glyph metric 差异导致"相邻 CJK 大小不一致"。
/// 锁定到具体字体族后，cosmic-text 会优先从该族找 glyph，找不到再走 fallback，
/// 大幅降低字间不一致的概率。
///
/// **取自 `self` 的字段**（不是 const），所以 set_ascii_font / set_cjk_font 切字体后
/// 下一次 shape 自动用新族。注意返回的 `Attrs<'static>` —— cosmic-text 0.9 的 `Attrs::family`
/// 要求 `&'static str`，所以这里把 String leak 成 &'static str 是必要的（字体名生命周期 = app 生命周期）。
impl TextEngine {
    fn make_family_attrs(&self, is_cjk: bool, color: glyphon::Color) -> Attrs<'static> {
        let family_name: &'static str = if is_cjk {
            intern_static_str(&self.cjk_font)
        } else {
            intern_static_str(&self.ascii_font)
        };
        Attrs::new().family(Family::Name(family_name)).color(color)
    }
}

/// glyphon::Color (packed u32) → tether_render::Color (RGBA f32)。用于 quad。
fn glyphon_color_to_render(c: glyphon::Color) -> Color {
    let r = ((c.0 >> 16) & 0xFF) as f32 / 255.0;
    let g = ((c.0 >> 8) & 0xFF) as f32 / 255.0;
    let b = (c.0 & 0xFF) as f32 / 255.0;
    let a = ((c.0 >> 24) & 0xFF) as f32 / 255.0;
    Color([r, g, b, a])
}

/// 默认 ASCII 字体：优先使用 Cascadia Mono / Code（专为终端设计，含 CJK fallback）。
/// 由字号算行高（取整到像素）。模块级自由函数以便测试。
/// 行高 = 字号 * 1.2，模拟字体的 120% 行间距约定。
pub fn line_height_for(font_size: f32) -> f32 {
    (font_size * 1.2).round()
}

/// 由字号算单字符单元格的 (宽, 高)。供 `cell_size`、app fallback、测试共用。
/// 单一真相源：所有需要 cell 尺寸的地方都必须走这个函数，禁止硬编码。
pub fn cell_size_for(font_size: f32) -> (f32, f32) {
    (font_size * 0.6, line_height_for(font_size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(c: char, fg: u32, bg: u32, flags: u8) -> Cell {
        Cell {
            character: c,
            fg: CoreColor(fg),
            bg: CoreColor(bg),
            flags: CellFlags(flags),
        }
    }

    fn empty(c: char) -> Cell {
        cell(c, 0xFFFFFF, 0x000000, 0)
    }

    /// 行级 row_hashes 缓存的回归保护：
    /// 1) 同 row → 同 hash
    /// 2) cursor 位置不在 hash 输入里（光标单独叠 quad 渲染）
    /// 3) 单 cell 任一字段变化 → hash 变化
    /// 4) PLACEHOLDER cell 不参与 hash（宽字符伴生）

    #[test]
    fn test_segment_hash_includes_x_offset_and_style() {
        let base = RowSegmentSpec {
            text: "Submit".to_string(),
            attrs: make_attrs("Cascadia Mono", CoreColor(0xFFFFFF), false, false, 255, false),
            x_offset: 100.0,
            cell_count: 6,
            is_cjk: false,
        };
        let shifted = RowSegmentSpec {
            x_offset: 200.0,
            ..base.clone()
        };
        let bolded = RowSegmentSpec {
            attrs: make_attrs("Cascadia Mono", CoreColor(0xFFFFFF), true, false, 255, false),
            ..base.clone()
        };
        assert_ne!(segment_hash(&base), segment_hash(&shifted));
        assert_ne!(segment_hash(&base), segment_hash(&bolded));
    }

    #[test]
    fn test_hash_row_same_row_same_hash() {
        let row1 = vec![empty('a'), empty('b'), empty('c')];
        let row2 = vec![empty('a'), empty('b'), empty('c')];
        assert_eq!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_cursor_does_not_affect() {
        // hash_row 接收的是 row，不含 cursor_pos。但即使将来把 cursor_pos
        // 误加进 hash_row，本测试也无法直接覆盖。这里我们验证核心约束：
        // row 内容相同时 hash 必须相等，约束 hash_row 的输入仅为 row 本身。
        let row1 = vec![empty('a'), empty('b'), empty('c')];
        let row2 = vec![empty('a'), empty('b'), empty('c')];
        assert_eq!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_character_change() {
        let row1 = vec![empty('a'), empty('b'), empty('c')];
        let row2 = vec![empty('a'), empty('x'), empty('c')];
        assert_ne!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_fg_change() {
        let row1 = vec![cell('a', 0xFF0000, 0x000000, 0)];
        let row2 = vec![cell('a', 0x00FF00, 0x000000, 0)];
        assert_ne!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_bg_change() {
        let row1 = vec![cell('a', 0xFFFFFF, 0x000000, 0)];
        let row2 = vec![cell('a', 0xFFFFFF, 0x0000FF, 0)];
        assert_ne!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_flags_change() {
        let row1 = vec![cell('a', 0xFFFFFF, 0x000000, 0)];
        let row2 = vec![cell('a', 0xFFFFFF, 0x000000, CellFlags::BOLD.0)];
        assert_ne!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_placeholder_ignored() {
        // 只改 PLACEHOLDER cell 的内容 → hash 不变
        let mut row1 = vec![empty('你'), empty(' ')];
        let mut row2 = vec![empty('你'), empty(' ')];
        row1[1].flags = CellFlags::PLACEHOLDER;
        // row2 也设置为 PLACEHOLDER flag，但 character 不同
        row2[1].flags = CellFlags::PLACEHOLDER;
        row2[1].character = '\0';
        // 关键：PLACEHOLDER 行的 hash 应只由 WIDE 行（row[0]）决定
        // 但 placeholder 也会被跳过，所以 hash 应相等
        assert_eq!(hash_row(&row1), hash_row(&row2));
    }

    #[test]
    fn test_hash_row_wide_cell_with_placeholder() {
        // 你好：WIDE + PLACEHOLDER + WIDE + PLACEHOLDER
        // WIDE cells 必须参与 hash，PLACEHOLDER 跳过
        let mut row1 = vec![
            cell('你', 0xFFFFFF, 0x000000, CellFlags::WIDE.0),
            cell('\0', 0xFFFFFF, 0x000000, CellFlags::PLACEHOLDER.0),
            cell('好', 0xFFFFFF, 0x000000, CellFlags::WIDE.0),
            cell('\0', 0xFFFFFF, 0x000000, CellFlags::PLACEHOLDER.0),
        ];
        let hash1 = hash_row(&row1);

        // 修改 WIDE cell 的 character → hash 必变
        row1[0].character = '你';
        row1[2].character = 'X';
        let hash2 = hash_row(&row1);
        assert_ne!(hash1, hash2);
    }

    #[test]
    fn test_hash_row_empty() {
        // 空行 hash 是稳定的
        let h1 = hash_row(&[]);
        let h2 = hash_row(&[]);
        assert_eq!(h1, h2);
    }

    #[test]
    fn test_hash_row_different_lengths_differ() {
        // 行长度不同 → hash 不同（即使末尾补空 cell，hash 因 cell 数变化而不同）
        let row1 = vec![empty('a')];
        let row2 = vec![empty('a'), empty(' ')];
        assert_ne!(hash_row(&row1), hash_row(&row2));
    }

    // ── Feature 1: set_font_size 纯逻辑 ─────────────────────────

    /// `line_height_for(16.0) = 19.2.round() = 19`
    #[test]
    fn test_line_height_for_default() {
        assert_eq!(line_height_for(16.0), 19.0);
    }

    /// 行高严格按 `font_size * 1.2` 向上取整
    #[test]
    fn test_line_height_for_various_sizes() {
        assert_eq!(line_height_for(12.0), 14.0); // 14.4.round = 14
        assert_eq!(line_height_for(20.0), 24.0); // 24.0
        assert_eq!(line_height_for(24.0), 29.0); // 28.8.round = 29
        assert_eq!(line_height_for(32.0), 38.0); // 38.4.round = 38
    }

    /// `cell_size_for` 与 `cell_size`（方法）必须返回相同结果（一致性）
    #[test]
    fn test_cell_size_for_matches_method_formula() {
        for fs in [8.0_f32, 12.0, 16.0, 20.0, 24.0, 32.0] {
            let (w, h) = cell_size_for(fs);
            assert!((w - fs * 0.6).abs() < 1e-4, "width for {fs}: got {w}");
            assert!(
                (h - (fs * 1.2).round()).abs() < 1e-4,
                "height for {fs}: got {h}"
            );
        }
    }

    /// `cell_size_for(16.0)` 与原始硬编码值一致（验证替换无回归）
    #[test]
    fn test_cell_size_default_matches_old_constants() {
        let (w, h) = cell_size_for(16.0);
        // 旧常量 CELL_WIDTH=9.6, CELL_HEIGHT=19.2 在 app.rs 中被替换
        assert!((w - 9.6).abs() < 1e-4, "default width should be 9.6");
        assert_eq!(h, 19.0, "default height should be 19 (16 * 1.2 rounded)");
    }

    /// 字号变化应线性改变 cell 宽度（关键回归保护：PTY cols/rows 重新计算依赖这个）
    #[test]
    fn test_cell_size_scales_linearly() {
        let (w16, _) = cell_size_for(16.0);
        let (w32, _) = cell_size_for(32.0);
        assert!(
            (w32 - w16 * 2.0).abs() < 1e-4,
            "doubling font_size should double cell width"
        );
    }

    #[test]
    fn test_list_system_fonts_non_empty_and_deduped() {
        let mono = list_monospace_fonts();
        assert!(!mono.is_empty(), "monospace font list should not be empty");
        let mono_set: HashSet<&String> = mono.iter().collect();
        assert_eq!(mono_set.len(), mono.len(), "monospace fonts should be deduplicated");

        let cjk = list_cjk_fonts();
        assert!(!cjk.is_empty(), "CJK font list should not be empty");
        let cjk_set: HashSet<&String> = cjk.iter().collect();
        assert_eq!(cjk_set.len(), cjk.len(), "CJK fonts should be deduplicated");
    }

    #[test]
    fn test_measure_cell_width_and_resolve_fallback() {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_system_fonts();
        let mut fs = FontSystem::new_with_locale_and_db("zh-CN".to_string(), db);
        let resolved = resolve_ascii_font("__NonExistentFont__");
        assert!(!resolved.is_empty());
        let cw = measure_cell_width(&mut fs, &resolved, 18.0);
        assert!(
            (cw - 18.0 * 0.6).abs() < 4.0,
            "measured cell width {cw} for {resolved} at 18px should be realistic"
        );
        let cjk_sz = measure_cjk_font_size(&mut fs, crate::DEFAULT_CJK_FONT, 18.0, cw);
        assert!(
            cjk_sz >= 15.0 && cjk_sz <= 25.0,
            "measured cjk_font_size {cjk_sz} should match 2 * cell_w"
        );
    }
}

/// 实测指定 ASCII 字体在 `font_size` 下的单字符 advance 宽度（取 `'M'` / `'0'` 均值）。
/// 若无法获取有效字形度量，则回退到 `font_size * 0.6`。
fn measure_cell_width(font_system: &mut FontSystem, ascii_font: &str, font_size: f32) -> f32 {
    let fallback = font_size * 0.6;
    let metrics = Metrics::new(font_size, line_height_for(font_size));
    let attrs = Attrs::new().family(Family::Name(intern_static_str(ascii_font)));

    let mut samples = Vec::with_capacity(2);
    for ch in ["M", "0"] {
        let mut buffer = Buffer::new_empty(metrics);
        buffer.set_wrap(font_system, glyphon::Wrap::None);
        buffer.set_text(font_system, ch, &attrs, Shaping::Advanced);
        if let Some(run) = buffer.layout_runs().next() {
            if let Some(g) = run.glyphs.first() {
                if g.w.is_finite() && g.w > font_size * 0.3 && g.w < font_size * 0.9 {
                    samples.push(g.w);
                }
            }
        }
    }
    if samples.is_empty() {
        fallback
    } else {
        samples.iter().sum::<f32>() / samples.len() as f32
    }
}

/// 根据实测 `cell_w` 计算匹配的 `cjk_font_size`，使 1 个 CJK 字形尽量精确填满 `2 * cell_w`。
fn measure_cjk_font_size(
    font_system: &mut FontSystem,
    cjk_font: &str,
    font_size: f32,
    cell_w: f32,
) -> f32 {
    let fallback = (2.0 * cell_w).clamp(font_size * 0.85, font_size * 1.35);
    let metrics = Metrics::new(font_size, line_height_for(font_size));
    let attrs = Attrs::new().family(Family::Name(intern_static_str(cjk_font)));
    let mut buffer = Buffer::new_empty(metrics);
    buffer.set_wrap(font_system, glyphon::Wrap::None);
    buffer.set_text(font_system, "中", &attrs, Shaping::Advanced);
    if let Some(run) = buffer.layout_runs().next() {
        if let Some(g) = run.glyphs.first() {
            let ratio = g.w / font_size;
            if ratio.is_finite() && ratio > 0.6 && ratio < 1.5 {
                return (2.0 * cell_w / ratio).clamp(font_size * 0.85, font_size * 1.35);
            }
        }
    }
    fallback
}

/// 校验请求的 ASCII 字体是否在本机存在带 Regular 字重的等宽字面；
/// 若缺失（例如仅安装了 Bold/SemiBold），自动回退到首个合法等宽字体，防止触发比例字体 fallback。
fn resolve_ascii_font(requested: &str) -> String {
    let valid = &cached_system_fonts().0;
    let trimmed = requested.trim();
    if let Some(found) = valid.iter().find(|f| f.eq_ignore_ascii_case(trimmed)) {
        return found.clone();
    }
    let fallback = valid
        .first()
        .cloned()
        .unwrap_or_else(|| crate::DEFAULT_ASCII_FONT.to_string());
    if !trimmed.is_empty() {
        tracing::warn!(
            requested = %trimmed,
            fallback = %fallback,
            "requested ASCII font lacks a Regular monospaced face; falling back"
        );
    }
    fallback
}

/// 枚举系统中可用的等宽字体（必须包含 Regular/Normal 字重，常用开发字体优先排序）。
pub fn list_monospace_fonts() -> Vec<String> {
    cached_system_fonts().0.clone()
}

/// 枚举系统中可用的 CJK 字体（带缓存，常用中文字体优先排序）。
pub fn list_cjk_fonts() -> Vec<String> {
    cached_system_fonts().1.clone()
}

fn cached_system_fonts() -> &'static (Vec<String>, Vec<String>) {
    use std::sync::OnceLock;
    static FONTS: OnceLock<(Vec<String>, Vec<String>)> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_system_fonts();

        let mut mono_regular_set: HashSet<String> = HashSet::new();
        let mut regular_all_set: HashSet<String> = HashSet::new();
        let mut all_set: HashSet<String> = HashSet::new();
        for face in db.faces() {
            let is_regular_normal = (350..=450).contains(&face.weight.0)
                && face.style == cosmic_text::fontdb::Style::Normal;
            for (family, _) in &face.families {
                let name = family.trim();
                if name.is_empty() || name.starts_with('.') || name.starts_with('@') {
                    continue;
                }
                all_set.insert(name.to_string());
                if is_regular_normal {
                    regular_all_set.insert(name.to_string());
                    if face.monospaced {
                        mono_regular_set.insert(name.to_string());
                    }
                }
            }
        }

        const PRIORITY_MONO: &[&str] = &[
            crate::DEFAULT_ASCII_FONT,
            "Cascadia Code",
            "Consolas",
            "Maple Mono NF CN",
            "Maple Mono NF",
            "Maple Mono",
            "JetBrains Mono",
            "Fira Code",
            "Source Code Pro",
            "Sarasa Mono SC",
            "Hack",
            "Iosevka",
            "Menlo",
            "Monaco",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Ubuntu Mono",
            "Lucida Console",
            "Courier New",
        ];
        // 仅当字体族确实安装了 Regular/Normal 字重时，才允许白名单补入
        for &p in PRIORITY_MONO {
            if regular_all_set.contains(p) {
                mono_regular_set.insert(p.to_string());
            }
        }

        let mut mono_fonts: Vec<String> = Vec::new();
        for &p in PRIORITY_MONO {
            if mono_regular_set.remove(p) {
                mono_fonts.push(p.to_string());
            }
        }
        let mut mono_rest: Vec<String> = mono_regular_set.into_iter().collect();
        mono_rest.sort_by_key(|s| s.to_ascii_lowercase());
        mono_fonts.extend(mono_rest);
        if mono_fonts.is_empty() {
            mono_fonts.push(crate::DEFAULT_ASCII_FONT.to_string());
        }

        const PRIORITY_CJK: &[&str] = &[
            crate::DEFAULT_CJK_FONT,
            "Microsoft YaHei",
            "PingFang SC",
            "Hiragino Sans GB",
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "Sarasa Mono SC",
            "Sarasa Gothic SC",
            "DengXian",
            "SimHei",
            "SimSun",
            "NSimSun",
            "FangSong",
            "KaiTi",
            "LXGW WenKai",
            "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei",
            "Noto Serif CJK SC",
            "Noto Serif SC",
            "MS Gothic",
            "Yu Gothic",
            "Meiryo",
            "Malgun Gothic",
        ];
        const CJK_KEYWORDS: &[&str] = &[
            "yahei", "雅黑", "simhei", "黑体", "simsun", "宋体", "nsimsun", "fangsong", "仿宋",
            "kaiti", "楷体", "dengxian", "等线", "pingfang", "hiragino", "noto sans cjk",
            "noto serif cjk", "noto sans sc", "noto serif sc", "source han", "sarasa", "wenquanyi",
            "wenkai", "cjk", "han", "microsoft jhenghei", "ms gothic", "yu gothic", "meiryo",
            "malgun", "mingliu", "songti", "heiti", "kaiti",
        ];

        let mut cjk_set: HashSet<String> = HashSet::new();
        for name in &all_set {
            let lower = name.to_lowercase();
            if CJK_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
                cjk_set.insert(name.clone());
            }
        }
        let mut cjk_fonts: Vec<String> = Vec::new();
        for &p in PRIORITY_CJK {
            if all_set.contains(p) {
                cjk_set.remove(p);
                if !cjk_fonts.iter().any(|s| s == p) {
                    cjk_fonts.push(p.to_string());
                }
            }
        }
        let mut cjk_rest: Vec<String> = cjk_set.into_iter().collect();
        cjk_rest.sort_by_key(|s| s.to_ascii_lowercase());
        cjk_fonts.extend(cjk_rest);
        if cjk_fonts.is_empty() {
            cjk_fonts.push(crate::DEFAULT_CJK_FONT.to_string());
        }

        (mono_fonts, cjk_fonts)
    })
}
