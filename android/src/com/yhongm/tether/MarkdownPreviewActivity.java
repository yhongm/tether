package com.yhongm.tether;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Insets;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.StyleSpan;
import android.text.style.TypefaceSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.EditText;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;

/**
 * 原生 Markdown + Mermaid 矢量渲染页面（支持 flowchart / stateDiagram / sequenceDiagram）。
 * 复用 Rust tether-core::mermaid 进行解析与分层布局，由 Android Canvas 矢量绘制。
 */
public class MarkdownPreviewActivity extends Activity {
    public static final String EXTRA_TITLE = "title";
    public static final String EXTRA_MARKDOWN = "markdown";
    public static final String EXTRA_PROPOSED_CMD = "proposed_cmd";
    public static final String EXTRA_IS_DANGEROUS = "is_dangerous";
    public static final String EXTRA_SESSION_HANDLE = "session_handle";

    private static final String SAMPLE_MD =
            "# Tether Markdown & Mermaid\n\n"
            + "支持在 **Android** 端直接渲染 `Markdown` 与多种 **Mermaid** 图表：\n\n"
            + "## 1. Flowchart 流程图\n\n"
            + "```mermaid\n"
            + "flowchart LR\n"
            + "  A[Android UI] --> B[JNI Bridge]\n"
            + "  B --> C[tether-core Rust]\n"
            + "  C --> D{SSH / AI}\n"
            + "  D -->|SSH| E[Remote Server]\n"
            + "  D -->|AI| F[OpenAI / Claude]\n"
            + "```\n\n"
            + "## 2. Sequence 时序图\n\n"
            + "```mermaid\n"
            + "sequenceDiagram\n"
            + "  participant U as User\n"
            + "  participant T as Tether\n"
            + "  participant S as SSH Server\n"
            + "  U->>T: Send Command\n"
            + "  T->>S: Encrypted Channel\n"
            + "  S-->>T: Output Stream\n"
            + "```\n\n"
            + "> 点击右上角 **编辑** 可粘贴任意 Markdown 或 Mermaid 内容实时预览。";

    private Themes.Palette theme;
    private LinearLayout contentContainer;
    private String currentMarkdown = "";
    private TextView titleView;
    private long sessionHandle = 0;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        theme = Themes.current(this);
        sessionHandle = getIntent().getLongExtra(EXTRA_SESSION_HANDLE, 0);
        String title = getIntent().getStringExtra(EXTRA_TITLE);
        if (title == null || title.isEmpty()) title = "Markdown 预览";
        String md = getIntent().getStringExtra(EXTRA_MARKDOWN);
        if (md == null || md.isEmpty()) md = SAMPLE_MD;
        String proposedCmd = getIntent().getStringExtra(EXTRA_PROPOSED_CMD);
        boolean isDangerous = getIntent().getBooleanExtra(EXTRA_IS_DANGEROUS, false);

        setContentView(buildRoot(title, proposedCmd, isDangerous));
        renderMarkdown(md);
    }

    private int dp(int v) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, v, getResources().getDisplayMetrics());
    }

    private GradientDrawable roundBg(int color, int radiusDp, int strokeColor, int strokeDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        if (strokeDp > 0) d.setStroke(dp(strokeDp), strokeColor);
        return d;
    }

    private View buildRoot(String titleText, String proposedCmd, boolean isDangerous) {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(theme.bg);

        // Top bar
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(theme.bar);
        topBar.setPadding(dp(10), dp(8), dp(12), dp(8));

        Button backBtn = makePill("← 返回", theme.text, theme.surface);
        backBtn.setOnClickListener(v -> finish());
        topBar.addView(backBtn);

        titleView = new TextView(this);
        titleView.setText(titleText);
        titleView.setTextColor(theme.text);
        titleView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        titleView.setTypeface(Typeface.DEFAULT_BOLD);
        titleView.setSingleLine(true);
        LinearLayout.LayoutParams tLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tLp.leftMargin = dp(10);
        titleView.setLayoutParams(tLp);
        topBar.addView(titleView);

        Button editBtn = makePill("编辑", theme.accent, theme.surface);
        editBtn.setOnClickListener(v -> showEditDialog());
        LinearLayout.LayoutParams ebLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        ebLp.rightMargin = dp(6);
        editBtn.setLayoutParams(ebLp);
        topBar.addView(editBtn);

        Button copyBtn = makePill("复制", theme.text, theme.surface);
        copyBtn.setOnClickListener(v -> copyText(currentMarkdown, "已复制 Markdown 原文"));
        topBar.addView(copyBtn);

        root.addView(topBar);

        View div = new View(this);
        div.setBackgroundColor(theme.border);
        div.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1));
        root.addView(div);

        ScrollView sv = new ScrollView(this);
        sv.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        contentContainer = new LinearLayout(this);
        contentContainer.setOrientation(LinearLayout.VERTICAL);
        contentContainer.setPadding(dp(16), dp(14), dp(16), dp(24));
        sv.addView(contentContainer);
        root.addView(sv);

        // Optional AI proposed command execution bar
        if (proposedCmd != null && !proposedCmd.trim().isEmpty()) {
            View div2 = new View(this);
            div2.setBackgroundColor(isDangerous ? theme.danger : theme.accent);
            div2.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)));
            root.addView(div2);

            LinearLayout cmdBar = new LinearLayout(this);
            cmdBar.setOrientation(LinearLayout.VERTICAL);
            cmdBar.setBackgroundColor(theme.bar);
            cmdBar.setPadding(dp(12), dp(10), dp(12), dp(10));

            TextView cmdLabel = new TextView(this);
            cmdLabel.setText(isDangerous ? "⚠ 高危建议命令（请仔细核对）" : "AI 建议命令");
            cmdLabel.setTextColor(isDangerous ? theme.danger : theme.accent);
            cmdLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
            cmdLabel.setTypeface(Typeface.DEFAULT_BOLD);
            cmdBar.addView(cmdLabel);

            TextView cmdText = new TextView(this);
            cmdText.setText(proposedCmd);
            cmdText.setTextColor(theme.text);
            cmdText.setTypeface(Typeface.MONOSPACE);
            cmdText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
            cmdText.setPadding(0, dp(4), 0, dp(8));
            cmdBar.addView(cmdText);

            LinearLayout btnRow = new LinearLayout(this);
            btnRow.setOrientation(LinearLayout.HORIZONTAL);
            Button copyCmd = makePill("复制命令", theme.text, theme.surface);
            copyCmd.setOnClickListener(v -> copyText(proposedCmd, "已复制命令"));
            LinearLayout.LayoutParams cpLp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            cpLp.rightMargin = dp(8);
            copyCmd.setLayoutParams(cpLp);
            btnRow.addView(copyCmd);

            if (sessionHandle != 0) {
                Button runBtn = makePill("发送到终端执行", theme.bg, isDangerous ? theme.danger : theme.accent);
                runBtn.setTypeface(Typeface.DEFAULT_BOLD);
                runBtn.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                runBtn.setOnClickListener(v -> {
                    NativeBridge.sendBytes(sessionHandle, (proposedCmd + "\n").getBytes(StandardCharsets.UTF_8));
                    Toast.makeText(this, "已发送到终端执行", Toast.LENGTH_SHORT).show();
                    finish();
                });
                btnRow.addView(runBtn);
            }
            cmdBar.addView(btnRow);
            root.addView(cmdBar);
        }

        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                Insets ime = insets.getInsets(WindowInsets.Type.ime());
                v.setPadding(bars.left, bars.top, bars.right, Math.max(bars.bottom, ime.bottom));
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

    private Button makePill(String label, int fg, int bg) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(fg);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        b.setBackground(roundBg(bg, 6, 0, 0));
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(9), dp(5), dp(9), dp(5));
        return b;
    }

    private void copyText(String text, String msg) {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("tether_md", text));
            Toast.makeText(this, msg, Toast.LENGTH_SHORT).show();
        }
    }

    private void showEditDialog() {
        EditText et = new EditText(this);
        et.setText(currentMarkdown);
        et.setTextColor(theme.text);
        et.setHintTextColor(theme.subtext);
        et.setHint("粘贴 Markdown 或 Mermaid 内容...");
        et.setTypeface(Typeface.MONOSPACE);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        et.setMinLines(8);
        et.setMaxLines(18);
        et.setGravity(Gravity.TOP | Gravity.START);
        et.setPadding(dp(12), dp(12), dp(12), dp(12));
        et.setBackgroundColor(theme.card);

        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("编辑 Markdown / Mermaid")
                .setView(et)
                .setPositiveButton("渲染预览", (d, w) -> renderMarkdown(et.getText().toString()))
                .setNegativeButton("取消", null)
                .show();
    }

    private void renderMarkdown(String md) {
        currentMarkdown = md == null ? "" : md;
        contentContainer.removeAllViews();

        String[] lines = currentMarkdown.replace("\r\n", "\n").split("\n", -1);
        boolean inFence = false;
        String fenceLang = "";
        StringBuilder fenceBuf = new StringBuilder();
        StringBuilder paraBuf = new StringBuilder();

        for (String line : lines) {
            String trimmed = line.trim();
            if (trimmed.startsWith("```")) {
                flushParagraph(paraBuf);
                if (!inFence) {
                    inFence = true;
                    fenceLang = trimmed.substring(3).trim().toLowerCase();
                    fenceBuf.setLength(0);
                } else {
                    String block = fenceBuf.toString();
                    if ("mermaid".equals(fenceLang) || "mmd".equals(fenceLang)) {
                        addMermaidBlock(block);
                    } else {
                        addCodeBlock(fenceLang, block);
                    }
                    inFence = false;
                    fenceLang = "";
                    fenceBuf.setLength(0);
                }
                continue;
            }
            if (inFence) {
                if (fenceBuf.length() > 0) fenceBuf.append('\n');
                fenceBuf.append(line);
                continue;
            }
            if (trimmed.isEmpty()) {
                flushParagraph(paraBuf);
                continue;
            }
            if (trimmed.startsWith("#")) {
                flushParagraph(paraBuf);
                int level = 0;
                while (level < trimmed.length() && trimmed.charAt(level) == '#') level++;
                String hText = trimmed.substring(level).trim();
                addHeading(level, hText);
                continue;
            }
            if (trimmed.startsWith("---")) {
                flushParagraph(paraBuf);
                View hr = new View(this);
                hr.setBackgroundColor(theme.border);
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, 1);
                lp.topMargin = dp(8);
                lp.bottomMargin = dp(10);
                hr.setLayoutParams(lp);
                contentContainer.addView(hr);
                continue;
            }
            if (trimmed.startsWith(">")) {
                flushParagraph(paraBuf);
                addBlockquote(trimmed.substring(1).trim());
                continue;
            }
            if (trimmed.startsWith("- ") || trimmed.startsWith("* ") || trimmed.startsWith("• ")) {
                flushParagraph(paraBuf);
                addListItem("• ", trimmed.substring(2).trim());
                continue;
            }
            if (paraBuf.length() > 0) paraBuf.append('\n');
            paraBuf.append(line);
        }
        flushParagraph(paraBuf);
        if (inFence && fenceBuf.length() > 0) {
            if ("mermaid".equals(fenceLang) || "mmd".equals(fenceLang)) {
                addMermaidBlock(fenceBuf.toString());
            } else {
                addCodeBlock(fenceLang, fenceBuf.toString());
            }
        }
    }

    private void flushParagraph(StringBuilder buf) {
        if (buf.length() == 0) return;
        String text = buf.toString();
        buf.setLength(0);
        TextView tv = new TextView(this);
        tv.setText(formatInline(text));
        tv.setTextColor(theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        tv.setLineSpacing(dp(3), 1.15f);
        tv.setTextIsSelectable(true);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(10);
        tv.setLayoutParams(lp);
        contentContainer.addView(tv);
    }

    private void addHeading(int level, String text) {
        TextView tv = new TextView(this);
        tv.setText(formatInline(text));
        tv.setTextColor(level <= 2 ? theme.accent : theme.text);
        float sp = level == 1 ? 21 : (level == 2 ? 17 : 15);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(level == 1 ? 4 : 10);
        lp.bottomMargin = dp(6);
        tv.setLayoutParams(lp);
        contentContainer.addView(tv);
    }

    private void addBlockquote(String text) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setBackground(roundBg(theme.card, 6, 0, 0));
        row.setPadding(dp(10), dp(8), dp(10), dp(8));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(10);
        row.setLayoutParams(lp);

        View bar = new View(this);
        bar.setBackgroundColor(theme.accent);
        LinearLayout.LayoutParams bLp = new LinearLayout.LayoutParams(dp(3), ViewGroup.LayoutParams.MATCH_PARENT);
        bLp.rightMargin = dp(10);
        bar.setLayoutParams(bLp);
        row.addView(bar);

        TextView tv = new TextView(this);
        tv.setText(formatInline(text));
        tv.setTextColor(theme.subtext);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        row.addView(tv);
        contentContainer.addView(row);
    }

    private void addListItem(String bullet, String text) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(5);
        row.setLayoutParams(lp);

        TextView b = new TextView(this);
        b.setText(bullet);
        b.setTextColor(theme.accent);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        row.addView(b);

        TextView tv = new TextView(this);
        tv.setText(formatInline(text));
        tv.setTextColor(theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        tv.setTextIsSelectable(true);
        tv.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        row.addView(tv);
        contentContainer.addView(row);
    }

    private void addCodeBlock(String lang, String code) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackground(roundBg(theme.card, 8, theme.border, 1));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(12);
        box.setLayoutParams(lp);

        LinearLayout head = new LinearLayout(this);
        head.setOrientation(LinearLayout.HORIZONTAL);
        head.setGravity(Gravity.CENTER_VERTICAL);
        head.setPadding(dp(10), dp(5), dp(8), dp(5));

        TextView langTv = new TextView(this);
        langTv.setText(lang.isEmpty() ? "CODE" : lang.toUpperCase());
        langTv.setTextColor(theme.subtext);
        langTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        langTv.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        head.addView(langTv);

        Button cp = makePill("复制", theme.text, theme.surface);
        cp.setOnClickListener(v -> copyText(code, "已复制代码块"));
        head.addView(cp);
        box.addView(head);

        HorizontalScrollView hsv = new HorizontalScrollView(this);
        TextView codeTv = new TextView(this);
        codeTv.setText(code);
        codeTv.setTextColor(theme.text);
        codeTv.setTypeface(Typeface.MONOSPACE);
        codeTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        codeTv.setPadding(dp(10), dp(4), dp(10), dp(10));
        codeTv.setTextIsSelectable(true);
        hsv.addView(codeTv);
        box.addView(hsv);
        contentContainer.addView(box);
    }

    private void addMermaidBlock(String source) {
        String rawJson = NativeBridge.renderMermaidJson(source);
        try {
            JSONObject obj = new JSONObject(rawJson);
            if (!obj.optBoolean("ok", false)) {
                addCodeBlock("mermaid (解析失败: " + obj.optString("error") + ")", source);
                return;
            }
            LinearLayout card = new LinearLayout(this);
            card.setOrientation(LinearLayout.VERTICAL);
            card.setBackground(roundBg(theme.card, 10, theme.border, 1));
            card.setPadding(dp(8), dp(8), dp(8), dp(8));
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.bottomMargin = dp(12);
            card.setLayoutParams(lp);

            TextView badge = new TextView(this);
            badge.setText("MERMAID · " + obj.optString("type", "diagram").toUpperCase());
            badge.setTextColor(theme.accent);
            badge.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
            badge.setTypeface(Typeface.DEFAULT_BOLD);
            badge.setPadding(dp(4), 0, 0, dp(6));
            card.addView(badge);

            HorizontalScrollView hsv = new HorizontalScrollView(this);
            hsv.addView(new MermaidCanvasView(this, obj, theme));
            card.addView(hsv);
            contentContainer.addView(card);
        } catch (Exception e) {
            addCodeBlock("mermaid", source);
        }
    }

    private CharSequence formatInline(String raw) {
        SpannableStringBuilder out = new SpannableStringBuilder();
        int i = 0;
        int n = raw.length();
        while (i < n) {
            if (raw.startsWith("**", i)) {
                int end = raw.indexOf("**", i + 2);
                if (end > i + 2) {
                    int s = out.length();
                    out.append(raw, i + 2, end);
                    out.setSpan(new StyleSpan(Typeface.BOLD), s, out.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                    i = end + 2;
                    continue;
                }
            }
            if (raw.charAt(i) == '`') {
                int end = raw.indexOf('`', i + 1);
                if (end > i + 1) {
                    int s = out.length();
                    out.append(raw, i + 1, end);
                    out.setSpan(new TypefaceSpan("monospace"), s, out.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                    out.setSpan(new ForegroundColorSpan(theme.accent), s, out.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                    out.setSpan(new BackgroundColorSpan(theme.surface), s, out.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                    i = end + 1;
                    continue;
                }
            }
            out.append(raw.charAt(i));
            i++;
        }
        return out;
    }

    private static final class MermaidCanvasView extends View {
        private final JSONObject data;
        private final Themes.Palette theme;
        private final float scale;
        private final int padPx;
        private final int wPx;
        private final int hPx;
        private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint dashPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint labelPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

        MermaidCanvasView(Context ctx, JSONObject data, Themes.Palette theme) {
            super(ctx);
            this.data = data;
            this.theme = theme;
            float density = ctx.getResources().getDisplayMetrics().density;
            this.scale = density * 1.15f;
            this.padPx = Math.round(16 * density);
            float cw = (float) data.optDouble("w", 300);
            float ch = (float) data.optDouble("h", 180);
            this.wPx = Math.max(Math.round(cw * scale) + padPx * 2, Math.round(280 * density));
            this.hPx = Math.max(Math.round(ch * scale) + padPx * 2, Math.round(100 * density));

            fillPaint.setStyle(Paint.Style.FILL);
            strokePaint.setStyle(Paint.Style.STROKE);
            strokePaint.setStrokeWidth(1.6f * density);
            dashPaint.setStyle(Paint.Style.STROKE);
            dashPaint.setStrokeWidth(1.4f * density);
            dashPaint.setPathEffect(new DashPathEffect(new float[]{6 * density, 4 * density}, 0));

            textPaint.setColor(theme.text);
            textPaint.setTextSize(12.5f * density);
            textPaint.setTextAlign(Paint.Align.CENTER);
            textPaint.setTypeface(Typeface.DEFAULT_BOLD);

            labelPaint.setColor(theme.accent);
            labelPaint.setTextSize(11f * density);
            labelPaint.setTextAlign(Paint.Align.CENTER);
        }

        @Override
        protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
            setMeasuredDimension(wPx, hPx);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            super.onDraw(canvas);
            String type = data.optString("type", "flowchart");
            if ("sequence".equals(type)) {
                drawSequence(canvas);
            } else {
                drawFlowchart(canvas);
            }
        }

        private void drawFlowchart(Canvas canvas) {
            JSONArray edges = data.optJSONArray("edges");
            if (edges != null) {
                strokePaint.setColor(theme.subtext);
                fillPaint.setColor(theme.subtext);
                for (int i = 0; i < edges.length(); i++) {
                    JSONObject e = edges.optJSONObject(i);
                    if (e == null) continue;
                    float x1 = padPx + (float) e.optDouble("x1") * scale;
                    float y1 = padPx + (float) e.optDouble("y1") * scale;
                    float x2 = padPx + (float) e.optDouble("x2") * scale;
                    float y2 = padPx + (float) e.optDouble("y2") * scale;
                    canvas.drawLine(x1, y1, x2, y2, strokePaint);
                    if (e.optBoolean("arrow", true)) {
                        drawArrowHead(canvas, x1, y1, x2, y2);
                    }
                    String lbl = e.optString("label", "");
                    if (!lbl.isEmpty() && !"null".equals(lbl)) {
                        canvas.drawText(lbl, (x1 + x2) * 0.5f, (y1 + y2) * 0.5f - 6, labelPaint);
                    }
                }
            }
            JSONArray nodes = data.optJSONArray("nodes");
            if (nodes != null) {
                Paint.FontMetrics fm = textPaint.getFontMetrics();
                float tyOff = -(fm.ascent + fm.descent) * 0.5f;
                for (int i = 0; i < nodes.length(); i++) {
                    JSONObject n = nodes.optJSONObject(i);
                    if (n == null) continue;
                    float cx = padPx + (float) n.optDouble("x") * scale;
                    float cy = padPx + (float) n.optDouble("y") * scale;
                    float nw = (float) n.optDouble("w", 90) * scale;
                    float nh = (float) n.optDouble("h", 40) * scale;
                    String shape = n.optString("shape", "rect");
                    RectF r = new RectF(cx - nw * 0.5f, cy - nh * 0.5f, cx + nw * 0.5f, cy + nh * 0.5f);

                    fillPaint.setColor(theme.surface);
                    strokePaint.setColor("diamond".equals(shape) ? theme.accent : theme.border);
                    if ("diamond".equals(shape)) {
                        Path p = new Path();
                        p.moveTo(cx, r.top);
                        p.lineTo(r.right, cy);
                        p.lineTo(cx, r.bottom);
                        p.lineTo(r.left, cy);
                        p.close();
                        canvas.drawPath(p, fillPaint);
                        canvas.drawPath(p, strokePaint);
                    } else if ("ellipse".equals(shape)) {
                        canvas.drawOval(r, fillPaint);
                        canvas.drawOval(r, strokePaint);
                    } else {
                        float rad = "round".equals(shape) ? nh * 0.3f : 8f;
                        canvas.drawRoundRect(r, rad, rad, fillPaint);
                        canvas.drawRoundRect(r, rad, rad, strokePaint);
                    }
                    canvas.drawText(n.optString("label", ""), cx, cy + tyOff, textPaint);
                }
            }
        }

        private void drawSequence(Canvas canvas) {
            JSONArray parts = data.optJSONArray("participants");
            if (parts == null) return;
            float headerY = padPx + (float) data.optDouble("headerY", 10) * scale;
            float headerH = (float) data.optDouble("headerH", 34) * scale;
            float lifeBottom = padPx + (float) data.optDouble("lifelineBottomY", 160) * scale;
            float[] xs = new float[parts.length()];
            Paint.FontMetrics fm = textPaint.getFontMetrics();
            float tyOff = -(fm.ascent + fm.descent) * 0.5f;

            dashPaint.setColor(theme.border);
            for (int i = 0; i < parts.length(); i++) {
                JSONObject p = parts.optJSONObject(i);
                float cx = padPx + (float) p.optDouble("x") * scale;
                float pw = (float) p.optDouble("w", 80) * scale;
                xs[i] = cx;
                canvas.drawLine(cx, headerY + headerH, cx, lifeBottom, dashPaint);
                RectF r = new RectF(cx - pw * 0.5f, headerY, cx + pw * 0.5f, headerY + headerH);
                fillPaint.setColor(theme.surface);
                strokePaint.setColor(theme.accent);
                canvas.drawRoundRect(r, 8f, 8f, fillPaint);
                canvas.drawRoundRect(r, 8f, 8f, strokePaint);
                canvas.drawText(p.optString("label", ""), cx, r.centerY() + tyOff, textPaint);
            }

            JSONArray msgs = data.optJSONArray("messages");
            if (msgs != null) {
                for (int i = 0; i < msgs.length(); i++) {
                    JSONObject m = msgs.optJSONObject(i);
                    int fi = m.optInt("from", 0);
                    int ti = m.optInt("to", 0);
                    if (fi < 0 || fi >= xs.length || ti < 0 || ti >= xs.length) continue;
                    float y = padPx + (float) m.optDouble("y") * scale;
                    float x1 = xs[fi];
                    float x2 = xs[ti];
                    boolean dashed = m.optBoolean("dashed", false);
                    Paint lp = dashed ? dashPaint : strokePaint;
                    lp.setColor(dashed ? theme.green : theme.accent);
                    fillPaint.setColor(dashed ? theme.green : theme.accent);
                    canvas.drawLine(x1, y, x2, y, lp);
                    drawArrowHead(canvas, x1, y, x2, y);
                    String lbl = m.optString("label", "");
                    if (!lbl.isEmpty()) {
                        canvas.drawText(lbl, (x1 + x2) * 0.5f, y - 7, labelPaint);
                    }
                }
            }
        }

        private void drawArrowHead(Canvas canvas, float x1, float y1, float x2, float y2) {
            double ang = Math.atan2(y2 - y1, x2 - x1);
            float len = 11f;
            Path p = new Path();
            p.moveTo(x2, y2);
            p.lineTo((float) (x2 - len * Math.cos(ang - 0.45)), (float) (y2 - len * Math.sin(ang - 0.45)));
            p.lineTo((float) (x2 - len * Math.cos(ang + 0.45)), (float) (y2 - len * Math.sin(ang + 0.45)));
            p.close();
            canvas.drawPath(p, fillPaint);
        }
    }
}
