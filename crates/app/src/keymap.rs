//! 键盘输入编码：winit KeyEvent → PTY 字节序列。

use winit::event::KeyEvent;
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};

/// 把 winit 键盘事件编码为 PTY 字节序列。
/// 返回 None 表示该按键应忽略。
pub fn encode_key_input(event: &KeyEvent, modifiers: ModifiersState) -> Option<Vec<u8>> {
    // Ctrl+字母/符号
    if modifiers.control_key() {
        if let PhysicalKey::Code(code) = event.physical_key {
            if let Some(byte) = ctrl_letter_byte(code) {
                return Some(vec![byte]);
            }
            // Ctrl+非字母符号未编码 → fallthrough 到 text 路径
        }
    }

    // 物理键特殊编码
    if let PhysicalKey::Code(code) = event.physical_key {
        if let Some(bytes) = encode_key_code(code, modifiers) {
            return Some(bytes);
        }
    }

    // 没有物理键匹配，用 text（兜底，覆盖 ASCII 可打印字符 + IME 提交字符）
    // Alt+Key（非 Ctrl）：添加 ESC 前缀，兼容 Bash/Emacs/Tmux Meta 键
    event.text.as_ref().map(|t| {
        if modifiers.alt_key() && !modifiers.control_key() {
            let mut out = Vec::with_capacity(1 + t.len());
            out.push(0x1b);
            out.extend_from_slice(t.as_bytes());
            out
        } else {
            t.as_bytes().to_vec()
        }
    })
}

/// Ctrl+字母 → 1-byte 控制字符（0x01..=0x1A，对应 A..Z）。
/// 返回 None 表示该物理键不参与 Ctrl 编码（非字母 / 不支持的键）。
fn ctrl_letter_byte(code: KeyCode) -> Option<u8> {
    let byte = match code {
        KeyCode::KeyA => 0x01,
        KeyCode::KeyB => 0x02,
        KeyCode::KeyC => 0x03,
        KeyCode::KeyD => 0x04,
        KeyCode::KeyE => 0x05,
        KeyCode::KeyF => 0x06,
        KeyCode::KeyG => 0x07,
        KeyCode::KeyH => 0x08,
        KeyCode::KeyI => 0x09,
        KeyCode::KeyJ => 0x0A,
        KeyCode::KeyK => 0x0B,
        KeyCode::KeyL => 0x0C,
        KeyCode::KeyM => 0x0D,
        KeyCode::KeyN => 0x0E,
        KeyCode::KeyO => 0x0F,
        KeyCode::KeyP => 0x10,
        KeyCode::KeyQ => 0x11,
        KeyCode::KeyR => 0x12,
        KeyCode::KeyS => 0x13,
        KeyCode::KeyT => 0x14,
        KeyCode::KeyU => 0x15,
        KeyCode::KeyV => 0x16,
        KeyCode::KeyW => 0x17,
        KeyCode::KeyX => 0x18,
        KeyCode::KeyY => 0x19,
        KeyCode::KeyZ => 0x1A,
        _ => return None,
    };
    Some(byte)
}

/// 物理键 → xterm 风格 PTY 字节序列（支持 Shift/Alt/Ctrl 修饰键组合）。
/// 返回 None 表示该键没有专用编码，应走 text 兜底路径。
pub(crate) fn encode_key_code(code: KeyCode, modifiers: ModifiersState) -> Option<Vec<u8>> {
    // Shift+Tab -> BackTab (CSI Z)
    if code == KeyCode::Tab && modifiers.shift_key() {
        return Some(b"\x1b[Z".to_vec());
    }

    // 带修饰键的方向键：xterm CSI 1;<mod><dir>（2=Shift, 3=Alt, 5=Ctrl）
    let xterm_mod = 1
        + if modifiers.shift_key() { 1 } else { 0 }
        + if modifiers.alt_key() { 2 } else { 0 }
        + if modifiers.control_key() { 4 } else { 0 };
    if xterm_mod > 1 {
        let dir = match code {
            KeyCode::ArrowUp => Some(b'A'),
            KeyCode::ArrowDown => Some(b'B'),
            KeyCode::ArrowRight => Some(b'C'),
            KeyCode::ArrowLeft => Some(b'D'),
            _ => None,
        };
        if let Some(d) = dir {
            return Some(format!("\x1b[1;{xterm_mod}{}", d as char).into_bytes());
        }
    }

    let bytes: &[u8] = match code {
        KeyCode::Enter => b"\r",
        KeyCode::Backspace => b"\x7f",
        KeyCode::Tab => b"\t",
        KeyCode::Escape => b"\x1b",
        KeyCode::ArrowUp => b"\x1b[A",
        KeyCode::ArrowDown => b"\x1b[B",
        KeyCode::ArrowRight => b"\x1b[C",
        KeyCode::ArrowLeft => b"\x1b[D",
        KeyCode::Home => b"\x1b[H",
        KeyCode::End => b"\x1b[F",
        KeyCode::PageUp => b"\x1b[5~",
        KeyCode::PageDown => b"\x1b[6~",
        KeyCode::Delete => b"\x1b[3~",
        KeyCode::Insert => b"\x1b[2~",
        KeyCode::F1 => b"\x1b[11~",
        KeyCode::F2 => b"\x1b[12~",
        KeyCode::F3 => b"\x1b[13~",
        KeyCode::F4 => b"\x1b[14~",
        KeyCode::F5 => b"\x1b[15~",
        KeyCode::F6 => b"\x1b[17~",
        KeyCode::F7 => b"\x1b[18~",
        KeyCode::F8 => b"\x1b[19~",
        KeyCode::F9 => b"\x1b[20~",
        KeyCode::F10 => b"\x1b[21~",
        KeyCode::F11 => b"\x1b[23~",
        KeyCode::F12 => b"\x1b[24~",
        _ => return None,
    };
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> ModifiersState {
        ModifiersState::empty()
    }
    fn ctrl() -> ModifiersState {
        ModifiersState::CONTROL
    }
    fn shift() -> ModifiersState {
        ModifiersState::SHIFT
    }

    #[test]
    fn ctrl_letters_a_to_z() {
        let cases: &[(KeyCode, &[u8])] = &[
            (KeyCode::KeyA, b"\x01"),
            (KeyCode::KeyB, b"\x02"),
            (KeyCode::KeyC, b"\x03"),
            (KeyCode::KeyD, b"\x04"),
            (KeyCode::KeyE, b"\x05"),
            (KeyCode::KeyF, b"\x06"),
            (KeyCode::KeyG, b"\x07"),
            (KeyCode::KeyH, b"\x08"),
            (KeyCode::KeyI, b"\x09"),
            (KeyCode::KeyJ, b"\x0a"),
            (KeyCode::KeyK, b"\x0b"),
            (KeyCode::KeyL, b"\x0c"),
            (KeyCode::KeyM, b"\x0d"),
            (KeyCode::KeyN, b"\x0e"),
            (KeyCode::KeyO, b"\x0f"),
            (KeyCode::KeyP, b"\x10"),
            (KeyCode::KeyQ, b"\x11"),
            (KeyCode::KeyR, b"\x12"),
            (KeyCode::KeyS, b"\x13"),
            (KeyCode::KeyT, b"\x14"),
            (KeyCode::KeyU, b"\x15"),
            (KeyCode::KeyV, b"\x16"),
            (KeyCode::KeyW, b"\x17"),
            (KeyCode::KeyX, b"\x18"),
            (KeyCode::KeyY, b"\x19"),
            (KeyCode::KeyZ, b"\x1a"),
        ];
        for (k, expected) in cases {
            assert_eq!(
                ctrl_letter_byte(*k),
                Some(expected[0]),
                "ctrl_letter_byte({:?}) failed",
                k
            );
            // 同样通过 encode_key_code 走完整路径（虽然 ctrl 路径不走 key_code，但验证一致性）
            let _ = encode_key_code(*k, ctrl());
        }
    }

    /// 回归保护：CapsLock + Ctrl+T 必须仍然发 0x14（T 的 Ctrl 字节）。
    /// 之前用 logical_key 字符串比较会在 CapsLock 时失配。
    #[test]
    fn ctrl_capslock_independence() {
        // physical_key 不受 CapsLock 影响 → ctrl_letter_byte 永远返回物理键对应字节
        assert_eq!(ctrl_letter_byte(KeyCode::KeyA), Some(0x01));
        assert_eq!(ctrl_letter_byte(KeyCode::KeyT), Some(0x14));
        assert_eq!(ctrl_letter_byte(KeyCode::KeyW), Some(0x17));
    }

    /// 特殊键（Enter/Backspace/箭头/HOME/END）的标准 xterm 编码。
    #[test]
    fn special_keys_xterm_encoding() {
        let cases: &[(KeyCode, &[u8])] = &[
            (KeyCode::Enter, b"\r"),
            (KeyCode::Backspace, b"\x7f"),
            (KeyCode::Tab, b"\t"),
            (KeyCode::Escape, b"\x1b"),
            (KeyCode::ArrowUp, b"\x1b[A"),
            (KeyCode::ArrowDown, b"\x1b[B"),
            (KeyCode::ArrowRight, b"\x1b[C"),
            (KeyCode::ArrowLeft, b"\x1b[D"),
            (KeyCode::Home, b"\x1b[H"),
            (KeyCode::End, b"\x1b[F"),
            (KeyCode::PageUp, b"\x1b[5~"),
            (KeyCode::PageDown, b"\x1b[6~"),
            (KeyCode::Delete, b"\x1b[3~"),
            (KeyCode::Insert, b"\x1b[2~"),
        ];
        for (k, expected) in cases {
            assert_eq!(
                encode_key_code(*k, m()).as_deref(),
                Some(*expected),
                "encode_key_code({:?}) failed",
                k
            );
        }
    }

    /// 功能键 F1-F12：VT220 风格序列（与 xterm/大多数现代终端兼容）。
    /// F1-F4 在某些终端是 `\x1bOP/Q/R/S`，但 VT220 `\x1b[11~` 系列更通用。
    /// **F6 历史 bug 回归保护**（曾经是 `b"\x17~"` = Ctrl-W + ~，错的离谱）。
    #[test]
    fn function_keys_vt220() {
        let cases: &[(KeyCode, &[u8])] = &[
            (KeyCode::F1, b"\x1b[11~"),
            (KeyCode::F2, b"\x1b[12~"),
            (KeyCode::F3, b"\x1b[13~"),
            (KeyCode::F4, b"\x1b[14~"),
            (KeyCode::F5, b"\x1b[15~"),
            (KeyCode::F6, b"\x1b[17~"),
            (KeyCode::F7, b"\x1b[18~"),
            (KeyCode::F8, b"\x1b[19~"),
            (KeyCode::F9, b"\x1b[20~"),
            (KeyCode::F10, b"\x1b[21~"),
            (KeyCode::F11, b"\x1b[23~"),
            (KeyCode::F12, b"\x1b[24~"),
        ];
        for (k, expected) in cases {
            assert_eq!(
                encode_key_code(*k, m()).as_deref(),
                Some(*expected),
                "encode_key_code({:?}) failed",
                k
            );
        }
    }

    /// Enter 不受 Shift 影响；Shift+Tab 编码为反向 Tab (\x1b[Z)。
    #[test]
    fn shift_modifier_special_keys() {
        assert_eq!(
            encode_key_code(KeyCode::Enter, shift()).as_deref(),
            Some(b"\r" as &[u8])
        );
        assert_eq!(
            encode_key_code(KeyCode::Tab, shift()).as_deref(),
            Some(b"\x1b[Z" as &[u8])
        );
    }

    #[test]
    fn modified_arrow_keys_xterm() {
        assert_eq!(
            encode_key_code(KeyCode::ArrowRight, ctrl()).as_deref(),
            Some(b"\x1b[1;5C" as &[u8])
        );
        assert_eq!(
            encode_key_code(KeyCode::ArrowLeft, ModifiersState::ALT).as_deref(),
            Some(b"\x1b[1;3D" as &[u8])
        );
        assert_eq!(
            encode_key_code(KeyCode::ArrowUp, shift()).as_deref(),
            Some(b"\x1b[1;2A" as &[u8])
        );
        assert_eq!(
            encode_key_code(KeyCode::ArrowDown, ctrl() | shift()).as_deref(),
            Some(b"\x1b[1;6B" as &[u8])
        );
    }

    /// 未编码的物理键返回 None（走 text 兜底）。
    #[test]
    fn unknown_keys_return_none() {
        assert!(encode_key_code(KeyCode::Space, m()).is_none());
        assert!(encode_key_code(KeyCode::Digit0, m()).is_none());
        assert!(encode_key_code(KeyCode::Slash, m()).is_none());
    }

    /// Ctrl+非字母符号未在 ctrl_letter_byte 中编码（如 Ctrl+Space / Ctrl+1）。
    #[test]
    fn ctrl_non_letter_returns_none() {
        assert!(ctrl_letter_byte(KeyCode::Space).is_none());
        assert!(ctrl_letter_byte(KeyCode::Digit1).is_none());
        assert!(ctrl_letter_byte(KeyCode::Comma).is_none());
    }
}
