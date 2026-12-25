//! Widget 共用类型。

/// 矩形区域。
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Widget 渲染输出。
pub struct WidgetFrame {
    pub quads: Vec<tether_render::quad::Quad>,
    pub texts: Vec<WidgetText>,
}

/// Widget 文本片段。
pub struct WidgetText {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub color: tether_render::Color,
    pub bold: bool,
    /// 最大宽度（像素）。Some 时文本会在该宽度按词换行（cosmic-text Wrap::Word）。
    /// None 时文本不换行（保留旧的单行语义）。
    pub max_width: Option<f32>,
}
