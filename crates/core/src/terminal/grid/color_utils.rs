//! ANSI 颜色工具函数：命名色映射、256 色计算、SGR 标志位组装。

use vte::ansi::NamedColor;

use crate::terminal::cell::{CellFlags, Color};

use super::GridState;

/// 从当前 SGR 状态组装 CellFlags。
pub(crate) fn current_flags(s: &GridState) -> CellFlags {
    let mut f = CellFlags::NONE;
    if s.bold {
        f.0 |= CellFlags::BOLD.0;
    }
    if s.dim {
        f.0 |= CellFlags::DIM.0;
    }
    if s.italic {
        f.0 |= CellFlags::ITALIC.0;
    }
    if s.underline {
        f.0 |= CellFlags::UNDERLINE.0;
    }
    if s.strikethrough {
        f.0 |= CellFlags::STRIKETHROUGH.0;
    }
    if s.inverse {
        f.0 |= CellFlags::INVERSE.0;
    }
    f
}

/// 未套主题时沿用的 xterm 16 色，保证旧测试与默认 Grid 行为不变。
pub(crate) const DEFAULT_ANSI: [Color; 16] = [
    Color(0x000000),
    Color(0xCC0000),
    Color(0x00CC00),
    Color(0xCCCC00),
    Color(0x3465A4),
    Color(0xCC00CC),
    Color(0x00CCCC),
    Color(0xCCCCCC),
    Color(0x808080),
    Color(0xFF0000),
    Color(0x00FF00),
    Color(0xFFFF00),
    Color(0x3465A4),
    Color(0xFF00FF),
    Color(0x00FFFF),
    Color(0xFFFFFF),
];

pub(crate) fn named_to_color(
    named: NamedColor,
    default_fg: Color,
    default_bg: Color,
    ansi: &[Color; 16],
) -> Color {
    match named {
        NamedColor::Black => ansi[0],
        NamedColor::Red => ansi[1],
        NamedColor::Green => ansi[2],
        NamedColor::Yellow => ansi[3],
        NamedColor::Blue => ansi[4],
        NamedColor::Magenta => ansi[5],
        NamedColor::Cyan => ansi[6],
        NamedColor::White => ansi[7],
        NamedColor::BrightBlack => ansi[8],
        NamedColor::BrightRed => ansi[9],
        NamedColor::BrightGreen => ansi[10],
        NamedColor::BrightYellow => ansi[11],
        NamedColor::BrightBlue => ansi[12],
        NamedColor::BrightMagenta => ansi[13],
        NamedColor::BrightCyan => ansi[14],
        NamedColor::BrightWhite => ansi[15],
        NamedColor::Foreground => default_fg,
        NamedColor::Background => default_bg,
        _ => Color(0x808080),
    }
}

pub(crate) fn indexed_to_color(idx: u8, ansi: &[Color; 16]) -> Color {
    if idx < 16 {
        ansi[idx as usize]
    } else {
        compute_256(idx as u32)
    }
}

pub(crate) fn compute_256(idx: u32) -> Color {
    if idx < 232 {
        let i = idx - 16;
        let r = (i / 36) % 6;
        let g = (i / 6) % 6;
        let b = i % 6;
        let cv = |v: u32| if v == 0 { 0u32 } else { 55 + v * 40 };
        Color((cv(r) << 16) | (cv(g) << 8) | cv(b))
    } else {
        let g = 8 + (idx - 232) * 10;
        Color((g << 16) | (g << 8) | g)
    }
}

pub(crate) fn idx_to_named(idx: u8) -> NamedColor {
    match idx {
        0 => NamedColor::Black,
        1 => NamedColor::Red,
        2 => NamedColor::Green,
        3 => NamedColor::Yellow,
        4 => NamedColor::Blue,
        5 => NamedColor::Magenta,
        6 => NamedColor::Cyan,
        _ => NamedColor::White,
    }
}

pub(crate) fn idx_to_named_bright(idx: u8) -> NamedColor {
    match idx {
        0 => NamedColor::BrightBlack,
        1 => NamedColor::BrightRed,
        2 => NamedColor::BrightGreen,
        3 => NamedColor::BrightYellow,
        4 => NamedColor::BrightBlue,
        5 => NamedColor::BrightMagenta,
        6 => NamedColor::BrightCyan,
        _ => NamedColor::BrightWhite,
    }
}
