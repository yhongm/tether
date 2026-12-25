//! 进度条 widget。

use tether_render::quad::Quad;
use tether_render::Theme;

/// 进度条。
pub struct ProgressBar {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub progress: f32, // 0.0..=1.0
}

impl ProgressBar {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w,
            h,
            progress: 0.0,
        }
    }

    pub fn set_progress(&mut self, p: f32) {
        self.progress = p.clamp(0.0, 1.0);
    }

    pub fn render(&self, theme: &Theme) -> Vec<Quad> {
        let mut quads = Vec::new();
        let r = self.h * 0.5;

        // 胶囊轨道 + 抗锯齿描边
        quads.push(Quad::panel(
            self.x,
            self.y,
            self.w,
            self.h,
            theme.input_bg,
            r,
            1.0,
            theme.input_border,
        ));
        // 已完成胶囊填充
        let fill_w = (self.w - 4.0) * self.progress;
        if fill_w > 0.0 {
            let fill_h = (self.h - 4.0).max(2.0);
            quads.push(Quad::rounded(
                self.x + 2.0,
                self.y + 2.0,
                fill_w,
                fill_h,
                theme.tab_highlight,
                fill_h * 0.5,
            ));
        }
        quads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clamp_progress() {
        let mut p = ProgressBar::new(0.0, 0.0, 100.0, 20.0);
        p.set_progress(1.5);
        assert_eq!(p.progress, 1.0);
        p.set_progress(-0.5);
        assert_eq!(p.progress, 0.0);
        p.set_progress(0.5);
        assert_eq!(p.progress, 0.5);
    }

    #[test]
    fn test_render_has_bg_fill_border() {
        let mut p = ProgressBar::new(0.0, 0.0, 100.0, 20.0);
        p.set_progress(0.5);
        let theme = Theme::by_index(0);
        let quads = p.render(&theme);
        // SDF panel (bg+border) + fill = 2
        assert_eq!(quads.len(), 2);
    }

    #[test]
    fn test_render_no_fill_when_zero() {
        let p = ProgressBar::new(0.0, 0.0, 100.0, 20.0);
        let theme = Theme::by_index(0);
        let quads = p.render(&theme);
        // SDF panel (bg+border) = 1
        assert_eq!(quads.len(), 1);
    }
}