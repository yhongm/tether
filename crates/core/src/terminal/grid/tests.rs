use super::*;
use crate::terminal::cell::{Cell, CellFlags, Color};

fn make_grid(cols: u16, rows: u16) -> Grid {
    Grid::new(Size { cols, rows }, 1000)
}

fn row_chars(row: &[Cell]) -> String {
    row.iter().map(|c| c.character).collect()
}

fn cell_at(grid: &Grid, row: usize, col: usize) -> Cell {
    grid.snapshot()[row][col]
}

// ── Group 1: 基础功能 ──────────────────────────────────────

#[test]
fn test_new_grid_empty() {
    let grid = make_grid(10, 5);
    let snap = grid.snapshot();
    assert_eq!(snap.len(), 5);
    assert!(snap.iter().all(|r| r.iter().all(|c| *c == Cell::EMPTY)));
    assert_eq!(grid.cursor(), (0, 0));
}

#[test]
fn test_print_ascii() {
    let grid = make_grid(20, 5);
    grid.advance(b"hello");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "hello");
}

#[test]
fn test_cursor_advances() {
    let grid = make_grid(20, 5);
    grid.advance(b"abc");
    assert_eq!(grid.cursor(), (3, 0));
}

#[test]
fn test_cr_resets_column() {
    let grid = make_grid(20, 5);
    grid.advance(b"hello\r");
    assert_eq!(grid.cursor(), (0, 0));
}

#[test]
fn test_lf_moves_down() {
    let grid = make_grid(20, 5);
    grid.advance(b"a\r\nb");
    assert_eq!(grid.cursor(), (1, 1));
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, 'a');
    assert_eq!(snap[1][0].character, 'b');
}

// ── Group 2: 光标移动 CSI ──────────────────────────────────

#[test]
fn test_cuu_cursor_up() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[3;1H");
    grid.advance(b"\x1b[2A");
    assert_eq!(grid.cursor().1, 0);
}

#[test]
fn test_cud_cursor_down() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[3B");
    assert_eq!(grid.cursor().1, 3);
}

#[test]
fn test_cuf_cursor_forward() {
    let grid = make_grid(20, 5);
    grid.advance(b"\x1b[5C");
    assert_eq!(grid.cursor().0, 5);
}

#[test]
fn test_cub_cursor_back() {
    let grid = make_grid(20, 5);
    grid.advance(b"abcdefgh\x1b[3D");
    assert_eq!(grid.cursor().0, 5);
}

#[test]
fn test_cnl_cpl() {
    let grid = make_grid(20, 10);
    grid.advance(b"aaa\x1b[E");
    assert_eq!(grid.cursor(), (0, 1));
    grid.advance(b"\x1b[F");
    assert_eq!(grid.cursor(), (0, 0));
}

#[test]
fn test_cha_horizontal_absolute() {
    let grid = make_grid(20, 5);
    grid.advance(b"\x1b[10G");
    assert_eq!(grid.cursor().0, 9);
}

#[test]
fn test_vpa_vertical_absolute() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[5d");
    assert_eq!(grid.cursor().1, 4);
}

#[test]
fn test_cup_cursor_position() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[3;5H");
    assert_eq!(grid.cursor(), (4, 2));
}

// ── Group 3: 擦除 ─────────────────────────────────────────

#[test]
fn test_ed_erase_display() {
    let grid = make_grid(10, 3);
    grid.advance(b"abc\ndef\nghi\x1b[2J");
    let snap = grid.snapshot();
    assert!(snap.iter().all(|r| r.iter().all(|c| c.character == ' ')));
}

#[test]
fn test_el_erase_line_0() {
    let grid = make_grid(10, 3);
    grid.advance(b"abcdefgh\x1b[6G\x1b[K");
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, 'a');
    assert_eq!(snap[0][4].character, 'e');
    assert_eq!(snap[0][5].character, ' ');
    assert_eq!(snap[0][7].character, ' ');
}

#[test]
fn test_el_erase_line_2() {
    let grid = make_grid(10, 3);
    grid.advance(b"abcdef\x1b[2K");
    let snap = grid.snapshot();
    assert!(snap[0].iter().all(|c| c.character == ' '));
}

// ── Group 4: DEC 私有模式 ──────────────────────────────────

#[test]
fn test_alt_screen_enter_leave() {
    let grid = make_grid(10, 3);
    grid.advance(b"main");
    grid.advance(b"\x1b[?1049h");
    let snap = grid.snapshot();
    assert!(snap[0].iter().all(|c| c.character == ' '));
    grid.advance(b"alt");
    grid.advance(b"\x1b[?1049l");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "main");
}

#[test]
fn test_alt_screen_clears_buffer() {
    let grid = make_grid(10, 3);
    grid.advance(b"hello\x1b[?1049h");
    let snap = grid.snapshot();
    assert!(snap.iter().all(|r| r.iter().all(|c| c.character == ' ')));
}

#[test]
fn test_cursor_save_restore() {
    let grid = make_grid(20, 10);
    grid.advance(b"abc\x1b[?1048h");
    grid.advance(b"\x1b[5;10H");
    grid.advance(b"\x1b[?1048l");
    assert_eq!(grid.cursor(), (3, 0));
}

#[test]
fn test_cursor_visibility() {
    let grid = make_grid(10, 3);
    assert!(grid.cursor_visible());
    grid.advance(b"\x1b[?25l");
    assert!(!grid.cursor_visible());
    grid.advance(b"\x1b[?25h");
    assert!(grid.cursor_visible());
}

#[test]
fn test_bracketed_paste() {
    let grid = make_grid(10, 3);
    assert!(!grid.bracketed_paste());
    grid.advance(b"\x1b[?2004h");
    assert!(grid.bracketed_paste());
    grid.advance(b"\x1b[?2004l");
    assert!(!grid.bracketed_paste());
}

#[test]
fn test_mouse_tracking_noop() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[?1000h");
    grid.advance(b"\x1b[?1002h");
    grid.advance(b"\x1b[?1003h");
    grid.advance(b"\x1b[?1000l");
    grid.advance(b"\x1b[?1002l");
    grid.advance(b"\x1b[?1003l");
}

// ── Group 5: SGR 属性 ─────────────────────────────────────

#[test]
fn test_sgr_bold() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[1mA");
    let c = cell_at(&grid, 0, 0);
    assert!(c.flags.0 & CellFlags::BOLD.0 != 0);
    assert_eq!(c.character, 'A');
}

#[test]
fn test_sgr_italic_underline() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[3;4mX");
    let c = cell_at(&grid, 0, 0);
    assert!(c.flags.0 & CellFlags::ITALIC.0 != 0);
    assert!(c.flags.0 & CellFlags::UNDERLINE.0 != 0);
}

#[test]
fn test_sgr_inverse() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[7mX");
    let c = cell_at(&grid, 0, 0);
    assert!(c.flags.0 & CellFlags::INVERSE.0 != 0);
}

#[test]
fn test_sgr_fg_colors() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[31mR");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.fg, Color::RED);
}

#[test]
fn test_sgr_fg_bright_green() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[92mG");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.fg, Color(0x00FF00));
}

#[test]
fn test_sgr_bg_colors() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[44mB");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.bg, Color::BLUE);
}

#[test]
fn test_sgr_reset() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[1;31;44mX\x1b[0mY");
    let reset = cell_at(&grid, 0, 1);
    assert_eq!(reset.fg, Color::WHITE);
    assert_eq!(reset.bg, Color::BLACK);
    assert_eq!(reset.flags.0 & CellFlags::BOLD.0, 0);
}

// ── Group 6: 扩展 SGR ─────────────────────────────────────

#[test]
fn test_sgr_256_fg() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[38;5;196mX");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.fg, Color(0xFF0000));
}

#[test]
fn test_sgr_256_bg() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[48;5;21mX");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.bg, Color(0x0000FF));
}

#[test]
fn test_sgr_rgb_fg() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[38;2;10;20;30mX");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.fg, Color((10 << 16) | (20 << 8) | 30));
}

#[test]
fn test_sgr_rgb_bg() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[48;2;255;128;0mX");
    let c = cell_at(&grid, 0, 0);
    assert_eq!(c.bg, Color((255 << 16) | (128 << 8) | 0));
}

// ── Group 7: 宽字符 ───────────────────────────────────────

#[test]
fn test_wide_char_basic() {
    let grid = make_grid(10, 3);
    grid.advance("你".as_bytes());
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, '你');
    assert!(snap[0][0].flags.0 & CellFlags::WIDE.0 != 0);
    assert!(snap[0][1].flags.0 & CellFlags::PLACEHOLDER.0 != 0);
    assert_eq!(grid.cursor().0, 2);
}

#[test]
fn test_wide_char_overwrite_wide() {
    let grid = make_grid(10, 3);
    grid.advance("你好".as_bytes());
    grid.advance(b"\x1b[1;1HX");
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, 'X');
    assert_eq!(snap[0][1].character, ' ');
}

#[test]
fn test_wide_char_overwrite_placeholder() {
    let grid = make_grid(10, 3);
    grid.advance("你".as_bytes());
    grid.advance(b"\x1b[1;2HX");
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, ' ');
    assert_eq!(snap[0][1].character, 'X');
}

#[test]
fn test_wide_char_mixed_ascii() {
    let grid = make_grid(10, 3);
    grid.advance("A你B".as_bytes());
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].character, 'A');
    assert_eq!(snap[0][1].character, '你');
    assert_eq!(snap[0][2].character, '\0');
    assert_eq!(snap[0][3].character, 'B');
}

// ── Group 8: 滚动 + 回滚 ─────────────────────────────────

#[test]
fn test_scroll_up_pushes_to_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"line1\r\nline2\r\nline3\r\nline4");
    grid.scroll_up(1);
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "line1");
}

#[test]
fn test_scroll_up_down_offset() {
    let grid = make_grid(10, 3);
    grid.advance(b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
    assert_eq!(grid.scroll_offset(), 0);
    grid.scroll_up(2);
    assert_eq!(grid.scroll_offset(), 2);
    grid.scroll_down(1);
    assert_eq!(grid.scroll_offset(), 1);
}

#[test]
fn test_snapshot_includes_scrollback() {
    let grid = make_grid(10, 3);
    for i in 0..5 {
        grid.advance(format!("line{}\r\n", i).as_bytes());
    }
    grid.scroll_up(3);
    let snap = grid.snapshot();
    assert!(snap.len() >= 3);
    assert_eq!(row_chars(&snap[0]).trim_end(), "line0");
}

#[test]
fn test_alt_screen_no_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"line1\r\nline2\r\nline3\r\nline4");
    grid.advance(b"\x1b[?1049h");
    grid.advance(b"alt1\r\nalt2\r\nalt3\r\nalt4");
    grid.advance(b"\x1b[?1049l");
    grid.scroll_up(1);
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "line1");
}

// ── Group 9: 脏标记 ───────────────────────────────────────

#[test]
fn test_dirty_on_advance() {
    let grid = make_grid(10, 3);
    grid.clear_dirty();
    assert!(!grid.dirty());
    grid.advance(b"x");
    assert!(grid.dirty());
}

#[test]
fn test_clear_dirty() {
    let grid = make_grid(10, 3);
    assert!(grid.dirty());
    grid.clear_dirty();
    assert!(!grid.dirty());
}

#[test]
fn test_dirty_on_resize() {
    let grid = make_grid(10, 3);
    grid.clear_dirty();
    grid.resize(Size { cols: 20, rows: 5 });
    assert!(grid.dirty());
}

// ── Group 10: IL/DL + SU/SD ──────────────────────────────

#[test]
fn test_insert_lines() {
    let grid = make_grid(10, 5);
    grid.advance(b"\x1b[1;1Hrow0");
    grid.advance(b"\x1b[2;1Hrow1");
    grid.advance(b"\x1b[3;1Hrow2");
    grid.advance(b"\x1b[4;1Hrow3");
    grid.advance(b"\x1b[5;1Hrow4");
    grid.advance(b"\x1b[2;1H");
    grid.advance(b"\x1b[2L");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "row0");
    assert_eq!(row_chars(&snap[1]).trim_end(), "");
    assert_eq!(row_chars(&snap[2]).trim_end(), "");
    assert_eq!(row_chars(&snap[3]).trim_end(), "row1");
}

#[test]
fn test_delete_lines() {
    let grid = make_grid(10, 5);
    grid.advance(b"\x1b[1;1Hrow0");
    grid.advance(b"\x1b[2;1Hrow1");
    grid.advance(b"\x1b[3;1Hrow2");
    grid.advance(b"\x1b[4;1Hrow3");
    grid.advance(b"\x1b[5;1Hrow4");
    grid.advance(b"\x1b[2;1H");
    grid.advance(b"\x1b[1M");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "row0");
    assert_eq!(row_chars(&snap[1]).trim_end(), "row2");
    assert_eq!(row_chars(&snap[3]).trim_end(), "row4");
    assert_eq!(row_chars(&snap[4]).trim_end(), "");
}

#[test]
fn test_su_sd() {
    let grid = make_grid(10, 5);
    grid.advance(b"\x1b[1;1Hrow0");
    grid.advance(b"\x1b[2;1Hrow1");
    grid.advance(b"\x1b[3;1Hrow2");
    grid.advance(b"\x1b[4;1Hrow3");
    grid.advance(b"\x1b[5;1Hrow4");
    grid.advance(b"\x1b[2S");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "row2");
    assert_eq!(row_chars(&snap[1]).trim_end(), "row3");
    assert_eq!(row_chars(&snap[2]).trim_end(), "row4");
    assert_eq!(row_chars(&snap[3]).trim_end(), "");
    grid.advance(b"\x1b[1T");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "");
    assert_eq!(row_chars(&snap[1]).trim_end(), "row2");
}

// ── Group 11: DSR 响应 ────────────────────────────────────

#[test]
fn test_dsr_cpr() {
    let grid = make_grid(20, 10);
    grid.advance(b"abc");
    grid.advance(b"\x1b[6n");
    let resp = grid.take_responses();
    assert_eq!(resp, b"\x1b[1;4R");
}

#[test]
fn test_take_responses_drains() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[6n");
    let _ = grid.take_responses();
    let resp2 = grid.take_responses();
    assert!(resp2.is_empty());
}

// ── Group 12: Tab + Backspace ─────────────────────────────

#[test]
fn test_tab_stops() {
    let grid = make_grid(20, 3);
    grid.advance(b"\t");
    assert_eq!(grid.cursor().0, 8);
}

#[test]
fn test_backspace() {
    let grid = make_grid(20, 3);
    grid.advance(b"abc\x08");
    assert_eq!(grid.cursor().0, 2);
}

#[test]
fn test_backspace_at_zero() {
    let grid = make_grid(20, 3);
    grid.advance(b"\x08");
    assert_eq!(grid.cursor().0, 0);
}

// ── Group 13: Resize ──────────────────────────────────────

#[test]
fn test_resize_preserves_content() {
    let grid = make_grid(10, 3);
    grid.advance(b"hello");
    grid.resize(Size { cols: 20, rows: 5 });
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "hello");
}

#[test]
fn test_resize_clamps_cursor() {
    let grid = make_grid(20, 10);
    grid.advance(b"\x1b[10;20H");
    grid.resize(Size { cols: 5, rows: 3 });
    let (cx, cy) = grid.cursor();
    assert!(cx < 5);
    assert!(cy < 3);
}

#[test]
fn test_resize_reflows_scrollback_and_screen() {
    // 模拟：在 24 列宽写入一行 20 字符的长文本，缩窄到 10 列（会折行并把前半段挤进 scrollback），
    // 再恢复到 24 列，scrollback 中的内容也必须重新合并成完整的一行！
    let grid = make_grid(24, 3);
    grid.advance(b"ABCDEFGHIJKLMNOPQRST\r\n");
    grid.advance(b"line2\r\n");
    grid.advance(b"line3");

    grid.resize(Size { cols: 10, rows: 3 });
    assert!(grid.scrollback_len() > 0, "narrowing should push wrapped rows into scrollback");

    grid.resize(Size { cols: 24, rows: 3 });
    // 合并全部 scrollback + 当前屏检查长行是否完整恢复为 "ABCDEFGHIJKLMNOPQRST"
    let sb_len = grid.scrollback_len();
    grid.set_scroll_offset(sb_len);
    let snap = grid.snapshot();
    let combined: Vec<String> = snap.iter().map(|r| row_chars(r).trim_end().to_string()).collect();
    assert!(
        combined.iter().any(|l| l == "ABCDEFGHIJKLMNOPQRST"),
        "expected reflowed unbroken line in scrollback+screen, got {combined:?}"
    );
}

// ── Group 14: SGR 组合 ────────────────────────────────────

#[test]
fn test_sgr_multiple_params() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[1;3;4;7mX");
    let c = cell_at(&grid, 0, 0);
    assert!(c.flags.0 & CellFlags::BOLD.0 != 0);
    assert!(c.flags.0 & CellFlags::ITALIC.0 != 0);
    assert!(c.flags.0 & CellFlags::UNDERLINE.0 != 0);
    assert!(c.flags.0 & CellFlags::INVERSE.0 != 0);
}

#[test]
fn test_sgr_selective_reset() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[1;31mX\x1b[22mY");
    let c = cell_at(&grid, 0, 1);
    assert_eq!(c.flags.0 & CellFlags::BOLD.0, 0);
    assert_eq!(c.fg, Color::RED);
}

// ── Group 15: 行边界 ──────────────────────────────────────

#[test]
fn test_print_wraps_at_eol() {
    let grid = make_grid(5, 3);
    grid.advance(b"abcdefgh");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]), "abcde");
    assert_eq!(row_chars(&snap[1]).trim_end(), "fgh");
}

#[test]
fn test_scrollback_max_capacity() {
    let grid = make_grid(10, 2);
    for i in 0..10 {
        grid.advance(format!("{}\r\n", i).as_bytes());
    }
    grid.scroll_up(1000);
    let _ = grid.snapshot();
}

// ── Group 16: 主题默认色 ──────────────────────────────────

#[test]
fn test_theme_defaults() {
    let grid = Grid::new_with_defaults(
        Size { cols: 10, rows: 3 },
        1000,
        Color(0xAABBCC),
        Color(0x112233),
    );
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].fg, Color(0xAABBCC));
    assert_eq!(snap[0][0].bg, Color(0x112233));
}

#[test]
fn test_set_theme_defaults() {
    let grid = make_grid(10, 3);
    grid.set_theme_defaults(Color(0x111111), Color(0x222222));
    let (fg, bg) = grid.theme_defaults();
    assert_eq!(fg, Color(0x111111));
    assert_eq!(bg, Color(0x222222));
}

#[test]
fn test_set_theme_defaults_updates_existing_cells() {
    let grid = make_grid(4, 2);
    let snap = grid.snapshot();
    assert_eq!(snap[0][0].bg, Color::BLACK);
    let theme_bg = Color(0x0F0F0F);
    let theme_fg = Color(0xEEEEEE);
    grid.set_theme_defaults(theme_fg, theme_bg);
    for row in grid.snapshot().iter() {
        for cell in row {
            assert_eq!(cell.bg, theme_bg, "set_theme_defaults 后 cell.bg 应被刷新");
            assert_eq!(cell.fg, theme_fg, "set_theme_defaults 后 cell.fg 应被刷新");
        }
    }
}

#[test]
fn test_sgr_reset_uses_theme_defaults() {
    let grid = Grid::new_with_defaults(
        Size { cols: 10, rows: 3 },
        1000,
        Color(0xAAAAAA),
        Color(0x333333),
    );
    grid.advance(b"\x1b[1;31mX\x1b[0mY");
    let c = cell_at(&grid, 0, 1);
    assert_eq!(c.fg, Color(0xAAAAAA));
    assert_eq!(c.bg, Color(0x333333));
}

#[test]
fn test_sgr_39_49_uses_defaults() {
    let grid = Grid::new_with_defaults(
        Size { cols: 10, rows: 3 },
        1000,
        Color(0xAABBCC),
        Color(0x112233),
    );
    grid.advance(b"\x1b[31;42mX\x1b[39;49mY");
    let c = cell_at(&grid, 0, 1);
    assert_eq!(c.fg, Color(0xAABBCC));
    assert_eq!(c.bg, Color(0x112233));
}

#[test]
fn test_theme_ansi_palette_applies_and_remaps() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[31mR");
    assert_eq!(cell_at(&grid, 0, 0).fg, Color(0xCC0000));

    let mut ansi = [
        Color(0x000000),
        Color(0xF7768E),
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
    grid.set_theme_ansi(ansi);
    assert_eq!(cell_at(&grid, 0, 0).fg, Color(0xF7768E));

    grid.advance(b"\x1b[31mS");
    assert_eq!(cell_at(&grid, 0, 1).fg, Color(0xF7768E));

    ansi[1] = Color(0x112233);
    grid.set_theme_ansi(ansi);
    assert_eq!(cell_at(&grid, 0, 0).fg, Color(0x112233));
    assert_eq!(cell_at(&grid, 0, 1).fg, Color(0x112233));
}

// ── Group 17: ED/SU scrollback 推送（Bug 修复） ─────────

#[test]
fn test_ed_mode_2_pushes_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"hello");
    grid.advance(b"\r\nworld");
    grid.advance(b"\x1b[2J");
    let snap = grid.snapshot();
    assert!(snap.iter().all(|r| r.iter().all(|c| c.character == ' ')));
    let scrollback = grid.scrollback_snapshot();
    assert_eq!(scrollback.len(), 3, "all 3 rows should be in scrollback");
    assert_eq!(row_chars(&scrollback[0]).trim_end(), "hello");
    assert_eq!(row_chars(&scrollback[1]).trim_end(), "world");
}

#[test]
fn test_ed_mode_3_pushes_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"line1\r\nline2\r\nline3");
    grid.advance(b"\x1b[3J");
    let scrollback = grid.scrollback_snapshot();
    assert_eq!(scrollback.len(), 3);
    assert_eq!(row_chars(&scrollback[0]).trim_end(), "line1");
}

#[test]
fn test_ed_mode_0_does_not_push_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"line1\r\nline2\r\nline3");
    grid.advance(b"\x1b[H");
    grid.advance(b"\x1b[0J");
    let scrollback = grid.scrollback_snapshot();
    assert!(
        scrollback.is_empty(),
        "ED mode=0 should not push scrollback"
    );
}

#[test]
fn test_su_pushes_top_row_to_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"row0\r\nrow1\r\nrow2");
    grid.advance(b"\x1b[1S");
    let scrollback = grid.scrollback_snapshot();
    assert_eq!(scrollback.len(), 1, "1 row scrolled into scrollback");
    assert_eq!(row_chars(&scrollback[0]).trim_end(), "row0");
}

#[test]
fn test_alt_screen_ed_does_not_pollute_main_scrollback() {
    let grid = make_grid(10, 3);
    grid.advance(b"\x1b[?1049h");
    grid.advance(b"vim content");
    grid.advance(b"\x1b[2J");
    let scrollback = grid.scrollback_snapshot();
    assert!(
        scrollback.is_empty(),
        "alt_screen ED should not push main scrollback"
    );
    grid.advance(b"\x1b[?1049l");
    let snap = grid.snapshot();
    assert!(snap.iter().all(|r| r.iter().all(|c| c.character == ' ')),
            "after leaving alt_screen, original main buffer should still be empty (we wrote nothing before)");
}

#[test]
fn test_ed_accumulates_scrollback() {
    let grid = make_grid(10, 2);
    grid.advance(b"first");
    grid.advance(b"\x1b[2J");
    grid.advance(b"\r");
    grid.advance(b"second");
    grid.advance(b"\x1b[2J");
    let scrollback = grid.scrollback_snapshot();
    assert_eq!(scrollback.len(), 4, "2 EDs each push 2 rows = 4 total");
    assert_eq!(row_chars(&scrollback[0]).trim_end(), "first");
    assert_eq!(row_chars(&scrollback[2]).trim_end(), "second");
}

#[test]
fn test_ed_respects_max_scrollback() {
    let grid = Grid::new(Size { cols: 10, rows: 1 }, 3);
    grid.advance(b"AAAAA");
    grid.advance(b"\x1b[2J");
    grid.advance(b"\r");
    grid.advance(b"BBBBB");
    grid.advance(b"\x1b[2J");
    grid.advance(b"\r");
    grid.advance(b"CCCCC");
    grid.advance(b"\x1b[2J");
    grid.advance(b"\r");
    grid.advance(b"DDDDD");
    grid.advance(b"\x1b[2J");
    let scrollback = grid.scrollback_snapshot();
    assert_eq!(scrollback.len(), 3, "scrollback capped at max_scrollback=3");
    assert_eq!(
        row_chars(&scrollback[0]).trim_end(),
        "BBBBB",
        "oldest row dropped, BBBBB is now first"
    );
    assert_eq!(row_chars(&scrollback[2]).trim_end(), "DDDDD");
}

// ── Group 17: OSC / DECSTBM / ESC / ICH / DCH / ECH / DA1 / Mode 2026 ──

#[test]
fn test_osc_title_change() {
    let grid = make_grid(20, 4);
    grid.advance(b"\x1b]0;My Terminal\x07");
    assert_eq!(grid.take_title().as_deref(), Some("My Terminal"));
    assert_eq!(grid.take_title(), None);

    grid.advance(b"\x1b]2;Tab Two\x1b\\");
    assert_eq!(grid.take_title().as_deref(), Some("Tab Two"));
}

#[test]
fn test_decstbm_scroll_region() {
    let grid = make_grid(10, 5);
    grid.advance(b"R0\r\nR1\r\nR2\r\nR3\r\nR4");
    // 设置滚动区域为第 2~4 行（1-based -> 0-based: 1..=3）
    grid.advance(b"\x1b[2;4r");
    assert_eq!(grid.scroll_region(), (1, 3));
    // 光标移到滚动区底部并换行，只有 R1..R3 滚动，R0 和 R4 保持不动
    grid.advance(b"\x1b[4;1H\nNEW");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "R0");
    assert_eq!(row_chars(&snap[1]).trim_end(), "R2");
    assert_eq!(row_chars(&snap[2]).trim_end(), "R3");
    assert_eq!(row_chars(&snap[3]).trim_end(), "NEW");
    assert_eq!(row_chars(&snap[4]).trim_end(), "R4");
    assert_eq!(grid.scrollback_len(), 0, "partial scroll region must not pollute scrollback");
}

#[test]
fn test_esc_save_restore_and_ri() {
    let grid = make_grid(10, 4);
    grid.advance(b"\x1b[2;3H\x1b7\x1b[4;8H\x1b8");
    assert_eq!(grid.cursor(), (2, 1));

    // RI 在顶部触发向下滚动
    grid.advance(b"\x1b[1;1HTOP\x1b[1;1H\x1bM");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "");
    assert_eq!(row_chars(&snap[1]).trim_end(), "TOP");
}

#[test]
fn test_ich_dch_ech() {
    let grid = make_grid(10, 2);
    grid.advance(b"abcdef");
    // 光标回到 col 2 ('c')，插入 2 个空格
    grid.advance(b"\x1b[1;3H\x1b[2@");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "ab  cdef");

    // 删除 2 个字符
    grid.advance(b"\x1b[1;3H\x1b[2P");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "abcdef");

    // 擦除 2 个字符（不移动后续）
    grid.advance(b"\x1b[1;2H\x1b[2X");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "a  def");
}

#[test]
fn test_da1_response_and_sync_output() {
    let grid = make_grid(10, 3);
    let resp = grid.advance_and_take_responses(b"\x1b[c");
    assert_eq!(resp, b"\x1b[?62;c");

    grid.advance(b"\x1b[?2026h");
    assert!(grid.sync_output());
    grid.advance(b"\x1b[?2026l");
    assert!(!grid.sync_output());
}

#[test]
fn test_sgr_dim_and_strikethrough() {
    let grid = make_grid(10, 2);
    grid.advance(b"\x1b[2;9mA\x1b[22;29mB");
    let a = cell_at(&grid, 0, 0);
    assert!(a.flags.0 & CellFlags::DIM.0 != 0);
    assert!(a.flags.0 & CellFlags::STRIKETHROUGH.0 != 0);
    let b = cell_at(&grid, 0, 1);
    assert_eq!(b.flags.0 & CellFlags::DIM.0, 0);
    assert_eq!(b.flags.0 & CellFlags::STRIKETHROUGH.0, 0);
}

#[test]
fn test_search_scrollback_and_screen() {
    let grid = Grid::new(Size { cols: 20, rows: 2 }, 10);
    grid.advance(b"hello world\r\nsecond Line\r\nHELLO again");
    // scrollback 中有 "hello world" (abs_row=0)，可见屏有 "second Line" (1) 和 "HELLO again" (2)
    let insensitive = grid.search("hello", false);
    assert_eq!(insensitive.len(), 2);
    assert_eq!(insensitive[0], SearchMatch { abs_row: 0, col: 0, len: 5 });
    assert_eq!(insensitive[1], SearchMatch { abs_row: 2, col: 0, len: 5 });

    let sensitive = grid.search("HELLO", true);
    assert_eq!(sensitive, vec![SearchMatch { abs_row: 2, col: 0, len: 5 }]);

    assert!(grid.search("", false).is_empty());

    grid.scroll_to_match(0);
    assert_eq!(grid.scroll_offset(), 1);
    grid.scroll_to_match(2);
    assert_eq!(grid.scroll_offset(), 0);
}

#[test]
fn test_resize_reflow_long_line() {
    let grid = Grid::new(Size { cols: 6, rows: 4 }, 10);
    grid.advance(b"abcdefghijkl");
    // 6 列时自动折为两行："abcdef" + "ghijkl"
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]), "abcdef");
    assert_eq!(row_chars(&snap[1]), "ghijkl");

    // 放大到 12 列时重新合并回一行
    grid.resize(Size { cols: 12, rows: 4 });
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "abcdefghijkl");
    assert_eq!(row_chars(&snap[1]).trim_end(), "");
}

#[test]
fn test_osc8_hyperlinks_and_osc52_clipboard() {
    let grid = make_grid(30, 3);
    // OSC 8: 链接包裹 "Docs"
    grid.advance(b"\x1b]8;;https://example.com/docs\x07Docs\x1b]8;;\x07 plain");
    assert_eq!(
        grid.hyperlink_at(0, 0).as_deref(),
        Some("https://example.com/docs")
    );
    assert_eq!(
        grid.hyperlink_at(3, 0).as_deref(),
        Some("https://example.com/docs")
    );
    assert_eq!(grid.hyperlink_at(5, 0), None);

    // OSC 52: Base64("hello") == "aGVsbG8="
    grid.advance(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(grid.take_clipboard().as_deref(), Some("hello"));
    assert_eq!(grid.take_clipboard(), None);
}

#[test]
fn test_resize_reflow_wide_char_at_one_col_no_oom() {
    let grid = Grid::new(Size { cols: 10, rows: 3 }, 10);
    grid.advance("中文ab".as_bytes());
    // 极窄 1 列 resize 不能死循环或 OOM
    grid.resize(Size { cols: 1, rows: 3 });
    assert_eq!(grid.size().cols, 1);
}

#[test]
fn test_pending_wrap_cancelled_by_crlf() {
    let grid = make_grid(5, 4);
    // 刚好填满第 0 行 5 列后立刻 \r\n，"X" 必须落在第 1 行而非第 2 行
    grid.advance(b"abcde\r\nX");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]), "abcde");
    assert_eq!(row_chars(&snap[1]).trim_end(), "X");
    assert_eq!(row_chars(&snap[2]).trim_end(), "");
}

#[test]
fn test_wide_char_at_last_column_wraps_cleanly() {
    let grid = make_grid(5, 3);
    // "abcd" 占 0..4，"你" (width=2) 在 col 4 放不下，应补空折行至第 1 行 col 0..2
    grid.advance("abcd你".as_bytes());
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]), "abcd ");
    assert_eq!(snap[1][0].character, '你');
    assert!(snap[1][0].flags.0 & CellFlags::WIDE.0 != 0);
    assert!(snap[1][1].flags.0 & CellFlags::PLACEHOLDER.0 != 0);
}

#[test]
fn test_zero_width_char_does_not_overwrite_previous() {
    let grid = make_grid(10, 2);
    grid.advance("a\u{FE0F}b".as_bytes());
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "ab");
}

#[test]
fn test_csi_1j_scp_rcp_and_compound_decset() {
    let grid = make_grid(10, 4);
    grid.advance(b"0000\r\n1111\r\n2222\r\n3333");
    // CSI 1 J：擦除光标（第 2 行第 2 列）及上方内容
    grid.advance(b"\x1b[2;2H\x1b[1J");
    let snap = grid.snapshot();
    assert_eq!(row_chars(&snap[0]).trim_end(), "");
    assert_eq!(row_chars(&snap[1]), "  11      ");
    assert_eq!(row_chars(&snap[2]).trim_end(), "2222");

    // CSI s / CSI u（SCP/RCP）保存/恢复光标
    grid.advance(b"\x1b[3;4H\x1b[s\x1b[1;1H\x1b[u");
    assert_eq!(grid.cursor(), (3, 2));

    // 复合 DECSET：同时设置 25（可见）与 2026（同步输出）
    grid.advance(b"\x1b[?25;2026h");
    assert!(grid.cursor_visible());
    assert!(grid.sync_output());
    grid.advance(b"\x1b[?25;2026l");
    assert!(!grid.cursor_visible());
    assert!(!grid.sync_output());
}

#[test]
fn test_wide_char_preserves_inverse_flag_on_placeholder() {
    let grid = make_grid(10, 2);
    grid.advance("\x1b[7m产\x1b[0m".as_bytes());
    let snap = grid.snapshot();
    assert!(snap[0][0].flags.0 & CellFlags::WIDE.0 != 0);
    assert!(snap[0][0].flags.0 & CellFlags::INVERSE.0 != 0);
    assert!(snap[0][1].flags.0 & CellFlags::PLACEHOLDER.0 != 0);
    assert!(
        snap[0][1].flags.0 & CellFlags::INVERSE.0 != 0,
        "PLACEHOLDER must inherit INVERSE so wide CJK highlight has no barcode gap"
    );
}

#[test]
fn test_osc_777_tether_view_path_and_chunked_inline() {
    let grid = make_grid(40, 5);
    let path_seq = crate::mermaid::format_osc_view_path("C:\\docs\\arch.md");
    grid.advance(path_seq.as_bytes());
    let inline_seq = crate::mermaid::format_osc_view_inline(
        "demo.md",
        "# 标题\n\n```mermaid\nflowchart LR\nA-->B\n```\n",
        false,
    );
    grid.advance(inline_seq.as_bytes());

    let previews = grid.take_previews();
    assert_eq!(previews.len(), 2);
    assert_eq!(
        previews[0],
        PreviewRequest::Path("C:\\docs\\arch.md".to_string())
    );
    assert_eq!(
        previews[1],
        PreviewRequest::Inline {
            title: "demo.md".to_string(),
            content: "# 标题\n\n```mermaid\nflowchart LR\nA-->B\n```\n".to_string(),
            is_bare_mermaid: false,
        }
    );
    // 二次取出应为空
    assert!(grid.take_previews().is_empty());
}

#[test]
fn test_grid_scrollbar_helpers_and_alt_screen_guard() {
    let grid = make_grid(20, 3);
    assert!(!grid.alt_screen());
    for i in 0..8 {
        grid.advance(format!("line {i}\r\n").as_bytes());
    }
    let sb_len = grid.scrollback_len();
    assert!(sb_len >= 5);

    // 超界 offset 应 clamp 到 scrollback_len
    grid.set_scroll_offset(999);
    assert_eq!(grid.scroll_offset(), sb_len);

    grid.set_scroll_offset(2);
    assert_eq!(grid.scroll_offset(), 2);

    grid.scroll_to_bottom();
    assert_eq!(grid.scroll_offset(), 0);

    // alt_screen 下 set_scroll_offset 应为 no-op
    grid.advance(b"\x1b[?1049h");
    assert!(grid.alt_screen());
    grid.set_scroll_offset(3);
    assert_eq!(grid.scroll_offset(), 0);
    grid.advance(b"\x1b[?1049l");
    assert!(!grid.alt_screen());
}
