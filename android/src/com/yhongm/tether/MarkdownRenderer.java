package com.yhongm.tether;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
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
import android.widget.Button;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

/**
 * 共享原生 Markdown + Mermaid 矢量渲染器。
 * 供 TerminalActivity 终端内嵌面板与 MarkdownPreviewActivity 共用。
 */
final class MarkdownRenderer {
    static final String SAMPLE_MD =
            "# Tether Markdown & Mermaid\n\n"
            + "在 **Android 终端内** 直接渲染 `Markdown` 与多种 **Mermaid** 图表：\n\n"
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
            + "> 长按终端选择 **预览 Markdown / Mermaid**，或点击 **编辑** 粘贴内容即可在终端内渲染。";

    private MarkdownRenderer() {}

    static int dp(Context ctx, int v) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, v, ctx.getResources().getDisplayMetrics());
    }

    static GradientDrawable roundBg(Context ctx, int color, int radiusDp, int strokeColor, int strokeDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(ctx, radiusDp));
        if (strokeDp > 0) d.setStroke(dp(ctx, strokeDp), strokeColor);
        return d;
    }

    static Button makePill(Context ctx, String label, int fg, int bg) {
        Button b = new Button(ctx);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(fg);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        b.setBackground(roundBg(ctx, bg, 6, 0, 0));
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(ctx, 8), dp(ctx, 4), dp(ctx, 8), dp(ctx, 4));
        return b;
    }

    static void copyText(Context ctx, String text, String msg) {
        ClipboardManager cm = (ClipboardManager) ctx.getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("tether_md", text));
            Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show();
        }
    }

    static void renderInto(Context ctx, LinearLayout container, String rawMd, Themes.Palette theme) {
        container.removeAllViews();
        String md = rawMd == null ? "" : rawMd;
        String[] lines = md.replace("\r\n", "\n").split("\n", -1);
        boolean inFence = false;
        String fenceLang = "";
        StringBuilder fenceBuf = new StringBuilder();
        StringBuilder paraBuf = new StringBuilder();

        for (String line : lines) {
            String trimmed = line.trim();
            if (trimmed.startsWith("```")) {
                flushParagraph(ctx, container, paraBuf, theme);
                if (!inFence) {
                    inFence = true;
                    fenceLang = trimmed.substring(3).trim().toLowerCase();
                    fenceBuf.setLength(0);
                } else {
                    String block = fenceBuf.toString();
                    if ("mermaid".equals(fenceLang) || "mmd".equals(fenceLang)) {
                        addMermaidBlock(ctx, container, block, theme);
                    } else {
                        addCodeBlock(ctx, container, fenceLang, block, theme);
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
                flushParagraph(ctx, container, paraBuf, theme);
                continue;
            }
            if (trimmed.startsWith("#")) {
                flushParagraph(ctx, container, paraBuf, theme);
                int level = 0;
                while (level < trimmed.length() && trimmed.charAt(level) == '#') level++;
                addHeading(ctx, container, level, trimmed.substring(level).trim(), theme);
                continue;
            }
            if (trimmed.startsWith("---")) {
                flushParagraph(ctx, container, paraBuf, theme);
                View hr = new View(ctx);
                hr.setBackgroundColor(theme.border);
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, 1);
                lp.topMargin = dp(ctx, 6);
                lp.bottomMargin = dp(ctx, 8);
                hr.setLayoutParams(lp);
                container.addView(hr);
                continue;
            }
            if (trimmed.startsWith(">")) {
                flushParagraph(ctx, container, paraBuf, theme);
                addBlockquote(ctx, container, trimmed.substring(1).trim(), theme);
                continue;
            }
            if (trimmed.startsWith("- ") || trimmed.startsWith("* ") || trimmed.startsWith("• ")) {
                flushParagraph(ctx, container, paraBuf, theme);
                addListItem(ctx, container, "• ", trimmed.substring(2).trim(), theme);
                continue;
            }
            if (paraBuf.length() > 0) paraBuf.append('\n');
            paraBuf.append(line);
        }
        flushParagraph(ctx, container, paraBuf, theme);
        if (inFence && fenceBuf.length() > 0) {
            if ("mermaid".equals(fenceLang) || "mmd".equals(fenceLang)) {
                addMermaidBlock(ctx, container, fenceBuf.toString(), theme);
            } else {
                addCodeBlock(ctx, container, fenceLang, fenceBuf.toString(), theme);
            }
        }
    }

    private static void flushParagraph(Context ctx, LinearLayout container, StringBuilder buf, Themes.Palette theme) {
        if (buf.length() == 0) return;
        String text = buf.toString();
        buf.setLength(0);
        TextView tv = new TextView(ctx);
        tv.setText(formatInline(text, theme));
        tv.setTextColor(theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        tv.setLineSpacing(dp(ctx, 2), 1.15f);
        tv.setTextIsSelectable(true);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(ctx, 8);
        tv.setLayoutParams(lp);
        container.addView(tv);
    }

    private static void addHeading(Context ctx, LinearLayout container, int level, String text, Themes.Palette theme) {
        TextView tv = new TextView(ctx);
        tv.setText(formatInline(text, theme));
        tv.setTextColor(level <= 2 ? theme.accent : theme.text);
        float sp = level == 1 ? 18 : (level == 2 ? 15 : 14);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(ctx, level == 1 ? 2 : 8);
        lp.bottomMargin = dp(ctx, 4);
        tv.setLayoutParams(lp);
        container.addView(tv);
    }

    private static void addBlockquote(Context ctx, LinearLayout container, String text, Themes.Palette theme) {
        LinearLayout row = new LinearLayout(ctx);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setBackground(roundBg(ctx, theme.card, 6, 0, 0));
        row.setPadding(dp(ctx, 8), dp(ctx, 6), dp(ctx, 8), dp(ctx, 6));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(ctx, 8);
        row.setLayoutParams(lp);

        View bar = new View(ctx);
        bar.setBackgroundColor(theme.accent);
        LinearLayout.LayoutParams bLp = new LinearLayout.LayoutParams(dp(ctx, 3), ViewGroup.LayoutParams.MATCH_PARENT);
        bLp.rightMargin = dp(ctx, 8);
        bar.setLayoutParams(bLp);
        row.addView(bar);

        TextView tv = new TextView(ctx);
        tv.setText(formatInline(text, theme));
        tv.setTextColor(theme.subtext);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        row.addView(tv);
        container.addView(row);
    }

    private static void addListItem(Context ctx, LinearLayout container, String bullet, String text, Themes.Palette theme) {
        LinearLayout row = new LinearLayout(ctx);
        row.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(ctx, 4);
        row.setLayoutParams(lp);

        TextView b = new TextView(ctx);
        b.setText(bullet);
        b.setTextColor(theme.accent);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        row.addView(b);

        TextView tv = new TextView(ctx);
        tv.setText(formatInline(text, theme));
        tv.setTextColor(theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        tv.setTextIsSelectable(true);
        tv.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        row.addView(tv);
        container.addView(row);
    }

    private static void addCodeBlock(Context ctx, LinearLayout container, String lang, String code, Themes.Palette theme) {
        LinearLayout box = new LinearLayout(ctx);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackground(roundBg(ctx, theme.card, 8, theme.border, 1));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(ctx, 10);
        box.setLayoutParams(lp);

        LinearLayout head = new LinearLayout(ctx);
        head.setOrientation(LinearLayout.HORIZONTAL);
        head.setGravity(Gravity.CENTER_VERTICAL);
        head.setPadding(dp(ctx, 8), dp(ctx, 4), dp(ctx, 6), dp(ctx, 4));

        TextView langTv = new TextView(ctx);
        langTv.setText(lang.isEmpty() ? "CODE" : lang.toUpperCase());
        langTv.setTextColor(theme.subtext);
        langTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        langTv.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        head.addView(langTv);

        Button cp = makePill(ctx, "复制", theme.text, theme.surface);
        cp.setOnClickListener(v -> copyText(ctx, code, "已复制代码块"));
        head.addView(cp);
        box.addView(head);

        HorizontalScrollView hsv = new HorizontalScrollView(ctx);
        TextView codeTv = new TextView(ctx);
        codeTv.setText(code);
        codeTv.setTextColor(theme.text);
        codeTv.setTypeface(Typeface.MONOSPACE);
        codeTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        codeTv.setPadding(dp(ctx, 8), dp(ctx, 2), dp(ctx, 8), dp(ctx, 8));
        codeTv.setTextIsSelectable(true);
        hsv.addView(codeTv);
        box.addView(hsv);
        container.addView(box);
    }

    private static void addMermaidBlock(Context ctx, LinearLayout container, String source, Themes.Palette theme) {
        String rawJson = NativeBridge.renderMermaidJson(source);
        try {
            JSONObject obj = new JSONObject(rawJson);
            if (!obj.optBoolean("ok", false)) {
                addCodeBlock(ctx, container, "mermaid (解析失败)", source, theme);
                return;
            }
            LinearLayout card = new LinearLayout(ctx);
            card.setOrientation(LinearLayout.VERTICAL);
            card.setBackground(roundBg(ctx, theme.card, 8, theme.border, 1));
            card.setPadding(dp(ctx, 6), dp(ctx, 6), dp(ctx, 6), dp(ctx, 6));
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.bottomMargin = dp(ctx, 10);
            card.setLayoutParams(lp);

            TextView badge = new TextView(ctx);
            badge.setText("MERMAID · " + obj.optString("type", "diagram").toUpperCase());
            badge.setTextColor(theme.accent);
            badge.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
            badge.setTypeface(Typeface.DEFAULT_BOLD);
            badge.setPadding(dp(ctx, 4), 0, 0, dp(ctx, 4));
            card.addView(badge);

            HorizontalScrollView hsv = new HorizontalScrollView(ctx);
            hsv.addView(new MermaidCanvasView(ctx, obj, theme));
            card.addView(hsv);
            container.addView(card);
        } catch (Exception e) {
            addCodeBlock(ctx, container, "mermaid", source, theme);
        }
    }

    private static CharSequence formatInline(String raw, Themes.Palette theme) {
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

    static final class MermaidCanvasView extends View {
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
            this.scale = density * 1.1f;
            this.padPx = Math.round(14 * density);
            float cw = (float) data.optDouble("w", 280);
            float ch = (float) data.optDouble("h", 160);
            this.wPx = Math.max(Math.round(cw * scale) + padPx * 2, Math.round(260 * density));
            this.hPx = Math.max(Math.round(ch * scale) + padPx * 2, Math.round(90 * density));

            fillPaint.setStyle(Paint.Style.FILL);
            strokePaint.setStyle(Paint.Style.STROKE);
            strokePaint.setStrokeWidth(1.6f * density);
            dashPaint.setStyle(Paint.Style.STROKE);
            dashPaint.setStrokeWidth(1.4f * density);
            dashPaint.setPathEffect(new DashPathEffect(new float[]{6 * density, 4 * density}, 0));

            textPaint.setColor(theme.text);
            textPaint.setTextSize(12f * density);
            textPaint.setTextAlign(Paint.Align.CENTER);
            textPaint.setTypeface(Typeface.DEFAULT_BOLD);

            labelPaint.setColor(theme.accent);
            labelPaint.setTextSize(10.5f * density);
            labelPaint.setTextAlign(Paint.Align.CENTER);
        }

        @Override
        protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
            setMeasuredDimension(wPx, hPx);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            super.onDraw(canvas);
            if ("sequence".equals(data.optString("type", "flowchart"))) {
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
                    if (e.optBoolean("arrow", true)) drawArrowHead(canvas, x1, y1, x2, y2);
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
            float len = 10f;
            Path p = new Path();
            p.moveTo(x2, y2);
            p.lineTo((float) (x2 - len * Math.cos(ang - 0.45)), (float) (y2 - len * Math.sin(ang - 0.45)));
            p.lineTo((float) (x2 - len * Math.cos(ang + 0.45)), (float) (y2 - len * Math.sin(ang + 0.45)));
            p.close();
            canvas.drawPath(p, fillPaint);
        }
    }
}
