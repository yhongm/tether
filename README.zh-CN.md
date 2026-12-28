<p align="center">
  <img src="assets/icon.svg" alt="Tether Logo" width="96" height="96" />
</p>

<h1 align="center">Tether</h1>

<p align="center">
  基于 Rust + <code>wgpu</code> 构建的<strong>跨平台 GPU 加速终端模拟器</strong>与 <strong>SSH 终端 / SFTP 工具</strong>。<br />
  支持 Windows、macOS 与 Android SSH 终端，集成本地 Shell、SSH/SFTP 客户端、原生毛玻璃、分屏窗格、零依赖 Markdown + 多图 Mermaid 预览与 AI ACP 智能体。
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<p align="center">
  <a href="https://yhongm.github.io/tether/"><img alt="官方网站与下载" src="https://img.shields.io/badge/%E5%AE%98%E7%BD%91%E4%B8%8E%E4%B8%8B%E8%BD%BD-GitHub%20Pages-e8a838.svg" /></a>
  <a href="https://github.com/yhongm/tether/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/yhongm/tether?color=e8a838" /></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg" /></a>
  <img alt="Rust 1.85+" src="https://img.shields.io/badge/rust-1.85%2B-orange.svg" />
  <img alt="Platforms" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-lightgrey.svg" />
  <img alt="Tests" src="https://img.shields.io/badge/tests-317%20passing-brightgreen.svg" />
</p>

<p align="center">
  🌐 <strong>官方发布与下载页：</strong> <a href="https://yhongm.github.io/tether/">https://yhongm.github.io/tether/</a>（Windows · macOS · Android）
</p>

---

## 核心特性

- **GPU 加速终端渲染引擎**（`wgpu` + `glyphon` + 单 Pass SDF Quad 着色器）
  - 准确的 sRGB → Linear 色彩空间渲染，支持圆角控件、内描边与柔和投影
  - 完整 VT/ANSI 兼容性：24 位真彩色、256 色、`DECSTBM`、交替屏、`DIM`/`STRIKETHROUGH`、`pending_wrap`、中文宽字符保护、软换行重排（Reflow）、`OSC 0/2/8/52` 与 `Mode 2026` 同步输出
  - 稳定运行 `vim`、`htop`、Claude Code 等现代 TUI 应用
- **跨平台 Shell 与原生毛玻璃视觉**
  - 支持 Windows ConPTY（自动探测 `PowerShell 7`、`Windows PowerShell`、`CMD`、`Git Bash`、`WSL`）与 Unix PTY（`zsh`、`bash`、`fish` 等）
  - 原生窗口透明与毛玻璃：Windows **Acrylic / Mica**（`WS_EX_NOREDIRECTIONBITMAP` + DWM）与 macOS **NSVisualEffectView Vibrancy**
  - 内置 6 套主题（`dark`、`light`、`solarized_dark`、`catppuccin_mocha`、`tokyo_night`、`gruvbox_dark`），支持自定义背景色、前景字体色与系统等宽/中文字体下拉选择
- **SSH 连接管理与 SFTP 文件传输**
  - 内置 SSH 客户端（`russh`），支持 `~/.ssh/known_hosts` 指纹校验与 AES-256-GCM 加密凭据库（`master.key`）
  - 双栏通用 SSH 管理页面：支持别名、密码/私钥认证（调用系统原生文件选择器）、删除与 **TOML 配置导入/导出**
  - `connections.toml` 文件变动自动热重载
  - 内置双栏 SFTP 文件传输 Tab（上传、下载、新建目录、重命名、删除确认弹窗、传输进度与完成后自动刷新）
- **内置 Markdown + 多图 Mermaid 渲染器**（*零新增第三方依赖*）
  - 支持 `H1`–`H6` 标题、CJK 感知自动换行段落、无序/有序列表、引用块、围栏代码块、GFM 表格、分割线，以及**任意多张内嵌 Mermaid 图表**（`flowchart`/`graph`、`stateDiagram`/`stateDiagram-v2`、`sequenceDiagram`）
  - **终端内右侧分屏实时预览**：
    - 在终端输出中 **`Ctrl+点击`**（macOS 为 `Cmd+点击`）任意 `.md` / `.mmd` / `.mermaid` 文件路径，立即在右侧分屏渲染（左侧终端自动缩放不遮挡）
    - 在终端中选中一段 Markdown / Mermaid 文本 → 右键 → **`Preview Markdown / Mermaid`**
    - 支持拖拽中间分割线调整宽度、独立滚轮滚动、一键点击 **`Tab`** 弹出为独立全屏标签页，或点击 **`×`** 关闭
  - **命令行直出模式（`tether render` 与 `tether view`）**：
    - `tether render README.md` 不开窗口，直接在命令行 stdout 输出 ANSI 彩色 Markdown 排版与 Unicode 框线 Mermaid 图表
    - `tether view README.md` 在 Tether 内部终端通过 `OSC 777;tether-view` 直接打开右侧分屏高清渲染（支持管道与 SSH 分块传输，在外部终端自动回退至 `render`）

## 快速开始

### 环境要求

- **Rust** `1.85+`（stable 工具链）
- **仅 Linux**：需要 GTK3、Wayland 与 xkbcommon 开发库（`libgtk-3-dev libwayland-dev libxkbcommon-dev`）

### 编译与运行

```bash
# Release 编译并运行
cargo run --release --bin tether

# 运行全部单元测试
cargo test --workspace
```

### 命令行用法

```bash
# 启动时直连 SSH、指定 Shell 或直接打开 Markdown / Mermaid 渲染 Tab
tether --ssh user@host:22
tether --ssh user@host --ssh-key ~/.ssh/id_ed25519
tether --shell "PowerShell 7"
tether --mermaid docs/architecture.md

# 直接在当前命令行 stdout 渲染 Markdown + Mermaid（无窗口、无日志文件）
tether render README.md
tether render README.md --width 88 --no-color
cat README.md | tether render

# 在 Tether 终端内触发右侧分屏实时预览（外部终端自动回退为 render）
tether view README.md
tether view README.md --inline
```

## 快捷键与鼠标操作

| 操作 | Windows / Linux | macOS |
|------|-----------------|-------|
| 新建 Tab | `Ctrl+Shift+T` | `Cmd+Shift+T` |
| 关闭 Tab | `Ctrl+Shift+W` | `Cmd+Shift+W` |
| 终端内搜索 | `Ctrl+Shift+S` | `Cmd+Shift+S` |
| 打开 Markdown / Mermaid | `Ctrl+Shift+M` | `Cmd+Shift+M` |
| 打开浏览器链接 | `Ctrl+点击` | `Cmd+点击` |
| 右侧分屏预览 `.md` / `.mmd` 路径 | `Ctrl+点击` | `Cmd+点击` |
| 预览选中 Markdown / Mermaid 文本 | 右键 → `Preview Markdown / Mermaid` | 右键 → `Preview Markdown / Mermaid` |
| 左右分屏 | `Alt+Shift+D` | `Alt+Shift+D` |
| 上下分屏 | `Alt+Shift+H` | `Alt+Shift+H` |
| 切换窗格焦点 | `Alt+Tab` / 点击 | `Alt+Tab` / 点击 |
| 关闭当前窗格 | `Alt+W` | `Alt+W` |
| 复制 / 粘贴 | `Ctrl+Shift+C` / `Ctrl+Shift+V` | `Cmd+Shift+C` / `Cmd+Shift+V` |

## 架构总览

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

## 安装包构建

- **Windows 安装包（NSIS）**：`packaging/windows/tether.nsi` → 生成 `dist/Tether-0.1.0-x64-setup.exe`（内置 `assets/icon.ico`）
- **macOS 磁盘镜像（DMG）**：`packaging/macos/build_dmg.sh` → 生成 `dist/Tether-0.1.0-arm64.dmg`（内置 `assets/icon.icns`）

> **关于开源协议与签名证书**：项目采用 **MIT 开源许可证**（详见 [LICENSE](LICENSE)）。Windows Authenticode（EV/OV 代码签名证书）与 macOS Apple Developer ID 公证证书属于发行者私钥资产，不会提交至开源仓库；仓库内默认提供 macOS ad-hoc 签名与 Windows 标准 NSIS 打包脚本，发布者可在 CI Secrets 中自行配置正式证书。

## 相关文档

- [English README](README.md) | [简体中文 README](README.zh-CN.md)
- [开发进度日志](docs/progress.md)
- [更新日志 (CHANGELOG)](CHANGELOG.md)
- [贡献指南 (CONTRIBUTING)](CONTRIBUTING.md)
- [安全策略 (SECURITY)](SECURITY.md)
- [行为准则 (CODE_OF_CONDUCT)](CODE_OF_CONDUCT.md)

## 开源协议

Tether 基于 [MIT License](LICENSE) 开源。
