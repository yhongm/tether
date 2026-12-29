const REPO = "yhongm/tether";

const I18N = {
  zh: {
    nav_features: "功能特性",
    nav_downloads: "下载",
    nav_cli: "命令行与快捷键",
    nav_privacy: "隐私协议",
    hero_title: '极速、现代的<br /><span class="accent">GPU 加速</span>跨平台终端',
    hero_subtitle:
      "基于 Rust + wgpu 构建。集成原生毛玻璃、SSH 与双栏 SFTP、内置 Markdown + Mermaid 分屏预览、本地 ACP 智能体与原生 Android 客户端。",
    hero_download_cta: "下载最新版本",
    hero_github: "查看源码",
    mock_ai_text: "已通过 ACP 协议动态发现模型与思考强度（thought_level）。",
    dl_title: "下载 Tether",
    dl_subtitle: "选择你的平台。所有安装包均来自 GitHub Releases 官方构建。",
    badge_current: "当前平台",
    dl_win_desc: "支持 ConPTY、Acrylic/Mica 原生毛玻璃、自定义应用图标与静默无黑框启动。",
    dl_win_btn: "下载 Windows 安装包",
    dl_mac_desc: "支持 NSVisualEffectView 毛玻璃、原生文件选择器与 Cmd 快捷键。",
    dl_mac_btn: "下载 macOS DMG",
    dl_mac_tip: '首次打开若提示已损坏，可执行：<code>xattr -cr /Applications/Tether.app</code>',
    dl_and_desc: "原生 SSH 多会话保活、内置全英文键盘与常用符号行、AI 配置与对话分析、终端内嵌 Markdown/Mermaid 渲染、SFTP 文件管理、双指缩放与长按复制粘贴。",
    dl_and_btn: "下载 Android APK",
    dl_and_tip: '包名 <code>com.yhongm.tether</code> · API 36 · 支持 16 KB 页面大小。',
    dl_all_releases: "查看全部历史版本 →",
    feat_title: "为效率与美感而生",
    feat_subtitle: "从底层渲染管线到 AI 智能体工作流，全链路自主可控。",
    f1_title: "GPU 加速渲染引擎",
    f1_desc: "Rust + wgpu + glyphon + SDF 圆角着色器。完整支持 24-bit 真彩、CJK 宽字符保护、软换行重排与 Mode 2026 同步输出。",
    f2_title: "原生毛玻璃与主题",
    f2_desc: "Windows Acrylic/Mica 与 macOS Vibrancy 原生透明效果，内置 6 套配色主题、系统等宽/中文字体下拉选择与自定义前背景色。",
    f3_title: "SSH 管理与双栏 SFTP",
    f3_desc: "内置 russh 客户端、AES-256-GCM 加密凭据库、TOML 导入导出与热重载，集成上传/下载/重命名/新建/删除全套 SFTP 文件传输。",
    f4_title: "Markdown + 多图 Mermaid",
    f4_desc: "零外部依赖内置渲染器，Ctrl/Cmd+点击路径即可在右侧分屏实时预览，支持 flowchart、stateDiagram 与 sequenceDiagram。",
    f5_title: "AI 助手与本地 ACP 协议",
    f5_desc: "独立双 Tab 设置页与 [ API | ACP ] 分段切换开关。支持 OpenAI/Anthropic API 及自动发现本地 ACP 智能体（如 agy、opencode、hermes-acp），动态拉取模型与思考强度。",
    f6_title: "原生 Android SSH 终端",
    f6_desc: "共用 tether-core Rust 引擎，支持 AI 配置与对话分析、终端内嵌 Markdown + Mermaid 矢量渲染、内置全英文 QWERTY + 常用符号/命令快捷栏、8 套主题与 SFTP 文件传输。",
    cli_title: "命令行工具",
    cli_desc: "既可作为独立终端启动，也可直接在命令行中渲染 Markdown 与 Mermaid 图表。",
    cli_c1: "终端内直接渲染 Markdown",
    cli_c2: "右侧分屏实时预览（支持管道与 SSH）",
    cli_c3: "直连 SSH 主机",
    sc_title: "常用快捷键",
    sc_desc: "Windows / Linux 使用 Ctrl，macOS 使用 Cmd。",
    sc_new_tab: "新建标签页",
    sc_close_tab: "关闭标签页",
    sc_search: "终端内搜索",
    sc_md: "打开 Markdown / Mermaid",
    sc_split_v: "左右分屏",
    sc_split_h: "上下分屏",
    sc_preview: "分屏预览 .md / .mmd",
  },
  en: {
    nav_features: "Features",
    nav_downloads: "Downloads",
    nav_cli: "CLI & Shortcuts",
    nav_privacy: "Privacy",
    hero_title: 'A fast, modern<br /><span class="accent">GPU-accelerated</span> terminal',
    hero_subtitle:
      "Built with Rust + wgpu. Native frosted glass, SSH & dual-pane SFTP, built-in Markdown + Mermaid split preview, Local ACP AI Agents, and a native Android client.",
    hero_download_cta: "Download Latest",
    hero_github: "View Source",
    mock_ai_text: "Dynamically discovered models & thinking level (thought_level) via ACP.",
    dl_title: "Download Tether",
    dl_subtitle: "Pick your platform. All binaries are published via official GitHub Releases.",
    badge_current: "Your OS",
    dl_win_desc: "ConPTY support, native Acrylic/Mica frosted glass, custom app icon, and console-free launch.",
    dl_win_btn: "Download Windows Installer",
    dl_mac_desc: "NSVisualEffectView vibrancy, native OS file pickers, and Cmd shortcuts.",
    dl_mac_btn: "Download macOS DMG",
    dl_mac_tip: 'If Gatekeeper warns on first launch, run: <code>xattr -cr /Applications/Tether.app</code>',
    dl_and_desc: "Native multi-tab SSH keep-alive, English QWERTY + symbol bar, AI config & Q&A, inline Markdown/Mermaid rendering, SFTP, pinch-to-zoom, and long-press copy/paste.",
    dl_and_btn: "Download Android APK",
    dl_and_tip: 'Package <code>com.yhongm.tether</code> · API 36 · 16 KB page-size aligned.',
    dl_all_releases: "View all releases →",
    feat_title: "Engineered for speed & clarity",
    feat_subtitle: "From the GPU rendering pipeline to local ACP AI agent workflows.",
    f1_title: "GPU-Accelerated Engine",
    f1_desc: "Rust + wgpu + glyphon + SDF quad shader with 24-bit truecolor, CJK wide-char protection, soft-wrap reflow, and Mode 2026 sync.",
    f2_title: "Native Frosted Glass & Themes",
    f2_desc: "Windows Acrylic/Mica & macOS Vibrancy transparency, 6 built-in themes, system monospace/CJK font dropdowns, and custom colors.",
    f3_title: "SSH Manager & Dual-Pane SFTP",
    f3_desc: "Built-in russh client, AES-256-GCM vault, TOML import/export with hot reload, and full SFTP upload/download/rename/mkdir/delete.",
    f4_title: "Markdown + Multi-Diagram Mermaid",
    f4_desc: "Zero-dependency renderer. Ctrl/Cmd+Click any .md or .mmd path for side-by-side preview of flowcharts, state & sequence diagrams.",
    f5_title: "AI Agent & Local ACP Protocol",
    f5_desc: "Two-tab settings with [ API | ACP ] segmented switch. Supports OpenAI/Anthropic APIs and auto-discovered local ACP agents (agy, opencode, hermes-acp) with live model & thinking level discovery.",
    f6_title: "Native Android SSH Client",
    f6_desc: "Powered by tether-core Rust engine with AI config/Q&A, inline Markdown + vector Mermaid rendering inside the terminal, English QWERTY + symbol bar, 8 themes, and SFTP.",
    cli_title: "CLI Tools",
    cli_desc: "Launch as a desktop terminal or render Markdown & Mermaid straight in stdout.",
    cli_c1: "Render Markdown in terminal",
    cli_c2: "Side-by-side live preview (pipes & SSH)",
    cli_c3: "Connect directly via SSH",
    sc_title: "Shortcuts",
    sc_desc: "Use Ctrl on Windows / Linux, Cmd on macOS.",
    sc_new_tab: "New Tab",
    sc_close_tab: "Close Tab",
    sc_search: "Search in Terminal",
    sc_md: "Open Markdown / Mermaid",
    sc_split_v: "Split Left / Right",
    sc_split_h: "Split Top / Bottom",
    sc_preview: "Split Preview .md / .mmd",
  },
};

function detectPlatform() {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes("android")) return "android";
  if (ua.includes("mac os") || ua.includes("macintosh")) return "macos";
  if (ua.includes("win")) return "windows";
  return null;
}

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "";
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(1)} MB`;
}

function applyLang(lang) {
  const dict = I18N[lang] || I18N.zh;
  document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    const key = el.getAttribute("data-i18n");
    if (dict[key] !== undefined) {
      el.innerHTML = dict[key];
    }
  });
  document.querySelectorAll(".lang-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.lang === lang);
  });
  localStorage.setItem("tether-lang", lang);
  updatePrimaryCta(lang);
}

function updatePrimaryCta(lang) {
  const plat = detectPlatform();
  const btn = document.getElementById("primary-download-btn");
  const label = document.getElementById("primary-download-label");
  if (!btn || !label) return;
  const linkMap = {
    windows: document.getElementById("win-download"),
    macos: document.getElementById("mac-download"),
    android: document.getElementById("android-download"),
  };
  const nameMap = {
    windows: lang === "zh" ? "下载 Windows 版" : "Download for Windows",
    macos: lang === "zh" ? "下载 macOS 版" : "Download for macOS",
    android: lang === "zh" ? "下载 Android APK" : "Download for Android",
  };
  if (plat && linkMap[plat]) {
    btn.href = linkMap[plat].href;
    label.textContent = nameMap[plat];
  }
}

function highlightCurrentPlatform() {
  const plat = detectPlatform();
  if (!plat) return;
  const card = document.querySelector(`.dl-card[data-platform="${plat}"]`);
  if (!card) return;
  card.classList.add("is-current");
  const badge = card.querySelector(".dl-badge");
  if (badge) badge.hidden = false;
}

async function hydrateLatestRelease() {
  try {
    const resp = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!resp.ok) return;
    const data = await resp.json();
    const tag = data.tag_name || "v0.1.0";
    const pillText = document.getElementById("release-pill-text");
    if (pillText) pillText.textContent = `Latest Release · ${tag}`;

    const meta = document.getElementById("release-meta-note");
    if (meta && data.published_at) {
      const dateStr = data.published_at.slice(0, 10);
      meta.textContent = `${tag} · Released ${dateStr} · MIT License`;
    }

    const assets = Array.isArray(data.assets) ? data.assets : [];
    const pick = (fn) => assets.find((a) => fn((a.name || "").toLowerCase()));
    const win = pick((n) => n.endsWith(".exe"));
    const mac = pick((n) => n.endsWith(".dmg"));
    const apk = pick((n) => n.endsWith(".apk"));

    if (win) {
      document.getElementById("win-download").href = win.browser_download_url;
      document.getElementById("win-filename").textContent = win.name;
      document.getElementById("win-size").textContent = formatBytes(win.size);
    }
    if (mac) {
      document.getElementById("mac-download").href = mac.browser_download_url;
      document.getElementById("mac-filename").textContent = mac.name;
      document.getElementById("mac-size").textContent = formatBytes(mac.size);
    }
    if (apk) {
      document.getElementById("android-download").href = apk.browser_download_url;
      document.getElementById("android-filename").textContent = apk.name;
      document.getElementById("android-size").textContent = formatBytes(apk.size);
    }
    const lang = localStorage.getItem("tether-lang") || "zh";
    updatePrimaryCta(lang);
  } catch {
    // Fallback links in HTML remain active
  }
}

document.addEventListener("DOMContentLoaded", () => {
  const saved = localStorage.getItem("tether-lang");
  const initial = saved || (navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en");
  highlightCurrentPlatform();
  applyLang(initial);

  document.querySelectorAll(".lang-btn").forEach((btn) => {
    btn.addEventListener("click", () => applyLang(btn.dataset.lang));
  });

  document.querySelectorAll(".copy-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(btn.dataset.copy || "");
        const prev = btn.textContent;
        btn.textContent = "Copied!";
        setTimeout(() => (btn.textContent = prev), 1400);
      } catch {
        btn.textContent = "Copy";
      }
    });
  });

  hydrateLatestRelease();
});
