<p align="center">
  <img src="assets/icon.svg" alt="Tether Logo" width="96" height="96" />
</p>

<h1 align="center">Tether</h1>

<p align="center">
  A fast, cross-platform, GPU-accelerated <strong>terminal emulator</strong> and <strong>SSH / SFTP client</strong> written in Rust + <code>wgpu</code>.<br />
  Local shells, Windows/macOS/Android SSH terminal, native frosted glass, split panes, built-in Markdown + Mermaid rendering, and Local ACP AI Agents.
</p>

<p align="center">
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://yhongm.github.io/tether/"><img alt="Website & Downloads" src="https://img.shields.io/badge/Website%20%26%20Downloads-GitHub%20Pages-e8a838.svg" /></a>
  <a href="https://github.com/yhongm/tether/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/yhongm/tether?color=e8a838" /></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg" /></a>
  <img alt="Rust 1.85+" src="https://img.shields.io/badge/rust-1.85%2B-orange.svg" />
  <img alt="Platforms" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-lightgrey.svg" />
  <img alt="Tests" src="https://img.shields.io/badge/tests-317%20passing-brightgreen.svg" />
</p>

<p align="center">
  🌐 <strong>Official Release &amp; Download Page:</strong> <a href="https://yhongm.github.io/tether/">https://yhongm.github.io/tether/</a> (Windows · macOS · Android)
</p>

---

## Features

- **GPU-Accelerated Terminal Engine** (`wgpu` + `glyphon` + SDF Quad shader)
  - Crisp sRGB-accurate rendering, rounded UI cards, soft shadows, and anti-aliased borders
  - Full VT/ANSI compatibility: truecolor (24-bit RGB), 256 colors, `DECSTBM`, `alt_screen`, `DIM`/`STRIKETHROUGH`, `pending_wrap`, CJK wide-character protection, soft-wrap reflow, `OSC 0/2/8/52`, and `Mode 2026` synchronized output
  - Smoothly runs modern TUI apps such as `vim`, `htop`, and Claude Code
- **Cross-Platform Shells & Native Aesthetics**
  - Windows ConPTY (`PowerShell 7`, `Windows PowerShell`, `CMD`, `Git Bash`, `WSL`) & Unix PTY (`zsh`, `bash`, `fish`, etc.)
  - True window transparency & native frosted glass: Windows **Acrylic / Mica** (`WS_EX_NOREDIRECTIONBITMAP` + DWM) and macOS **NSVisualEffectView Vibrancy**
  - 6 built-in themes (`dark`, `light`, `solarized_dark`, `catppuccin_mocha`, `tokyo_night`, `gruvbox_dark`), custom background & foreground colors, system monospace & CJK font dropdowns
- **SSH Connection Manager & SFTP**
  - Built-in SSH client (`russh`) with `~/.ssh/known_hosts` verification and AES-256-GCM encrypted password vault (`master.key`)
  - Two-pane SSH manager with alias, password or key-file auth (via native OS file dialogs), delete, and **TOML import/export**
  - Live `connections.toml` hot reload
  - Integrated dual-pane SFTP file transfer tab (upload, download, mkdir, rename, delete, progress tracking, auto-refresh)
- **Built-in Markdown + Multi-Diagram Mermaid Renderer** *(zero extra deps)*
  - Supports `H1`–`H6`, CJK-aware wrapped paragraphs, lists, blockquotes, fenced code blocks, GFM tables, horizontal rules, and **unlimited embedded Mermaid diagrams** (`flowchart`/`graph`, `stateDiagram`/`stateDiagram-v2`, `sequenceDiagram`)
  - **Right-Split Live Preview inside the terminal**:
    - `Ctrl+Click` (`Cmd+Click` on macOS) any `.md` / `.mmd` / `.mermaid` path in terminal output to preview it side by side
    - Select Markdown or Mermaid text in the terminal → Right-click → **Preview Markdown / Mermaid**
    - Drag the vertical divider to resize, scroll independently, pop out into a full **Tab**, or close with `×`
  - **CLI Preview (`tether render` & `tether view`)**:
    - `tether render README.md` outputs ANSI-colored Markdown + Unicode box-drawing Mermaid diagrams directly to stdout
    - `tether view README.md` opens the side-by-side SDF preview inside Tether via `OSC 777;tether-view` (supports chunked inline mode for pipes & SSH; gracefully falls back to `render` in external terminals)

## Quick Start

### Prerequisites

- **Rust** `1.85+` (stable toolchain)
- **Linux only**: GTK3, Wayland, and xkbcommon dev libraries (`libgtk-3-dev libwayland-dev libxkbcommon-dev`)

### Build & Run

```bash
# Build & launch
cargo run --release --bin tether

# Run tests
cargo test --workspace
```

### CLI Usage

```bash
# Launch directly with an SSH connection, shell profile, or Markdown/Mermaid tab
tether --ssh user@host:22
tether --ssh user@host --ssh-key ~/.ssh/id_ed25519
tether --shell "PowerShell 7"
tether --mermaid docs/architecture.md

# Render Markdown & Mermaid directly in stdout (no GUI window, no log file)
tether render README.md
tether render README.md --width 88 --no-color
cat README.md | tether render

# Open side-by-side live preview inside Tether (falls back to `render` outside Tether)
tether view README.md
tether view README.md --inline
```

## Keyboard & Mouse Shortcuts

| Action | Windows / Linux | macOS |
|--------|-----------------|-------|
| New Tab | `Ctrl+Shift+T` | `Cmd+Shift+T` |
| Close Tab | `Ctrl+Shift+W` | `Cmd+Shift+W` |
| Search in Terminal | `Ctrl+Shift+S` | `Cmd+Shift+S` |
| Open Markdown / Mermaid | `Ctrl+Shift+M` | `Cmd+Shift+M` |
| Open URL in Browser | `Ctrl+Click` | `Cmd+Click` |
| Preview `.md` / `.mmd` in Split Pane | `Ctrl+Click` | `Cmd+Click` |
| Preview Selected Text | Right-click → `Preview Markdown / Mermaid` | Right-click → `Preview Markdown / Mermaid` |
| Split Terminal Left/Right | `Alt+Shift+D` | `Alt+Shift+D` |
| Split Terminal Top/Bottom | `Alt+Shift+H` | `Alt+Shift+H` |
| Switch Pane Focus | `Alt+Tab` / Click | `Alt+Tab` / Click |
| Close Active Pane | `Alt+W` | `Alt+W` |
| Copy / Paste | `Ctrl+Shift+C` / `Ctrl+Shift+V` | `Cmd+Shift+C` / `Cmd+Shift+V` |

## Architecture

```mermaid
flowchart LR
    Core["tether-core\n(Grid / VT / ConPTY / Unix PTY\nSSH / SFTP / Vault / Mermaid)"]
    Render["tether-render\n(wgpu / glyphon / SDF Quad / Theme)"]
    UI["tether-ui\n(Flex Layout / Widgets / Split Tree\nSettings / SSH / SFTP / Markdown View)"]
    App["tether (app)\n(winit Event Loop / Preview Pane\nCLI render & view / IPC)"]

    Core --> Render --> UI --> App
    Core --> UI
    Core --> App
```

## Packaging

- **Windows installer (NSIS)**: `packaging/windows/tether.nsi` → builds `dist/Tether-0.1.0-x64-setup.exe` with `assets/icon.ico`
- **macOS disk image (DMG)**: `packaging/macos/build_dmg.sh` → builds `dist/Tether-0.1.0-arm64.dmg` with `assets/icon.icns`

> **Note on code signing certificates**: Open-source **licensing** is provided via the MIT [LICENSE](LICENSE). Official Windows Authenticode (`.pfx`/EV) and macOS Apple Developer ID notarization certificates are maintainer-specific and intentionally **not** committed to this repository; release builds can be ad-hoc signed on macOS and unsigned/user-signed on Windows until maintainer certificates are configured in CI secrets.

## Documentation

- [English README](README.md) | [简体中文 README](README.zh-CN.md)
- [Progress Log](docs/progress.md)
- [Changelog](CHANGELOG.md)
- [Contributing Guide](CONTRIBUTING.md)
- [Security Policy](SECURITY.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)

## License

Tether is open-source software licensed under the [MIT License](LICENSE).
