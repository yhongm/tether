package com.yhongm.tether;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public class AiConfigActivity extends Activity {
    public static final String PREFS = "tether_ai_config";
    public static final String KEY_PROVIDER = "provider";
    public static final String KEY_BASE_URL = "base_url";
    public static final String KEY_MODEL = "model";
    public static final String KEY_API_KEY = "api_key";
    public static final String KEY_CTX_LINES = "context_lines";
    public static final String KEY_TEMP = "temperature";
    public static final String KEY_MAX_TOKENS = "max_tokens";
    public static final String KEY_SYS_PROMPT = "system_prompt";

    private Themes.Palette theme;
    private String selectedProvider = "openai";
    private Button openaiBtn;
    private Button anthropicBtn;
    private EditText baseUrlEt;
    private EditText modelEt;
    private EditText apiKeyEt;
    private EditText ctxLinesEt;
    private EditText tempEt;
    private EditText maxTokensEt;
    private EditText sysPromptEt;
    private TextView statusTv;
    private final ExecutorService executor = Executors.newSingleThreadExecutor();

    public static SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        theme = Themes.current(this);
        setContentView(buildRoot());
        loadSaved();
    }

    @Override
    protected void onDestroy() {
        executor.shutdownNow();
        super.onDestroy();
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

    private View buildRoot() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(theme.bg);

        // Top bar
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(theme.bar);
        topBar.setPadding(dp(10), dp(8), dp(12), dp(8));

        Button backBtn = makePill("← 返回", theme.text, theme.surface, 11);
        backBtn.setOnClickListener(v -> finish());
        topBar.addView(backBtn);

        TextView title = new TextView(this);
        title.setText("AI 配置");
        title.setTextColor(theme.text);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        LinearLayout.LayoutParams tLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tLp.leftMargin = dp(10);
        title.setLayoutParams(tLp);
        topBar.addView(title);

        Button saveTop = makePill("保存", theme.bg, theme.accent, 12);
        saveTop.setTypeface(Typeface.DEFAULT_BOLD);
        saveTop.setOnClickListener(v -> saveConfig(true));
        topBar.addView(saveTop);
        root.addView(topBar);

        View div = new View(this);
        div.setBackgroundColor(theme.border);
        div.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1));
        root.addView(div);

        ScrollView sv = new ScrollView(this);
        sv.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setPadding(dp(16), dp(14), dp(16), dp(24));

        // Protocol selector
        form.addView(makeLabel("协议后端"));
        LinearLayout provRow = new LinearLayout(this);
        provRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams prLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        prLp.bottomMargin = dp(12);
        provRow.setLayoutParams(prLp);

        openaiBtn = new Button(this);
        openaiBtn.setText("OpenAI 兼容");
        openaiBtn.setAllCaps(false);
        LinearLayout.LayoutParams p1 = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        p1.rightMargin = dp(8);
        openaiBtn.setLayoutParams(p1);
        openaiBtn.setMinHeight(0);
        openaiBtn.setMinimumHeight(0);
        openaiBtn.setPadding(dp(10), dp(10), dp(10), dp(10));
        openaiBtn.setOnClickListener(v -> switchProvider("openai", true));

        anthropicBtn = new Button(this);
        anthropicBtn.setText("Anthropic Claude");
        anthropicBtn.setAllCaps(false);
        LinearLayout.LayoutParams p2 = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        anthropicBtn.setLayoutParams(p2);
        anthropicBtn.setMinHeight(0);
        anthropicBtn.setMinimumHeight(0);
        anthropicBtn.setPadding(dp(10), dp(10), dp(10), dp(10));
        anthropicBtn.setOnClickListener(v -> switchProvider("anthropic", true));

        provRow.addView(openaiBtn);
        provRow.addView(anthropicBtn);
        form.addView(provRow);

        form.addView(makeLabel("Base URL"));
        baseUrlEt = makeInput("https://api.openai.com/v1", InputType.TYPE_TEXT_VARIATION_URI);
        form.addView(baseUrlEt);

        form.addView(makeLabel("Model"));
        modelEt = makeInput("gpt-4o-mini / deepseek-chat", InputType.TYPE_CLASS_TEXT);
        form.addView(modelEt);

        form.addView(makeLabel("API Key（仅存本机沙箱）"));
        apiKeyEt = makeInput("sk-...", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        form.addView(apiKeyEt);

        LinearLayout triRow = new LinearLayout(this);
        triRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams triLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        triLp.bottomMargin = dp(4);
        triRow.setLayoutParams(triLp);

        LinearLayout c1 = new LinearLayout(this);
        c1.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams cl1 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        cl1.rightMargin = dp(6);
        c1.setLayoutParams(cl1);
        c1.addView(makeLabel("上下文行数"));
        ctxLinesEt = makeInput("50", InputType.TYPE_CLASS_NUMBER);
        c1.addView(ctxLinesEt);

        LinearLayout c2 = new LinearLayout(this);
        c2.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams cl2 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        cl2.rightMargin = dp(6);
        c2.setLayoutParams(cl2);
        c2.addView(makeLabel("Temperature"));
        tempEt = makeInput("0.20", InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL);
        c2.addView(tempEt);

        LinearLayout c3 = new LinearLayout(this);
        c3.setOrientation(LinearLayout.VERTICAL);
        c3.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        c3.addView(makeLabel("Max Tokens"));
        maxTokensEt = makeInput("2048", InputType.TYPE_CLASS_NUMBER);
        c3.addView(maxTokensEt);

        triRow.addView(c1);
        triRow.addView(c2);
        triRow.addView(c3);
        form.addView(triRow);

        form.addView(makeLabel("System Prompt（可选附加指令）"));
        sysPromptEt = makeInput("例如：请用中文回答，优先给出 Linux 命令", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        sysPromptEt.setMinLines(2);
        form.addView(sysPromptEt);

        // Action row
        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams aLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        aLp.topMargin = dp(8);
        actions.setLayoutParams(aLp);

        Button testBtn = new Button(this);
        testBtn.setText("测试连接");
        testBtn.setAllCaps(false);
        testBtn.setTextColor(theme.text);
        testBtn.setBackground(roundBg(theme.surface, 8, theme.border, 1));
        LinearLayout.LayoutParams tbLp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tbLp.rightMargin = dp(8);
        testBtn.setLayoutParams(tbLp);
        testBtn.setOnClickListener(v -> testConnection());

        Button saveBtn = new Button(this);
        saveBtn.setText("保存配置");
        saveBtn.setAllCaps(false);
        saveBtn.setTextColor(theme.bg);
        saveBtn.setTypeface(Typeface.DEFAULT_BOLD);
        saveBtn.setBackground(roundBg(theme.accent, 8, 0, 0));
        saveBtn.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        saveBtn.setOnClickListener(v -> saveConfig(true));

        actions.addView(testBtn);
        actions.addView(saveBtn);
        form.addView(actions);

        statusTv = new TextView(this);
        statusTv.setText("");
        statusTv.setTextColor(theme.subtext);
        statusTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams stLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        stLp.topMargin = dp(12);
        statusTv.setLayoutParams(stLp);
        form.addView(statusTv);

        sv.addView(form);
        root.addView(sv);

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

    private Button makePill(String label, int fg, int bg, int sp) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(fg);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        b.setBackground(roundBg(bg, 6, 0, 0));
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(10), dp(5), dp(10), dp(5));
        return b;
    }

    private TextView makeLabel(String text) {
        TextView tv = new TextView(this);
        tv.setText(text);
        tv.setTextColor(theme.subtext);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(4);
        lp.bottomMargin = dp(4);
        tv.setLayoutParams(lp);
        return tv;
    }

    private EditText makeInput(String hint, int inputType) {
        EditText et = new EditText(this);
        et.setHint(hint);
        et.setHintTextColor(theme.subtext);
        et.setTextColor(theme.text);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        et.setInputType(inputType);
        et.setBackground(roundBg(theme.card, 8, theme.border, 1));
        et.setPadding(dp(12), dp(10), dp(12), dp(10));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(10);
        et.setLayoutParams(lp);
        return et;
    }

    private void switchProvider(String provider, boolean fillDefaults) {
        selectedProvider = "anthropic".equals(provider) ? "anthropic" : "openai";
        boolean isAnthropic = "anthropic".equals(selectedProvider);
        openaiBtn.setBackground(roundBg(!isAnthropic ? theme.accent : theme.surface, 8, theme.border, isAnthropic ? 1 : 0));
        openaiBtn.setTextColor(!isAnthropic ? theme.bg : theme.text);
        openaiBtn.setTypeface(!isAnthropic ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);

        anthropicBtn.setBackground(roundBg(isAnthropic ? theme.accent : theme.surface, 8, theme.border, !isAnthropic ? 1 : 0));
        anthropicBtn.setTextColor(isAnthropic ? theme.bg : theme.text);
        anthropicBtn.setTypeface(isAnthropic ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);

        if (fillDefaults) {
            if (isAnthropic) {
                baseUrlEt.setText("https://api.anthropic.com/v1");
                modelEt.setText("claude-sonnet-4-20250514");
            } else {
                baseUrlEt.setText("https://api.openai.com/v1");
                modelEt.setText("gpt-4o-mini");
            }
        }
    }

    private void loadSaved() {
        SharedPreferences p = prefs(this);
        String prov = p.getString(KEY_PROVIDER, "openai");
        switchProvider(prov, false);
        baseUrlEt.setText(p.getString(KEY_BASE_URL, "anthropic".equals(prov) ? "https://api.anthropic.com/v1" : "https://api.openai.com/v1"));
        modelEt.setText(p.getString(KEY_MODEL, "anthropic".equals(prov) ? "claude-sonnet-4-20250514" : "gpt-4o-mini"));
        apiKeyEt.setText(p.getString(KEY_API_KEY, ""));
        ctxLinesEt.setText(String.valueOf(p.getInt(KEY_CTX_LINES, 50)));
        tempEt.setText(String.valueOf(p.getFloat(KEY_TEMP, 0.2f)));
        maxTokensEt.setText(String.valueOf(p.getInt(KEY_MAX_TOKENS, 2048)));
        sysPromptEt.setText(p.getString(KEY_SYS_PROMPT, ""));
    }

    private void saveConfig(boolean showToast) {
        int ctx = parseInt(ctxLinesEt.getText().toString(), 50, 0, 500);
        float temp = parseFloat(tempEt.getText().toString(), 0.2f, 0f, 2f);
        int maxTok = parseInt(maxTokensEt.getText().toString(), 2048, 64, 16384);
        prefs(this).edit()
                .putString(KEY_PROVIDER, selectedProvider)
                .putString(KEY_BASE_URL, baseUrlEt.getText().toString().trim())
                .putString(KEY_MODEL, modelEt.getText().toString().trim())
                .putString(KEY_API_KEY, apiKeyEt.getText().toString().trim())
                .putInt(KEY_CTX_LINES, ctx)
                .putFloat(KEY_TEMP, temp)
                .putInt(KEY_MAX_TOKENS, maxTok)
                .putString(KEY_SYS_PROMPT, sysPromptEt.getText().toString().trim())
                .apply();
        if (showToast) {
            Toast.makeText(this, "已保存 AI 配置 (" + selectedProvider + ")", Toast.LENGTH_SHORT).show();
            statusTv.setTextColor(theme.green);
            statusTv.setText("已保存：" + selectedProvider + " / " + modelEt.getText().toString().trim());
        }
    }

    private void testConnection() {
        saveConfig(false);
        statusTv.setTextColor(theme.accent);
        statusTv.setText("正在测试连通性...");
        final String prov = selectedProvider;
        final String url = baseUrlEt.getText().toString().trim();
        final String model = modelEt.getText().toString().trim();
        final String key = apiKeyEt.getText().toString().trim();
        final int tempX100 = Math.round(parseFloat(tempEt.getText().toString(), 0.2f, 0f, 2f) * 100f);
        final int maxTok = parseInt(maxTokensEt.getText().toString(), 2048, 64, 16384);
        final String sys = sysPromptEt.getText().toString().trim();
        executor.execute(() -> {
            String raw = NativeBridge.askAi(prov, url, model, key, tempX100, maxTok, sys, "Reply with exactly: OK", "Linux bash / sh");
            runOnUiThread(() -> {
                try {
                    JSONObject obj = new JSONObject(raw);
                    if (obj.optBoolean("ok", false)) {
                        statusTv.setTextColor(theme.green);
                        statusTv.setText("连接成功！响应：" + obj.optString("markdown", "OK").trim());
                    } else {
                        statusTv.setTextColor(theme.danger);
                        statusTv.setText("连接失败：" + obj.optString("error", "未知错误"));
                    }
                } catch (Exception e) {
                    statusTv.setTextColor(theme.danger);
                    statusTv.setText("解析响应失败：" + e.getMessage());
                }
            });
        });
    }

    private int parseInt(String s, int def, int min, int max) {
        try {
            int v = Integer.parseInt(s.trim());
            return Math.max(min, Math.min(max, v));
        } catch (Exception e) {
            return def;
        }
    }

    private float parseFloat(String s, float def, float min, float max) {
        try {
            float v = Float.parseFloat(s.trim());
            return Math.max(min, Math.min(max, v));
        } catch (Exception e) {
            return def;
        }
    }
}
