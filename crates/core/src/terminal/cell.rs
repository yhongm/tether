//! 终端单元格：单个字符 + 显示属性。

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Color(pub u32); // 0x00RRGGBB

impl Color {
    pub const BLACK: Self = Self(0x000000);
    pub const WHITE: Self = Self(0xFFFFFF);
    pub const RED: Self = Self(0xCC0000);
    pub const GREEN: Self = Self(0x00CC00);
    pub const BLUE: Self = Self(0x3465A4);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CellFlags(pub u8);

impl CellFlags {
    pub const NONE: Self = Self(0);
    pub const BOLD: Self = Self(1 << 0);
    pub const ITALIC: Self = Self(1 << 1);
    pub const UNDERLINE: Self = Self(1 << 2);
    pub const INVERSE: Self = Self(1 << 3);
    pub const WIDE: Self = Self(1 << 4);
    pub const PLACEHOLDER: Self = Self(1 << 5);
    pub const DIM: Self = Self(1 << 6);
    pub const STRIKETHROUGH: Self = Self(1 << 7);
}

impl std::ops::BitOr for CellFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub character: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: CellFlags,
}

impl Cell {
    pub const EMPTY: Self = Self {
        character: ' ',
        fg: Color::WHITE,
        bg: Color::BLACK,
        flags: CellFlags::NONE,
    };

    /// 使用指定默认前景/背景创建空 cell。
    pub fn empty(fg: Color, bg: Color) -> Self {
        Self {
            character: ' ',
            fg,
            bg,
            flags: CellFlags::NONE,
        }
    }
}
