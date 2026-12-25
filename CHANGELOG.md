# Changelog

All notable changes to **Tether** are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.1.0] - 2026-12-24

### Added
- **Terminal Core & Compatibility (M1–M7, M14)**: `wgpu` + `glyphon` rendering pipeline, Windows ConPTY & Unix PTY (`macOS`/`Linux`), 24-bit truecolor, 256 colors, `DECSTBM`, `alt_screen`, `DIM`/`STRIKETHROUGH`, `pending_wrap`, CJK wide-char handling, soft-wrap reflow, `OSC 0/2/8/52`, `Mode 2026`, `TERM=xterm-256color`/`COLORTERM=truecolor` injection, scrollback search (`Ctrl+Shift+S`), stream selection, double/triple-click, and `Ctrl+Click` URL launching.
- **UI Framework & Aesthetics (M3, M7–M11, M15)**: Tab bar with hover capsules & vector icons, declarative Flex layout engine, system monospace/CJK font dropdowns, SDF rounded/shadowed controls, 6 themes, custom background & foreground (`fg_color`) swatches, minimalist status bar, true window transparency, Windows Acrylic/Mica, and macOS `NSVisualEffectView` vibrancy.
- **SSH, SFTP & Vault (M4, M8–M10)**: `russh` SSH client with `known_hosts` verification, AES-256-GCM password vault, two-pane SSH manager with TOML import/export, `connections.toml` hot reload, dual-pane SFTP tab (upload/download/mkdir/rename/delete modals), and native OS file dialogs (`rfd`).
- **Markdown & Multi-Diagram Mermaid Renderer (M16–M18)**: Zero-dependency parser & renderer supporting `H1`–`H6`, lists, blockquotes, fenced code blocks, GFM tables, and multiple embedded Mermaid diagrams (`flowchart`, `stateDiagram`, `sequenceDiagram`); CLI `tether render` (ANSI/Unicode stdout) and `tether view` (`OSC 777;tether-view`); terminal **right-split live preview pane** triggered by `Ctrl+Click` on `.md`/`.mmd` paths, right-clicking selected text, or `tether view`.
- **Cross-Platform Packaging & Open Source Readiness (M12–M13, M18)**: Windows NSIS installer (`assets/icon.ico`), macOS `arm64` DMG (`assets/icon.icns`), three-OS GitHub Actions CI matrix, MIT `LICENSE`, bilingual `README.md` / `README.zh-CN.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, and issue/PR templates.
