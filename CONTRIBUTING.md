# Contributing to Tether / 参与 Tether 贡献

Thank you for your interest in contributing to **Tether**!  
感谢您对 **Tether** 开源项目的关注与贡献！

## Development Setup / 开发环境

1. Install Rust `1.85+` via [rustup](https://rustup.rs/).
2. On Linux, install windowing/font system headers:
   ```bash
   sudo apt-get install -y libgtk-3-dev libwayland-dev libxkbcommon-dev pkg-config
   ```
3. Build and run all tests:
   ```bash
   cargo test --workspace
   cargo build --bin tether
   ```

## Workspace Layout / 项目结构

- `crates/core` — Terminal state machine (`Grid` / VTE performer), ConPTY & Unix PTY, SSH (`russh`), SFTP, encrypted vault, TOML config, and zero-dependency Markdown/Mermaid parsers + ANSI/Unicode CLI renderer.
- `crates/render` — `wgpu` rendering backend, `glyphon`/`cosmic-text` engine, SDF `QuadRenderer`, and themes.
- `crates/ui` — Declarative Flex layout engine, widgets (`Dropdown`, `TextInput`, `ContextMenu`, etc.), split-pane tree, Settings/SSH/SFTP views, and `MermaidView`.
- `crates/app` — `winit` event loop, frame builder, right-split live preview pane, native OS file dialogs (`rfd`), window vibrancy, and CLI subcommands (`render`, `view`).

## Pull Request Guidelines / PR 规范

- Keep changes focused and minimal; avoid unnecessary new dependencies.
- Maintain **zero compiler warnings** (`cargo check --workspace --tests`).
- Add or update unit tests for any behavioral change or bug fix.
- Verify UI changes visually on your target platform when applicable.
- Ensure all code and documentation contributions are compatible with the [MIT License](LICENSE).

## Reporting Issues / 提交问题

Please use the GitHub Issue templates in `.github/ISSUE_TEMPLATE/` and include your OS, Tether version, shell/TUI app (if relevant), and reproduction steps.
