package com.yhongm.tether;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

public class TerminalActivity extends Activity {
    private static final int COL_BG = MainActivity.COL_BG;
    private static final int COL_BAR = Color.rgb(0x18, 0x18, 0x25);
    private static final int COL_BTN = MainActivity.COL_SURFACE;
    private static final int COL_BORDER = MainActivity.COL_BORDER;
    private static final int COL_TEXT = MainActivity.COL_TEXT;
    private static final int COL_SUBTEXT = MainActivity.COL_SUBTEXT;
    private static final int COL_ACCENT = MainActivity.COL_ACCENT;
    private static final int COL_DANGER = MainActivity.COL_DANGER;
    private static final int COL_GREEN = MainActivity.COL_GREEN;

    private static final String PREFS_TPL = "tether_templates";
    private static final String KEY_CUSTOM_TPL = "custom_cmd_templates";
    private static final String KEY_FONT_SP = "term_font_sp";

    private static final String[][] BUILTIN_TEMPLATES = new String[][]{
            {"系统监控", "查看内存占用", "free -h"},
            {"系统监控", "查看磁盘空间", "df -h"},
            {"系统监控", "进程资源排行", "ps aux --sort=-%mem | head -n 15"},
            {"系统监控", "负载与当前用户", "uptime && whoami && pwd"},
            {"系统监控", "实时监控 htop", "htop"},
            {"网络诊断", "查看网卡与 IP", "ip a"},
            {"网络诊断", "查看监听端口", "ss -tulpn"},
            {"网络诊断", "连通性测试 ping", "ping -c 4 8.8.8.8"},
            {"网络诊断", "HTTP 头检测", "curl -I https://github.com"},
            {"Docker / 服务", "查看全部容器", "docker ps -a"},
            {"Docker / 服务", "容器资源统计", "docker stats --no-stream"},
            {"Docker / 服务", "最近系统日志", "journalctl -n 50 --no-pager"},
            {"Docker / 服务", "运行中的服务", "systemctl list-units --type=service --state=running --no-pager"},
            {"Git / 文件", "详细文件列表", "ls -la"},
            {"Git / 文件", "Git 状态", "git status"},
            {"Git / 文件", "Git 最近提交", "git log --oneline -n 15"},
            {"Tmux 会话", "列出会话", "tmux ls"},
            {"Tmux 会话", "新建会话 main", "tmux new -s main"},
            {"Tmux 会话", "恢复会话 main", "tmux attach -t main"},
    };

    private long sessionHandle = 0;
    private String currentTitle = "Terminal";
    private boolean ctrlSticky = false;
    private boolean altSticky = false;
    private Themes.Palette theme;
    private Button ctrlBtn;
    private Button altBtn;
    private TextView titleView;
    private TextView statusText;
    private View bannerBox;
    private TextView bannerText;
    private Button reconnectBtn;
    private TerminalView termView;
    private View topBarView;
    private View toolbarScrollView;
    private LinearLayout inlinePreviewBox;
    private TextView inlinePreviewTitle;
    private LinearLayout inlinePreviewContent;
    private LinearLayout inlineCmdBar;
    private TextView inlineCmdLabel;
    private TextView inlineCmdText;
    private Button inlineCmdRunBtn;
    private Button inlineExpandBtn;
    private String inlineMarkdown = "";
    private String inlineProposedCmd = "";
    private boolean inlinePreviewExpanded = false;
    private BuiltInKeyboard builtInKb;
    private boolean builtInKbVisible = true;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private boolean running = true;
    private String lastStatus = "";

    private final Runnable pollTask = new Runnable() {
        @Override
        public void run() {
            if (!running) return;
            if (sessionHandle != 0) {
                String st = NativeBridge.getStatus(sessionHandle);
                if (!st.equals(lastStatus)) {
                    lastStatus = st;
                    updateStatusUi(st);
                }
                if ("connected".equals(st)) {
                    byte[] snap = NativeBridge.snapshot(sessionHandle);
                    if (snap != null) {
                        termView.updateSnapshot(snap);
                    }
                }
            }
            handler.postDelayed(this, 33); // ~30 FPS UI poll
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        theme = Themes.current(this);

        String title = getIntent().getStringExtra("title");
        if (title == null) title = "Terminal";
        currentTitle = title;

        setContentView(buildRoot(title));

        long existing = getIntent().getLongExtra("existingHandle", 0);
        if (existing != 0 && SessionManager.find(existing) != null) {
            sessionHandle = existing;
            termView.post(() -> {
                handler.removeCallbacks(pollTask);
                handler.post(pollTask);
            });
        } else {
            termView.post(this::startSession);
        }
    }

    private void startSession() {
        if (sessionHandle != 0) {
            SessionManager.closeAndRemove(sessionHandle);
            sessionHandle = 0;
        }
        lastStatus = "";
        int cols = Math.max(24, termView.computeCols());
        int rows = Math.max(10, termView.computeRows());
        String mode = getIntent().getStringExtra("mode");
        String host = getIntent().getStringExtra("host");
        int port = getIntent().getIntExtra("port", 22);
        String user = getIntent().getStringExtra("user");
        String authType = getIntent().getStringExtra("authType");
        String password = getIntent().getStringExtra("password");
        String keyPath = getIntent().getStringExtra("keyPath");
        if ("local".equals(mode)) {
            sessionHandle = NativeBridge.connectLocal(cols, rows);
        } else {
            if ("key".equals(authType) && keyPath != null && !keyPath.isEmpty()) {
                sessionHandle = NativeBridge.connectSshKey(
                        host == null ? "" : host,
                        port,
                        user == null ? "root" : user,
                        keyPath,
                        cols,
                        rows);
            } else {
                sessionHandle = NativeBridge.connectSsh(
                        host == null ? "" : host,
                        port,
                        user == null ? "root" : user,
                        password == null ? "" : password,
                        cols,
                        rows);
            }
        }
        if (sessionHandle != 0) {
            SessionManager.add(new SessionManager.ActiveSession(
                    sessionHandle, currentTitle, mode, host, port, user, authType, password, keyPath));
        }
        handler.removeCallbacks(pollTask);
        handler.post(pollTask);
    }

    @Override
    protected void onDestroy() {
        running = false;
        handler.removeCallbacks(pollTask);
        // Keep session alive in SessionManager when returning to list!
        super.onDestroy();
    }

    private int dp(int value) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics());
    }

    private GradientDrawable roundBg(int color, int radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        return d;
    }

    private View buildRoot(String titleText) {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(COL_BG);

        // Top bar
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(COL_BAR);
        topBar.setPadding(dp(8), dp(6), dp(12), dp(6));

        Button backBtn = new Button(this);
        backBtn.setText("← 返回");
        backBtn.setAllCaps(false);
        backBtn.setTextColor(COL_TEXT);
        backBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        backBtn.setBackground(roundBg(COL_BTN, 6));
        backBtn.setMinWidth(0);
        backBtn.setMinimumWidth(0);
        backBtn.setMinHeight(0);
        backBtn.setMinimumHeight(0);
        backBtn.setPadding(dp(8), dp(4), dp(8), dp(4));
        backBtn.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        backBtn.setOnClickListener(v -> finish());
        topBar.addView(backBtn);

        TextView title = new TextView(this);
        title.setText(titleText + " ▾");
        title.setTextColor(theme.text);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setSingleLine(true);
        LinearLayout.LayoutParams tLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tLp.leftMargin = dp(10);
        title.setLayoutParams(tLp);
        title.setOnClickListener(v -> showSessionSwitcher());
        titleView = title;
        topBar.addView(title);

        statusText = new TextView(this);
        statusText.setText("连接中...");
        statusText.setTextColor(theme.accent);
        statusText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        topBar.addView(statusText);

        Button aiBtn = new Button(this);
        aiBtn.setText("AI");
        aiBtn.setAllCaps(false);
        aiBtn.setTextColor(theme.accent);
        aiBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        aiBtn.setBackground(roundBg(COL_BTN, 6));
        aiBtn.setMinWidth(0);
        aiBtn.setMinimumWidth(0);
        aiBtn.setMinHeight(0);
        aiBtn.setMinimumHeight(0);
        aiBtn.setPadding(dp(7), dp(4), dp(7), dp(4));
        LinearLayout.LayoutParams aibLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        aibLp.leftMargin = dp(6);
        aiBtn.setLayoutParams(aibLp);
        aiBtn.setOnClickListener(v -> showAiPromptDialog());
        topBar.addView(aiBtn);

        Button mdBtn = new Button(this);
        mdBtn.setText("MD");
        mdBtn.setAllCaps(false);
        mdBtn.setTextColor(theme.green);
        mdBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        mdBtn.setBackground(roundBg(COL_BTN, 6));
        mdBtn.setMinWidth(0);
        mdBtn.setMinimumWidth(0);
        mdBtn.setMinHeight(0);
        mdBtn.setMinimumHeight(0);
        mdBtn.setPadding(dp(7), dp(4), dp(7), dp(4));
        LinearLayout.LayoutParams mdbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        mdbLp.leftMargin = dp(5);
        mdBtn.setLayoutParams(mdbLp);
        mdBtn.setOnClickListener(v -> {
            if (inlinePreviewBox != null && inlinePreviewBox.getVisibility() == View.VISIBLE) {
                hideInlinePreview();
            } else {
                String src = termView != null ? termView.extractVisibleText().trim() : "";
                if (src.isEmpty() || (!src.contains("```") && !src.contains("# ") && !src.contains("flowchart") && !src.contains("sequenceDiagram"))) {
                    src = MarkdownRenderer.SAMPLE_MD;
                }
                showInlinePreview("MD · Mermaid", src, "", false);
            }
        });
        topBar.addView(mdBtn);

        Button filesBtn = new Button(this);
        filesBtn.setText("文件");
        filesBtn.setAllCaps(false);
        filesBtn.setTextColor(theme.green);
        filesBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        filesBtn.setBackground(roundBg(COL_BTN, 6));
        filesBtn.setMinWidth(0);
        filesBtn.setMinimumWidth(0);
        filesBtn.setMinHeight(0);
        filesBtn.setMinimumHeight(0);
        filesBtn.setPadding(dp(8), dp(4), dp(8), dp(4));
        LinearLayout.LayoutParams fbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        fbLp.leftMargin = dp(6);
        filesBtn.setLayoutParams(fbLp);
        filesBtn.setOnClickListener(v -> {
            if (sessionHandle == 0 || !"connected".equals(lastStatus)) {
                Toast.makeText(this, "请等待 SSH 连接成功后再打开文件传输", Toast.LENGTH_SHORT).show();
                return;
            }
            if ("local".equals(getIntent().getStringExtra("mode"))) {
                Toast.makeText(this, "仅 SSH 远程会话支持 SFTP 文件传输", Toast.LENGTH_SHORT).show();
                return;
            }
            Intent it = new Intent(this, FileTransferActivity.class);
            it.putExtra("handle", sessionHandle);
            it.putExtra("title", titleText);
            startActivity(it);
        });
        topBar.addView(filesBtn);

        Button themeBtn = new Button(this);
        themeBtn.setText("主题");
        themeBtn.setAllCaps(false);
        themeBtn.setTextColor(theme.accent);
        themeBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        themeBtn.setBackground(roundBg(COL_BTN, 6));
        themeBtn.setMinWidth(0);
        themeBtn.setMinimumWidth(0);
        themeBtn.setMinHeight(0);
        themeBtn.setMinimumHeight(0);
        themeBtn.setPadding(dp(8), dp(4), dp(8), dp(4));
        LinearLayout.LayoutParams tbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        tbLp.leftMargin = dp(8);
        themeBtn.setLayoutParams(tbLp);
        themeBtn.setOnClickListener(v -> showThemePicker());
        topBar.addView(themeBtn);

        Button disconnectBtn = new Button(this);
        disconnectBtn.setText("断开");
        disconnectBtn.setAllCaps(false);
        disconnectBtn.setTextColor(theme.danger);
        disconnectBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        disconnectBtn.setBackground(roundBg(COL_BTN, 6));
        disconnectBtn.setMinWidth(0);
        disconnectBtn.setMinimumWidth(0);
        disconnectBtn.setMinHeight(0);
        disconnectBtn.setMinimumHeight(0);
        disconnectBtn.setPadding(dp(8), dp(4), dp(8), dp(4));
        LinearLayout.LayoutParams dbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        dbLp.leftMargin = dp(6);
        disconnectBtn.setLayoutParams(dbLp);
        disconnectBtn.setOnClickListener(v -> {
            if (sessionHandle != 0) {
                SessionManager.closeAndRemove(sessionHandle);
                sessionHandle = 0;
            }
            finish();
        });
        topBar.addView(disconnectBtn);

        topBarView = topBar;
        root.addView(topBar);

        // Divider
        View div1 = new View(this);
        div1.setBackgroundColor(COL_BORDER);
        div1.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1));
        root.addView(div1);

        // Connection status/error banner with one-tap Reconnect button
        LinearLayout bBox = new LinearLayout(this);
        bBox.setOrientation(LinearLayout.VERTICAL);
        bBox.setGravity(Gravity.CENTER_HORIZONTAL);
        bBox.setBackgroundColor(Color.rgb(0x28, 0x2A, 0x3A));
        bBox.setPadding(dp(16), dp(12), dp(16), dp(12));

        bannerText = new TextView(this);
        bannerText.setText("正在建立连接...");
        bannerText.setTextColor(COL_TEXT);
        bannerText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        bannerText.setGravity(Gravity.CENTER);
        bBox.addView(bannerText);

        reconnectBtn = new Button(this);
        reconnectBtn.setText("重新连接");
        reconnectBtn.setAllCaps(false);
        reconnectBtn.setTextColor(theme.bg);
        reconnectBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        reconnectBtn.setTypeface(Typeface.DEFAULT_BOLD);
        reconnectBtn.setBackground(roundBg(theme.accent, 8));
        reconnectBtn.setPadding(dp(18), dp(7), dp(18), dp(7));
        LinearLayout.LayoutParams rbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rbLp.topMargin = dp(10);
        reconnectBtn.setLayoutParams(rbLp);
        reconnectBtn.setVisibility(View.GONE);
        reconnectBtn.setOnClickListener(v -> startSession());
        bBox.addView(reconnectBtn);

        bannerBox = bBox;
        root.addView(bannerBox);

        // Terminal canvas view
        termView = new TerminalView(this);
        LinearLayout.LayoutParams vLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        termView.setLayoutParams(vLp);
        root.addView(termView);

        // Collapsible in-terminal Markdown / Mermaid / AI preview panel (renders inside terminal, no extra window)
        inlinePreviewBox = new LinearLayout(this);
        inlinePreviewBox.setOrientation(LinearLayout.VERTICAL);
        inlinePreviewBox.setBackgroundColor(theme.bg);
        inlinePreviewBox.setVisibility(View.GONE);
        inlinePreviewBox.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 0.9f));

        View ipTopDiv = new View(this);
        ipTopDiv.setBackgroundColor(theme.accent);
        ipTopDiv.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)));
        inlinePreviewBox.addView(ipTopDiv);

        LinearLayout ipHeader = new LinearLayout(this);
        ipHeader.setOrientation(LinearLayout.HORIZONTAL);
        ipHeader.setGravity(Gravity.CENTER_VERTICAL);
        ipHeader.setBackgroundColor(theme.bar);
        ipHeader.setPadding(dp(10), dp(5), dp(8), dp(5));

        inlinePreviewTitle = new TextView(this);
        inlinePreviewTitle.setText("MD · Mermaid");
        inlinePreviewTitle.setTextColor(theme.accent);
        inlinePreviewTitle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        inlinePreviewTitle.setTypeface(Typeface.DEFAULT_BOLD);
        inlinePreviewTitle.setSingleLine(true);
        inlinePreviewTitle.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        ipHeader.addView(inlinePreviewTitle);

        inlineExpandBtn = MarkdownRenderer.makePill(this, "展开", theme.text, theme.surface);
        LinearLayout.LayoutParams exLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        exLp.rightMargin = dp(5);
        inlineExpandBtn.setLayoutParams(exLp);
        inlineExpandBtn.setOnClickListener(v -> toggleInlinePreviewExpand());
        ipHeader.addView(inlineExpandBtn);

        Button ipEditBtn = MarkdownRenderer.makePill(this, "编辑", theme.accent, theme.surface);
        LinearLayout.LayoutParams eLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        eLp.rightMargin = dp(5);
        ipEditBtn.setLayoutParams(eLp);
        ipEditBtn.setOnClickListener(v -> showInlineEditDialog());
        ipHeader.addView(ipEditBtn);

        Button ipCopyBtn = MarkdownRenderer.makePill(this, "复制", theme.text, theme.surface);
        LinearLayout.LayoutParams cLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cLp.rightMargin = dp(5);
        ipCopyBtn.setLayoutParams(cLp);
        ipCopyBtn.setOnClickListener(v -> MarkdownRenderer.copyText(this, inlineMarkdown, "已复制 Markdown 原文"));
        ipHeader.addView(ipCopyBtn);

        Button ipCloseBtn = MarkdownRenderer.makePill(this, "×", theme.danger, theme.surface);
        ipCloseBtn.setOnClickListener(v -> hideInlinePreview());
        ipHeader.addView(ipCloseBtn);
        inlinePreviewBox.addView(ipHeader);

        ScrollView ipScroll = new ScrollView(this);
        ipScroll.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        inlinePreviewContent = new LinearLayout(this);
        inlinePreviewContent.setOrientation(LinearLayout.VERTICAL);
        inlinePreviewContent.setPadding(dp(12), dp(10), dp(12), dp(14));
        ipScroll.addView(inlinePreviewContent);
        inlinePreviewBox.addView(ipScroll);

        // Optional AI proposed command bar inside inline preview
        inlineCmdBar = new LinearLayout(this);
        inlineCmdBar.setOrientation(LinearLayout.HORIZONTAL);
        inlineCmdBar.setGravity(Gravity.CENTER_VERTICAL);
        inlineCmdBar.setBackgroundColor(theme.bar);
        inlineCmdBar.setPadding(dp(10), dp(6), dp(8), dp(6));
        inlineCmdBar.setVisibility(View.GONE);

        LinearLayout cmdCol = new LinearLayout(this);
        cmdCol.setOrientation(LinearLayout.VERTICAL);
        cmdCol.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        inlineCmdLabel = new TextView(this);
        inlineCmdLabel.setText("AI 命令");
        inlineCmdLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        inlineCmdLabel.setTypeface(Typeface.DEFAULT_BOLD);
        cmdCol.addView(inlineCmdLabel);
        inlineCmdText = new TextView(this);
        inlineCmdText.setTextColor(theme.text);
        inlineCmdText.setTypeface(Typeface.MONOSPACE);
        inlineCmdText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        inlineCmdText.setSingleLine(true);
        cmdCol.addView(inlineCmdText);
        inlineCmdBar.addView(cmdCol);

        inlineCmdRunBtn = MarkdownRenderer.makePill(this, "执行", theme.bg, theme.accent);
        inlineCmdRunBtn.setTypeface(Typeface.DEFAULT_BOLD);
        inlineCmdRunBtn.setOnClickListener(v -> {
            if (!inlineProposedCmd.isEmpty()) {
                sendRaw((inlineProposedCmd + "\n").getBytes(StandardCharsets.UTF_8));
                Toast.makeText(this, "已发送到终端执行", Toast.LENGTH_SHORT).show();
            }
        });
        inlineCmdBar.addView(inlineCmdRunBtn);
        inlinePreviewBox.addView(inlineCmdBar);

        root.addView(inlinePreviewBox);

        // Divider
        View div2 = new View(this);
        div2.setBackgroundColor(COL_BORDER);
        div2.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1));
        root.addView(div2);

        // Bottom horizontally scrollable virtual key toolbar
        HorizontalScrollView hScroll = new HorizontalScrollView(this);
        hScroll.setHorizontalScrollBarEnabled(false);
        hScroll.setBackgroundColor(COL_BAR);
        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setOrientation(LinearLayout.HORIZONTAL);
        toolbar.setPadding(dp(4), dp(5), dp(4), dp(5));

        toolbar.addView(makeKeyBtn("ESC", () -> sendRaw(new byte[]{0x1b})));
        toolbar.addView(makeKeyBtn("TAB", () -> sendRaw(new byte[]{'\t'})));
        ctrlBtn = makeKeyBtn("CTRL", () -> {
            ctrlSticky = !ctrlSticky;
            updateModifierUi();
        });
        toolbar.addView(ctrlBtn);
        altBtn = makeKeyBtn("ALT", () -> {
            altSticky = !altSticky;
            updateModifierUi();
        });
        toolbar.addView(altBtn);
        toolbar.addView(makeKeyBtn("模板", this::showTemplatesDialog));
        toolbar.addView(makeKeyBtn("复制", this::showCopyDialog));
        toolbar.addView(makeKeyBtn("粘贴", this::pasteFromClipboard));
        toolbar.addView(makeKeyBtn("⌨", this::toggleKeyboard));
        toolbar.addView(makeRepeatKeyBtn("←", () -> sendRaw("\u001b[D".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeRepeatKeyBtn("↓", () -> sendRaw("\u001b[B".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeRepeatKeyBtn("↑", () -> sendRaw("\u001b[A".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeRepeatKeyBtn("→", () -> sendRaw("\u001b[C".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeKeyBtn("HOME", () -> sendRaw("\u001b[H".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeKeyBtn("END", () -> sendRaw("\u001b[F".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeKeyBtn("PGUP", () -> sendRaw("\u001b[5~".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeKeyBtn("PGDN", () -> sendRaw("\u001b[6~".getBytes(StandardCharsets.UTF_8))));
        toolbar.addView(makeKeyBtn("^C", () -> sendRaw(new byte[]{0x03})));
        toolbar.addView(makeKeyBtn("^D", () -> sendRaw(new byte[]{0x04})));
        toolbar.addView(makeKeyBtn("^Z", () -> sendRaw(new byte[]{0x1A})));
        toolbar.addView(makeKeyBtn("^L", () -> sendRaw(new byte[]{0x0C})));
        toolbar.addView(makeKeyBtn("^R", () -> sendRaw(new byte[]{0x12})));
        for (String sym : new String[]{"|", "/", "-", "~", "$", "&", "*", ":", ";", "\\", "\"", "'"}) {
            final String s = sym;
            toolbar.addView(makeKeyBtn(s, () -> sendText(s)));
        }

        hScroll.addView(toolbar);
        toolbarScrollView = hScroll;
        root.addView(hScroll);

        // Full English built-in keyboard with embedded common SSH commands
        builtInKb = new BuiltInKeyboard(this, theme, new BuiltInKeyboard.Listener() {
            @Override
            public void onSendBytes(byte[] bytes) {
                sendRaw(bytes);
            }

            @Override
            public void onSendText(String text) {
                sendText(text);
            }

            @Override
            public void onSwitchToSystemIme() {
                builtInKbVisible = false;
                builtInKb.setVisibility(View.GONE);
                showSystemKeyboard();
            }

            @Override
            public void onHideKeyboard() {
                builtInKbVisible = false;
                builtInKb.setVisibility(View.GONE);
            }

            @Override
            public boolean isCtrlSticky() {
                return ctrlSticky;
            }

            @Override
            public boolean isAltSticky() {
                return altSticky;
            }

            @Override
            public void onToggleCtrl() {
                ctrlSticky = !ctrlSticky;
                updateModifierUi();
            }

            @Override
            public void onToggleAlt() {
                altSticky = !altSticky;
                updateModifierUi();
            }
        });
        root.addView(builtInKb);
        applyThemeToChrome();

        // Android 15 (API 35) 默认 edge-to-edge，adjustResize 不再自动缩小窗口；
        // 显式监听 IME + 系统栏 WindowInsets，保证软键盘弹出时终端区与虚拟按键栏始终位于键盘上方。
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                Insets ime = insets.getInsets(WindowInsets.Type.ime());
                int bottom = Math.max(bars.bottom, ime.bottom);
                v.setPadding(bars.left, bars.top, bars.right, bottom);
            } else {
                v.setPadding(
                        insets.getSystemWindowInsetLeft(),
                        insets.getSystemWindowInsetTop(),
                        insets.getSystemWindowInsetRight(),
                        insets.getSystemWindowInsetBottom());
            }
            return insets;
        });
        root.requestApplyInsets();
        return root;
    }

    private Button makeRepeatKeyBtn(String label, Runnable action) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(COL_TEXT);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setBackground(roundBg(COL_BTN, 6));
        b.setMinWidth(dp(44));
        b.setMinimumWidth(dp(44));
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(10), dp(10), dp(10), dp(10));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = dp(2);
        lp.rightMargin = dp(2);
        b.setLayoutParams(lp);
        final Runnable[] repeater = new Runnable[1];
        repeater[0] = () -> {
            action.run();
            handler.postDelayed(repeater[0], 55);
        };
        b.setOnTouchListener((v, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                b.setAlpha(0.65f);
                action.run();
                handler.removeCallbacks(repeater[0]);
                handler.postDelayed(repeater[0], 380);
                return true;
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                b.setAlpha(1.0f);
                handler.removeCallbacks(repeater[0]);
                return true;
            }
            return true;
        });
        return b;
    }

    private Button makeKeyBtn(String label, Runnable action) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(COL_TEXT);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setBackground(roundBg(COL_BTN, 6));
        b.setMinWidth(dp(44));
        b.setMinimumWidth(dp(44));
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(10), dp(10), dp(10), dp(10));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = dp(2);
        lp.rightMargin = dp(2);
        b.setLayoutParams(lp);
        b.setOnClickListener(v -> action.run());
        return b;
    }

    private void applyThemeToChrome() {
        if (theme == null) return;
        if (topBarView != null) topBarView.setBackgroundColor(theme.bar);
        if (toolbarScrollView != null) toolbarScrollView.setBackgroundColor(theme.bar);
        if (builtInKb != null) builtInKb.applyTheme(theme);
        if (termView != null) termView.invalidate();
    }

    private void showAiPromptDialog() {
        SharedPreferences p = AiConfigActivity.prefs(this);
        String prov = p.getString(AiConfigActivity.KEY_PROVIDER, "openai");
        String url = p.getString(AiConfigActivity.KEY_BASE_URL, "");
        String model = p.getString(AiConfigActivity.KEY_MODEL, "");
        String key = p.getString(AiConfigActivity.KEY_API_KEY, "");
        int ctxLines = p.getInt(AiConfigActivity.KEY_CTX_LINES, 50);
        int tempX100 = Math.round(p.getFloat(AiConfigActivity.KEY_TEMP, 0.2f) * 100f);
        int maxTok = p.getInt(AiConfigActivity.KEY_MAX_TOKENS, 2048);
        String sys = p.getString(AiConfigActivity.KEY_SYS_PROMPT, "");

        EditText et = new EditText(this);
        et.setHint("输入问题（自动附带终端上下文），例如：分析刚才的报错");
        et.setHintTextColor(theme.subtext);
        et.setTextColor(theme.text);
        et.setBackground(roundBg(theme.card, 8));
        et.setPadding(dp(12), dp(10), dp(12), dp(10));
        et.setMinLines(2);

        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("AI 助手（" + prov + "）")
                .setView(et)
                .setPositiveButton("发送分析", (d, w) -> {
                    String q = et.getText().toString().trim();
                    if (q.isEmpty()) return;
                    String ctx = ctxLines > 0 && termView != null ? termView.extractVisibleText() : "";
                    String composed = ctx.isEmpty() ? q : ("Recent terminal output:\n```\n" + ctx + "\n```\n\nUser request:\n" + q);
                    Toast.makeText(this, "AI 正在分析...", Toast.LENGTH_SHORT).show();
                    new Thread(() -> {
                        String raw = NativeBridge.askAi(prov, url, model, key, tempX100, maxTok, sys, composed, "Linux bash / sh");
                        runOnUiThread(() -> {
                            try {
                                JSONObject obj = new JSONObject(raw);
                                if (obj.optBoolean("ok", false)) {
                                    String cmd = obj.optString("proposedCmd", "");
                                    if ("null".equals(cmd)) cmd = "";
                                    showInlinePreview(
                                            "AI · 分析",
                                            obj.optString("markdown", ""),
                                            cmd,
                                            obj.optBoolean("isDangerous", false));
                                } else {
                                    showInlinePreview(
                                            "AI · 错误",
                                            "# AI 请求失败\n\n> " + obj.optString("error", "未知错误")
                                                    + "\n\n请在主界面点击 **AI** 按钮配置接口地址与 API Key。",
                                            "",
                                            false);
                                }
                            } catch (Exception e) {
                                Toast.makeText(this, "AI 响应解析失败: " + e.getMessage(), Toast.LENGTH_LONG).show();
                            }
                        });
                    }).start();
                })
                .setNeutralButton("AI 设置", (d, w) -> startActivity(new Intent(this, AiConfigActivity.class)))
                .setNegativeButton("取消", null)
                .show();
    }

    private void showThemePicker() {
        String[] names = new String[Themes.ALL.length];
        for (int i = 0; i < Themes.ALL.length; i++) {
            names[i] = Themes.ALL[i].name;
        }
        int checked = Themes.currentIndex(this);
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("选择终端主题（" + Themes.ALL.length + " 套）")
                .setSingleChoiceItems(names, checked, (dialog, which) -> {
                    theme = Themes.ALL[which];
                    Themes.save(this, theme.id);
                    applyThemeToChrome();
                    dialog.dismiss();
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void updateModifierUi() {
        ctrlBtn.setBackground(roundBg(ctrlSticky ? theme.accent : COL_BTN, 6));
        ctrlBtn.setTextColor(ctrlSticky ? theme.bg : COL_TEXT);
        altBtn.setBackground(roundBg(altSticky ? theme.accent : COL_BTN, 6));
        altBtn.setTextColor(altSticky ? theme.bg : COL_TEXT);
        if (builtInKb != null) builtInKb.refreshModifiers();
    }

    private void showSessionSwitcher() {
        java.util.List<SessionManager.ActiveSession> active = SessionManager.list();
        if (active.isEmpty()) return;
        String[] labels = new String[active.size()];
        for (int i = 0; i < active.size(); i++) {
            SessionManager.ActiveSession s = active.get(i);
            labels[i] = (s.handle == sessionHandle ? "● " : "   ") + s.title;
        }
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("切换运行中的会话（" + active.size() + "）")
                .setItems(labels, (d, which) -> {
                    SessionManager.ActiveSession s = active.get(which);
                    if (s.handle == sessionHandle) return;
                    sessionHandle = s.handle;
                    currentTitle = s.title;
                    if (titleView != null) titleView.setText(currentTitle + " ▾");
                    lastStatus = "";
                    int cols = Math.max(24, termView.computeCols());
                    int rows = Math.max(10, termView.computeRows());
                    NativeBridge.resize(sessionHandle, cols, rows);
                })
                .setNegativeButton("关闭", null)
                .show();
    }

    private void showInlinePreview(String title, String md, String proposedCmd, boolean isDangerous) {
        if (inlinePreviewBox == null) return;
        inlineMarkdown = md == null ? "" : md;
        inlineProposedCmd = proposedCmd == null ? "" : proposedCmd.trim();
        inlinePreviewTitle.setText(title);
        MarkdownRenderer.renderInto(this, inlinePreviewContent, inlineMarkdown, theme);
        if (!inlineProposedCmd.isEmpty()) {
            inlineCmdBar.setVisibility(View.VISIBLE);
            inlineCmdLabel.setText(isDangerous ? "⚠ 高危建议命令" : "AI 建议命令");
            inlineCmdLabel.setTextColor(isDangerous ? theme.danger : theme.accent);
            inlineCmdText.setText(inlineProposedCmd);
            inlineCmdRunBtn.setBackground(MarkdownRenderer.roundBg(
                    this, isDangerous ? theme.danger : theme.accent, 6, 0, 0));
        } else {
            inlineCmdBar.setVisibility(View.GONE);
        }
        inlinePreviewExpanded = false;
        inlineExpandBtn.setText("展开");
        termView.setVisibility(View.VISIBLE);
        termView.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f));
        inlinePreviewBox.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 0.95f));
        inlinePreviewBox.setVisibility(View.VISIBLE);
        termView.post(() -> termView.syncRemoteSize());
    }

    private void toggleInlinePreviewExpand() {
        if (inlinePreviewBox == null) return;
        inlinePreviewExpanded = !inlinePreviewExpanded;
        if (inlinePreviewExpanded) {
            termView.setVisibility(View.GONE);
            inlinePreviewBox.setLayoutParams(new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f));
            inlineExpandBtn.setText("分屏");
        } else {
            termView.setVisibility(View.VISIBLE);
            termView.setLayoutParams(new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f));
            inlinePreviewBox.setLayoutParams(new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 0.95f));
            inlineExpandBtn.setText("展开");
            termView.post(() -> termView.syncRemoteSize());
        }
    }

    private void hideInlinePreview() {
        if (inlinePreviewBox == null) return;
        inlinePreviewBox.setVisibility(View.GONE);
        inlinePreviewExpanded = false;
        termView.setVisibility(View.VISIBLE);
        termView.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f));
        termView.post(() -> termView.syncRemoteSize());
    }

    private void showInlineEditDialog() {
        EditText et = new EditText(this);
        et.setText(inlineMarkdown);
        et.setTextColor(theme.text);
        et.setHintTextColor(theme.subtext);
        et.setHint("粘贴 Markdown 或 Mermaid 内容...");
        et.setTypeface(Typeface.MONOSPACE);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        et.setMinLines(8);
        et.setMaxLines(16);
        et.setGravity(Gravity.TOP | Gravity.START);
        et.setPadding(dp(12), dp(12), dp(12), dp(12));
        et.setBackgroundColor(theme.card);

        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("终端内编辑 Markdown / Mermaid")
                .setView(et)
                .setPositiveButton("渲染预览", (d, w) -> showInlinePreview(
                        inlinePreviewTitle.getText().toString(),
                        et.getText().toString(),
                        inlineProposedCmd,
                        false))
                .setNegativeButton("取消", null)
                .show();
    }

    private void showTerminalLongPressMenu() {
        String[] actions = new String[]{"选择文字复制", "复制全部可见内容", "粘贴剪贴板", "预览 Markdown / Mermaid"};
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("终端操作")
                .setItems(actions, (d, which) -> {
                    if (which == 0) {
                        showCopyDialog();
                    } else if (which == 1) {
                        String text = termView != null ? termView.extractVisibleText() : "";
                        if (text.trim().isEmpty()) {
                            Toast.makeText(this, "当前屏幕无内容可复制", Toast.LENGTH_SHORT).show();
                        } else {
                            copyToClipboard(text, "已复制全部可见内容");
                        }
                    } else if (which == 2) {
                        pasteFromClipboard();
                    } else {
                        String text = termView != null ? termView.extractVisibleText().trim() : "";
                        if (text.isEmpty()) {
                            text = MarkdownRenderer.SAMPLE_MD;
                        }
                        showInlinePreview("MD · Mermaid", text, "", false);
                    }
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void showCopyDialog() {
        String text = termView != null ? termView.extractVisibleText() : "";
        if (text.trim().isEmpty()) {
            Toast.makeText(this, "当前屏幕无内容可复制", Toast.LENGTH_SHORT).show();
            return;
        }
        // 使用只读 EditText（而非 ScrollView+TextView），在 MIUI/HyperOS/ColorOS/Samsung 等
        // 全机型上均可稳定弹出原生选择手柄与拖拽选区。
        EditText et = new EditText(this);
        et.setText(text);
        et.setTextColor(theme.text);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        et.setTypeface(Typeface.MONOSPACE);
        et.setBackgroundColor(theme.bg);
        et.setPadding(dp(12), dp(12), dp(12), dp(12));
        et.setKeyListener(null);
        et.setTextIsSelectable(true);
        et.setShowSoftInputOnFocus(false);
        et.setHorizontallyScrolling(false);
        et.setGravity(Gravity.TOP | Gravity.START);
        et.setMaxLines(20);
        et.setVerticalScrollBarEnabled(true);

        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("选择复制终端内容")
                .setView(et)
                .setNeutralButton("复制选中", (d, w) -> {
                    int s = et.getSelectionStart();
                    int e = et.getSelectionEnd();
                    if (s >= 0 && e > s) {
                        String sel = et.getText().subSequence(s, e).toString();
                        copyToClipboard(sel, "已复制选中内容");
                    } else {
                        copyToClipboard(text, "未选区，已复制全部可见内容");
                    }
                })
                .setPositiveButton("复制全部", (d, w) -> copyToClipboard(text, "已复制全部可见内容"))
                .setNegativeButton("关闭", null)
                .show();
    }

    private void copyToClipboard(String content, String toastMsg) {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("tether-terminal", content));
            Toast.makeText(this, toastMsg, Toast.LENGTH_SHORT).show();
        }
    }

    private void pasteFromClipboard() {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm == null || !cm.hasPrimaryClip()) {
            Toast.makeText(this, "剪贴板为空", Toast.LENGTH_SHORT).show();
            return;
        }
        ClipData clip = cm.getPrimaryClip();
        if (clip != null && clip.getItemCount() > 0) {
            CharSequence txt = clip.getItemAt(0).coerceToText(this);
            if (txt != null && txt.length() > 0) {
                sendRaw(txt.toString().getBytes(StandardCharsets.UTF_8));
            }
        }
    }

    private JSONArray loadCustomTemplates() {
        SharedPreferences sp = getSharedPreferences(PREFS_TPL, MODE_PRIVATE);
        try {
            return new JSONArray(sp.getString(KEY_CUSTOM_TPL, "[]"));
        } catch (Exception e) {
            return new JSONArray();
        }
    }

    private void saveCustomTemplates(JSONArray arr) {
        SharedPreferences sp = getSharedPreferences(PREFS_TPL, MODE_PRIVATE);
        sp.edit().putString(KEY_CUSTOM_TPL, arr.toString()).apply();
    }

    private void showTemplatesDialog() {
        ScrollView sv = new ScrollView(this);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(14), dp(10), dp(14), dp(10));
        box.setBackgroundColor(MainActivity.COL_CARD);
        sv.addView(box);

        AlertDialog[] holder = new AlertDialog[1];

        // Custom templates section
        JSONArray custom = loadCustomTemplates();
        if (custom.length() > 0) {
            TextView ch = new TextView(this);
            ch.setText("自定义模板");
            ch.setTextColor(COL_ACCENT);
            ch.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
            ch.setTypeface(Typeface.DEFAULT_BOLD);
            ch.setPadding(0, dp(4), 0, dp(4));
            box.addView(ch);
            for (int i = 0; i < custom.length(); i++) {
                final int idx = i;
                JSONObject o = custom.optJSONObject(i);
                if (o == null) continue;
                String title = o.optString("title", "模板");
                String cmd = o.optString("cmd", "");
                box.addView(buildTemplateRow(title, cmd, holder, () -> {
                    JSONArray next = new JSONArray();
                    for (int j = 0; j < custom.length(); j++) {
                        if (j != idx) next.put(custom.opt(j));
                    }
                    saveCustomTemplates(next);
                    if (holder[0] != null) holder[0].dismiss();
                    showTemplatesDialog();
                }));
            }
        }

        // Built-in grouped templates
        String lastCat = "";
        for (String[] tpl : BUILTIN_TEMPLATES) {
            String cat = tpl[0];
            String title = tpl[1];
            String cmd = tpl[2];
            if (!cat.equals(lastCat)) {
                lastCat = cat;
                TextView catTv = new TextView(this);
                catTv.setText(cat);
                catTv.setTextColor(COL_SUBTEXT);
                catTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
                catTv.setTypeface(Typeface.DEFAULT_BOLD);
                catTv.setPadding(0, dp(10), 0, dp(4));
                box.addView(catTv);
            }
            box.addView(buildTemplateRow(title, cmd, holder, null));
        }

        AlertDialog dialog = new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("快捷命令模板")
                .setView(sv)
                .setNeutralButton("+ 新增模板", (d, w) -> showAddTemplateDialog())
                .setNegativeButton("关闭", null)
                .create();
        holder[0] = dialog;
        dialog.show();
    }

    private View buildTemplateRow(String title, String cmd, AlertDialog[] holder, Runnable onDelete) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setBackground(roundBg(COL_BTN, 8));
        row.setPadding(dp(10), dp(8), dp(10), dp(8));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(6);
        row.setLayoutParams(lp);

        TextView t = new TextView(this);
        t.setText(title);
        t.setTextColor(COL_TEXT);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        row.addView(t);

        TextView c = new TextView(this);
        c.setText(cmd);
        c.setTextColor(COL_SUBTEXT);
        c.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        c.setTypeface(Typeface.MONOSPACE);
        row.addView(c);

        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        actions.setGravity(Gravity.END);
        LinearLayout.LayoutParams aLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        aLp.topMargin = dp(6);
        actions.setLayoutParams(aLp);

        if (onDelete != null) {
            Button del = makeMiniActionBtn("删除", COL_DANGER, onDelete);
            actions.addView(del);
        }
        actions.addView(makeMiniActionBtn("仅填入", COL_TEXT, () -> {
            sendRaw(cmd.getBytes(StandardCharsets.UTF_8));
            if (holder[0] != null) holder[0].dismiss();
        }));
        actions.addView(makeMiniActionBtn("执行", COL_GREEN, () -> {
            sendRaw((cmd + "\r").getBytes(StandardCharsets.UTF_8));
            if (holder[0] != null) holder[0].dismiss();
        }));

        row.addView(actions);
        return row;
    }

    private Button makeMiniActionBtn(String label, int textColor, Runnable onClick) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(textColor);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        b.setBackground(roundBg(COL_BAR, 6));
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(10), dp(4), dp(10), dp(4));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = dp(6);
        b.setLayoutParams(lp);
        b.setOnClickListener(v -> onClick.run());
        return b;
    }

    private void showAddTemplateDialog() {
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setPadding(dp(18), dp(12), dp(18), dp(4));

        EditText titleEt = new EditText(this);
        titleEt.setHint("模板名称（如 重启 Nginx）");
        titleEt.setSingleLine(true);
        form.addView(titleEt);

        EditText cmdEt = new EditText(this);
        cmdEt.setHint("命令内容（如 sudo systemctl restart nginx）");
        cmdEt.setSingleLine(true);
        cmdEt.setTypeface(Typeface.MONOSPACE);
        form.addView(cmdEt);

        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("新增命令模板")
                .setView(form)
                .setNegativeButton("取消", null)
                .setPositiveButton("保存", (d, w) -> {
                    String title = titleEt.getText().toString().trim();
                    String cmd = cmdEt.getText().toString().trim();
                    if (cmd.isEmpty()) {
                        Toast.makeText(this, "命令不能为空", Toast.LENGTH_SHORT).show();
                        return;
                    }
                    if (title.isEmpty()) title = cmd;
                    try {
                        JSONArray arr = loadCustomTemplates();
                        JSONObject o = new JSONObject();
                        o.put("title", title);
                        o.put("cmd", cmd);
                        arr.put(o);
                        saveCustomTemplates(arr);
                        Toast.makeText(this, "已保存模板", Toast.LENGTH_SHORT).show();
                    } catch (Exception e) {
                        Toast.makeText(this, "保存失败", Toast.LENGTH_SHORT).show();
                    }
                })
                .show();
    }

    private void updateStatusUi(String st) {
        if ("connecting".equals(st)) {
            statusText.setText("连接中...");
            statusText.setTextColor(theme.accent);
            bannerBox.setVisibility(View.VISIBLE);
            bannerText.setText("正在建立 SSH 连接...");
            bannerText.setTextColor(COL_TEXT);
            reconnectBtn.setVisibility(View.GONE);
        } else if ("connected".equals(st)) {
            statusText.setText("已连接");
            statusText.setTextColor(theme.green);
            bannerBox.setVisibility(View.GONE);
            reconnectBtn.setVisibility(View.GONE);
            termView.requestFocus();
            showKeyboard();
        } else if ("closed".equals(st)) {
            statusText.setText("已断开");
            statusText.setTextColor(COL_SUBTEXT);
            bannerBox.setVisibility(View.VISIBLE);
            bannerText.setText("连接已断开");
            bannerText.setTextColor(COL_SUBTEXT);
            reconnectBtn.setVisibility(View.VISIBLE);
        } else if (st.startsWith("error:")) {
            String err = st.substring(6);
            statusText.setText("连接失败");
            statusText.setTextColor(theme.danger);
            bannerBox.setVisibility(View.VISIBLE);
            bannerText.setText("连接失败：" + err);
            bannerText.setTextColor(theme.danger);
            reconnectBtn.setVisibility(View.VISIBLE);
        }
    }

    private void sendRaw(byte[] bytes) {
        if (sessionHandle != 0 && bytes != null && bytes.length > 0) {
            NativeBridge.sendBytes(sessionHandle, bytes);
        }
    }

    private void sendText(String s) {
        if (s == null || s.isEmpty()) return;
        boolean useCtrl = ctrlSticky;
        boolean useAlt = altSticky;
        if (useCtrl || useAlt) {
            ctrlSticky = false;
            altSticky = false;
            updateModifierUi();
        }
        byte[] payload = s.getBytes(StandardCharsets.UTF_8);
        if (useCtrl && s.length() == 1) {
            char c = s.charAt(0);
            if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')) {
                payload = new byte[]{(byte) ((Character.toLowerCase(c) - 'a') + 1)};
            } else if (c == ' ') {
                payload = new byte[]{0};
            }
        }
        if (useAlt) {
            byte[] withEsc = new byte[payload.length + 1];
            withEsc[0] = 0x1b;
            System.arraycopy(payload, 0, withEsc, 1, payload.length);
            sendRaw(withEsc);
        } else {
            sendRaw(payload);
        }
    }

    private void showKeyboard() {
        if (builtInKb != null) {
            builtInKbVisible = true;
            builtInKb.setVisibility(View.VISIBLE);
            hideSystemKeyboard();
        } else {
            showSystemKeyboard();
        }
    }

    private void showSystemKeyboard() {
        termView.requestFocus();
        InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.showSoftInput(termView, InputMethodManager.SHOW_IMPLICIT);
        }
    }

    private void hideSystemKeyboard() {
        InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(termView.getWindowToken(), 0);
        }
    }

    private void toggleKeyboard() {
        if (builtInKb != null) {
            if (builtInKbVisible) {
                builtInKbVisible = false;
                builtInKb.setVisibility(View.GONE);
                hideSystemKeyboard();
            } else {
                builtInKbVisible = true;
                builtInKb.setVisibility(View.VISIBLE);
                hideSystemKeyboard();
            }
        } else {
            showSystemKeyboard();
        }
    }

    private class TerminalView extends View {
        private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint bgPaint = new Paint();
        private float fontSp;
        private float cellW;
        private float cellH;
        private float baselineOffset;
        private byte[] snapshot;
        private int lastCols = 0;
        private int lastRows = 0;
        private float lastTouchY = 0;
        private float downTouchX = 0;
        private float downTouchY = 0;
        private float dragAccumY = 0;
        private boolean moved = false;
        private boolean scaling = false;
        private boolean longPressTriggered = false;
        private final ScaleGestureDetector scaleDetector;
        private final Runnable longPressTask = () -> {
            if (!moved && !scaling && sessionHandle != 0) {
                longPressTriggered = true;
                showTerminalLongPressMenu();
            }
        };

        TerminalView(Context ctx) {
            super(ctx);
            setFocusable(true);
            setFocusableInTouchMode(true);
            SharedPreferences sp = ctx.getSharedPreferences(PREFS_TPL, MODE_PRIVATE);
            fontSp = sp.getFloat(KEY_FONT_SP, 13.5f);
            textPaint.setTypeface(Typeface.MONOSPACE);
            applyFontSize(fontSp, false);

            scaleDetector = new ScaleGestureDetector(ctx, new ScaleGestureDetector.SimpleOnScaleGestureListener() {
                @Override
                public boolean onScaleBegin(ScaleGestureDetector detector) {
                    scaling = true;
                    return true;
                }

                @Override
                public boolean onScale(ScaleGestureDetector detector) {
                    float next = Math.max(9.0f, Math.min(24.0f, fontSp * detector.getScaleFactor()));
                    if (Math.abs(next - fontSp) >= 0.15f) {
                        // 缩放过程中仅本地实时预览字号，避免连续触发 SIGWINCH 导致 bash 重复重绘提示符
                        applyFontSize(next, false);
                    }
                    return true;
                }

                @Override
                public void onScaleEnd(ScaleGestureDetector detector) {
                    scaling = false;
                    ctx.getSharedPreferences(PREFS_TPL, MODE_PRIVATE)
                            .edit()
                            .putFloat(KEY_FONT_SP, fontSp)
                            .apply();
                    // 双指松开后仅同步一次远程 PTY 行列尺寸
                    syncRemoteSize();
                }
            });
        }

        private void syncRemoteSize() {
            if (sessionHandle == 0) return;
            int cols = Math.max(16, computeCols());
            int rows = Math.max(4, computeRows());
            if (cols != lastCols || rows != lastRows) {
                lastCols = cols;
                lastRows = rows;
                NativeBridge.resize(sessionHandle, cols, rows);
            }
        }

        private void applyFontSize(float sp, boolean syncResize) {
            fontSp = sp;
            textPaint.setTextSize(TypedValue.applyDimension(
                    TypedValue.COMPLEX_UNIT_SP, fontSp, getResources().getDisplayMetrics()));
            Paint.FontMetrics fm = textPaint.getFontMetrics();
            cellW = textPaint.measureText("M");
            cellH = (float) Math.ceil(fm.descent - fm.ascent + fm.leading);
            baselineOffset = -fm.ascent;
            if (syncResize) {
                syncRemoteSize();
            }
            invalidate();
        }

        String extractVisibleText() {
            byte[] data = snapshot;
            if (data == null || data.length < 20) return "";
            ByteBuffer buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN);
            int rows = buf.getInt();
            int cols = buf.getInt();
            buf.getInt(); // cx
            buf.getInt(); // cy
            buf.getInt(); // flags
            if (data.length < 20 + rows * cols * 12) return "";

            StringBuilder all = new StringBuilder();
            StringBuilder line = new StringBuilder();
            for (int r = 0; r < rows; r++) {
                line.setLength(0);
                for (int c = 0; c < cols; c++) {
                    int cp = buf.getInt();
                    int fgPacked = buf.getInt();
                    buf.getInt(); // bg
                    int cellFlags = (fgPacked >>> 24) & 0xFF;
                    if ((cellFlags & (1 << 5)) != 0) continue; // placeholder
                    char ch = (cp > 0 && cp <= 0xFFFF) ? (char) cp : ' ';
                    line.append(ch);
                }
                int end = line.length();
                while (end > 0 && line.charAt(end - 1) == ' ') end--;
                all.append(line, 0, end);
                if (r < rows - 1) all.append('\n');
            }
            int totalEnd = all.length();
            while (totalEnd > 0 && all.charAt(totalEnd - 1) == '\n') totalEnd--;
            return all.substring(0, totalEnd);
        }

        int computeCols() {
            int w = getWidth();
            if (w <= 0 || cellW <= 0) return 40;
            return (int) Math.floor((w - dp(6)) / cellW);
        }

        int computeRows() {
            int h = getHeight();
            if (h <= 0 || cellH <= 0) return 24;
            return (int) Math.floor((h - dp(4)) / cellH);
        }

        void updateSnapshot(byte[] data) {
            this.snapshot = data;
            invalidate();
        }

        @Override
        protected void onSizeChanged(int w, int h, int oldw, int oldh) {
            super.onSizeChanged(w, h, oldw, oldh);
            int cols = Math.max(16, computeCols());
            int rows = Math.max(4, computeRows());
            if (sessionHandle != 0 && (cols != lastCols || rows != lastRows)) {
                lastCols = cols;
                lastRows = rows;
                NativeBridge.resize(sessionHandle, cols, rows);
                // 键盘弹出导致高度变小时，自动拉回底部避免当前提示符被遮挡
                NativeBridge.scroll(sessionHandle, -10000);
            }
            invalidate();
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int themeBg = theme != null ? theme.bg : COL_BG;
            int themeFg = theme != null ? theme.text : COL_TEXT;
            int themeAccent = theme != null ? theme.accent : COL_ACCENT;
            int coreDefaultBg = COL_BG & 0x00FFFFFF;
            int coreDefaultFg = COL_TEXT & 0x00FFFFFF;
            int themeBgRgb = themeBg & 0x00FFFFFF;
            int themeFgRgb = themeFg & 0x00FFFFFF;

            canvas.drawColor(themeBg);
            byte[] data = snapshot;
            if (data == null || data.length < 20) return;

            ByteBuffer buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN);
            int rows = buf.getInt();
            int cols = buf.getInt();
            int cx = buf.getInt();
            int cy = buf.getInt();
            int flags = buf.getInt();
            boolean cursorVis = (flags & 1) != 0;

            if (data.length < 20 + rows * cols * 12) return;

            float padX = dp(3);
            float padY = dp(2);
            StringBuilder sb = new StringBuilder(cols);

            for (int r = 0; r < rows; r++) {
                float yTop = padY + r * cellH;
                float yBase = yTop + baselineOffset;
                int runStart = 0;
                int runFg = 0;
                int runBg = 0;
                boolean runBold = false;
                sb.setLength(0);

                for (int c = 0; c < cols; c++) {
                    int cp = buf.getInt();
                    int fgPacked = buf.getInt();
                    int bg = buf.getInt() & 0x00FFFFFF;
                    int cellFlags = (fgPacked >>> 24) & 0xFF;
                    int fg = fgPacked & 0x00FFFFFF;
                    // Map core default fg/bg to active Android theme palette
                    if (bg == coreDefaultBg) bg = themeBgRgb;
                    if (fg == coreDefaultFg) fg = themeFgRgb;
                    boolean bold = (cellFlags & 1) != 0;
                    boolean isPlaceholder = (cellFlags & (1 << 5)) != 0;

                    if (isPlaceholder) {
                        continue;
                    }
                    char ch = (cp > 0 && cp <= 0xFFFF) ? (char) cp : ' ';
                    if (sb.length() == 0) {
                        runStart = c;
                        runFg = fg;
                        runBg = bg;
                        runBold = bold;
                        sb.append(ch);
                    } else if (fg == runFg && bg == runBg && bold == runBold) {
                        sb.append(ch);
                    } else {
                        drawRun(canvas, padX + runStart * cellW, yTop, yBase, c - runStart, sb, runFg, runBg, themeBgRgb, runBold);
                        runStart = c;
                        runFg = fg;
                        runBg = bg;
                        runBold = bold;
                        sb.setLength(0);
                        sb.append(ch);
                    }
                }
                if (sb.length() > 0) {
                    drawRun(canvas, padX + runStart * cellW, yTop, yBase, cols - runStart, sb, runFg, runBg, themeBgRgb, runBold);
                }
            }

            if (cursorVis && cy >= 0 && cy < rows && cx >= 0 && cx < cols) {
                float x = padX + cx * cellW;
                float y = padY + cy * cellH;
                bgPaint.setColor((0xB0 << 24) | (themeAccent & 0x00FFFFFF));
                canvas.drawRect(x, y, x + cellW, y + cellH, bgPaint);
            }
        }

        private void drawRun(Canvas canvas, float x, float yTop, float yBase, int cellCount,
                             StringBuilder text, int fg, int bg, int defaultBg, boolean bold) {
            if (bg != defaultBg) {
                bgPaint.setColor(0xFF000000 | bg);
                canvas.drawRect(x, yTop, x + cellCount * cellW, yTop + cellH, bgPaint);
            }
            textPaint.setColor(0xFF000000 | fg);
            textPaint.setFakeBoldText(bold);
            canvas.drawText(text, 0, text.length(), x, yBase, textPaint);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            scaleDetector.onTouchEvent(event);
            if (scaling || event.getPointerCount() > 1) {
                handler.removeCallbacks(longPressTask);
                moved = true;
                return true;
            }
            switch (event.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    lastTouchY = event.getY();
                    downTouchX = event.getX();
                    downTouchY = event.getY();
                    dragAccumY = 0;
                    moved = false;
                    longPressTriggered = false;
                    handler.removeCallbacks(longPressTask);
                    handler.postDelayed(longPressTask, 500);
                    return true;
                case MotionEvent.ACTION_MOVE:
                    float dy = event.getY() - lastTouchY;
                    lastTouchY = event.getY();
                    dragAccumY += dy;
                    if (Math.abs(event.getX() - downTouchX) > dp(12)
                            || Math.abs(event.getY() - downTouchY) > dp(12)) {
                        moved = true;
                        handler.removeCallbacks(longPressTask);
                    }
                    if (moved && sessionHandle != 0) {
                        int lines = (int) (dragAccumY / cellH);
                        if (lines != 0) {
                            dragAccumY -= lines * cellH;
                            NativeBridge.scroll(sessionHandle, lines);
                        }
                    }
                    return true;
                case MotionEvent.ACTION_UP:
                    handler.removeCallbacks(longPressTask);
                    if (!moved && !longPressTriggered) {
                        showKeyboard();
                    }
                    return true;
                case MotionEvent.ACTION_CANCEL:
                    handler.removeCallbacks(longPressTask);
                    return true;
                default:
                    return super.onTouchEvent(event);
            }
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_ACTION_NONE;
            return new BaseInputConnection(this, false) {
                @Override
                public boolean commitText(CharSequence text, int newCursorPosition) {
                    if (text != null && text.length() > 0) {
                        sendText(text.toString());
                    }
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                    if (beforeLength > 0) {
                        byte[] del = new byte[beforeLength];
                        for (int i = 0; i < beforeLength; i++) del[i] = 0x7f;
                        sendRaw(del);
                    }
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    if (event.getAction() == KeyEvent.ACTION_DOWN) {
                        return handleHardwareKey(event);
                    }
                    return true;
                }
            };
        }

        @Override
        public boolean onKeyDown(int keyCode, KeyEvent event) {
            return handleHardwareKey(event) || super.onKeyDown(keyCode, event);
        }

        private boolean handleHardwareKey(KeyEvent event) {
            switch (event.getKeyCode()) {
                case KeyEvent.KEYCODE_ENTER:
                    sendRaw(new byte[]{'\r'});
                    return true;
                case KeyEvent.KEYCODE_DEL:
                    sendRaw(new byte[]{0x7f});
                    return true;
                case KeyEvent.KEYCODE_TAB:
                    sendRaw(new byte[]{'\t'});
                    return true;
                case KeyEvent.KEYCODE_ESCAPE:
                    sendRaw(new byte[]{0x1b});
                    return true;
                case KeyEvent.KEYCODE_DPAD_UP:
                    sendRaw("\u001b[A".getBytes(StandardCharsets.UTF_8));
                    return true;
                case KeyEvent.KEYCODE_DPAD_DOWN:
                    sendRaw("\u001b[B".getBytes(StandardCharsets.UTF_8));
                    return true;
                case KeyEvent.KEYCODE_DPAD_RIGHT:
                    sendRaw("\u001b[C".getBytes(StandardCharsets.UTF_8));
                    return true;
                case KeyEvent.KEYCODE_DPAD_LEFT:
                    sendRaw("\u001b[D".getBytes(StandardCharsets.UTF_8));
                    return true;
                default:
                    int u = event.getUnicodeChar();
                    if (u > 0) {
                        sendText(new String(Character.toChars(u)));
                        return true;
                    }
                    return false;
            }
        }
    }
}
