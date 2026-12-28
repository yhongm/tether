package com.yhongm.tether;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.text.InputType;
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

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

public class MainActivity extends Activity {
    private static final String PREFS_NAME = "tether_connections";
    private static final String KEY_LIST = "ssh_list";
    private static final int REQ_PICK_KEY = 2001;

    // Catppuccin Mocha palette matching Tether desktop
    static final int COL_BG = Color.rgb(0x1E, 0x1E, 0x2E);
    static final int COL_CARD = Color.rgb(0x28, 0x2A, 0x3A);
    static final int COL_SURFACE = Color.rgb(0x31, 0x32, 0x44);
    static final int COL_BORDER = Color.rgb(0x45, 0x47, 0x5A);
    static final int COL_TEXT = Color.rgb(0xCD, 0xD6, 0xF4);
    static final int COL_SUBTEXT = Color.rgb(0xA6, 0xAD, 0xC8);
    static final int COL_ACCENT = Color.rgb(0x89, 0xB4, 0xFA);
    static final int COL_DANGER = Color.rgb(0xF3, 0x8B, 0xA8);
    static final int COL_GREEN = Color.rgb(0xA6, 0xE3, 0xA1);

    private LinearLayout listContainer;
    private JSONArray connections = new JSONArray();
    private Themes.Palette theme;
    private TextView pendingKeyPathView;
    private String pendingKeyPath = "";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        theme = Themes.current(this);
        loadConnections();
        setContentView(buildRootView());
        refreshList();
    }

    @Override
    protected void onResume() {
        super.onResume();
        Themes.Palette latest = Themes.current(this);
        if (theme != null && !latest.id.equals(theme.id)) {
            theme = latest;
            setContentView(buildRootView());
        }
        refreshList();
    }

    private int dp(int value) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics());
    }

    private GradientDrawable roundBg(int color, int radiusDp, int strokeColor, int strokeDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        if (strokeDp > 0) {
            d.setStroke(dp(strokeDp), strokeColor);
        }
        return d;
    }

    private View buildRootView() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(theme.bg);
        root.setPadding(dp(16), dp(20), dp(16), dp(16));

        // Header bar
        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams hLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        hLp.bottomMargin = dp(16);
        header.setLayoutParams(hLp);

        LinearLayout titleWrap = new LinearLayout(this);
        titleWrap.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams tLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        titleWrap.setLayoutParams(tLp);

        TextView title = new TextView(this);
        title.setText("Tether");
        title.setTextColor(theme.text);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 24);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        titleWrap.addView(title);

        TextView subtitle = new TextView(this);
        subtitle.setText("主题: " + theme.name);
        subtitle.setTextColor(theme.subtext);
        subtitle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        titleWrap.addView(subtitle);

        Button aiBtn = new Button(this);
        aiBtn.setText("AI");
        aiBtn.setAllCaps(false);
        aiBtn.setTextColor(theme.accent);
        aiBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        aiBtn.setBackground(roundBg(theme.surface, 10, theme.border, 1));
        aiBtn.setMinWidth(0);
        aiBtn.setMinimumWidth(0);
        aiBtn.setMinHeight(0);
        aiBtn.setMinimumHeight(0);
        aiBtn.setPadding(dp(10), dp(8), dp(10), dp(8));
        LinearLayout.LayoutParams aiLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        aiLp.rightMargin = dp(6);
        aiBtn.setLayoutParams(aiLp);
        aiBtn.setOnClickListener(v -> startActivity(new Intent(this, AiConfigActivity.class)));

        Button mdBtn = new Button(this);
        mdBtn.setText("MD");
        mdBtn.setAllCaps(false);
        mdBtn.setTextColor(theme.green);
        mdBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        mdBtn.setBackground(roundBg(theme.surface, 10, theme.border, 1));
        mdBtn.setMinWidth(0);
        mdBtn.setMinimumWidth(0);
        mdBtn.setMinHeight(0);
        mdBtn.setMinimumHeight(0);
        mdBtn.setPadding(dp(10), dp(8), dp(10), dp(8));
        LinearLayout.LayoutParams mdLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        mdLp.rightMargin = dp(6);
        mdBtn.setLayoutParams(mdLp);
        mdBtn.setOnClickListener(v -> startActivity(new Intent(this, MarkdownPreviewActivity.class)));

        Button themeBtn = new Button(this);
        themeBtn.setText("主题");
        themeBtn.setAllCaps(false);
        themeBtn.setTextColor(theme.accent);
        themeBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        themeBtn.setBackground(roundBg(theme.surface, 10, theme.border, 1));
        themeBtn.setMinWidth(0);
        themeBtn.setMinimumWidth(0);
        themeBtn.setMinHeight(0);
        themeBtn.setMinimumHeight(0);
        themeBtn.setPadding(dp(10), dp(8), dp(10), dp(8));
        LinearLayout.LayoutParams tbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        tbLp.rightMargin = dp(6);
        themeBtn.setLayoutParams(tbLp);
        themeBtn.setOnClickListener(v -> showThemePicker());

        Button addBtn = new Button(this);
        addBtn.setText("+ SSH");
        addBtn.setAllCaps(false);
        addBtn.setTextColor(theme.bg);
        addBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        addBtn.setTypeface(Typeface.DEFAULT_BOLD);
        addBtn.setBackground(roundBg(theme.accent, 10, 0, 0));
        addBtn.setMinWidth(0);
        addBtn.setMinimumWidth(0);
        addBtn.setMinHeight(0);
        addBtn.setMinimumHeight(0);
        addBtn.setPadding(dp(12), dp(8), dp(12), dp(8));
        addBtn.setOnClickListener(v -> showSshDialog(-1, null));

        header.addView(titleWrap);
        header.addView(aiBtn);
        header.addView(mdBtn);
        header.addView(themeBtn);
        header.addView(addBtn);
        root.addView(header);

        // Scrollable connection list
        ScrollView scroll = new ScrollView(this);
        LinearLayout.LayoutParams sLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        scroll.setLayoutParams(sLp);

        listContainer = new LinearLayout(this);
        listContainer.setOrientation(LinearLayout.VERTICAL);
        scroll.addView(listContainer);
        root.addView(scroll);

        final int baseL = dp(16);
        final int baseT = dp(16);
        final int baseR = dp(16);
        final int baseB = dp(16);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                Insets ime = insets.getInsets(WindowInsets.Type.ime());
                v.setPadding(
                        baseL + bars.left,
                        baseT + bars.top,
                        baseR + bars.right,
                        baseB + Math.max(bars.bottom, ime.bottom));
            } else {
                v.setPadding(
                        baseL + insets.getSystemWindowInsetLeft(),
                        baseT + insets.getSystemWindowInsetTop(),
                        baseR + insets.getSystemWindowInsetRight(),
                        baseB + insets.getSystemWindowInsetBottom());
            }
            return insets;
        });
        root.requestApplyInsets();
        return root;
    }

    private void refreshList() {
        listContainer.removeAllViews();

        // Section: Active background sessions (keep-alive multi-tab)
        java.util.List<SessionManager.ActiveSession> active = SessionManager.list();
        if (!active.isEmpty()) {
            TextView actLabel = new TextView(this);
            actLabel.setText("运行中的会话 (" + active.size() + ")");
            actLabel.setTextColor(theme.green);
            actLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
            actLabel.setTypeface(Typeface.DEFAULT_BOLD);
            LinearLayout.LayoutParams aLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            aLp.bottomMargin = dp(6);
            actLabel.setLayoutParams(aLp);
            listContainer.addView(actLabel);

            HorizontalScrollView hScroll = new HorizontalScrollView(this);
            hScroll.setHorizontalScrollBarEnabled(false);
            LinearLayout.LayoutParams hsLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            hsLp.bottomMargin = dp(14);
            hScroll.setLayoutParams(hsLp);

            LinearLayout chipRow = new LinearLayout(this);
            chipRow.setOrientation(LinearLayout.HORIZONTAL);
            for (SessionManager.ActiveSession s : active) {
                LinearLayout pill = new LinearLayout(this);
                pill.setOrientation(LinearLayout.HORIZONTAL);
                pill.setGravity(Gravity.CENTER_VERTICAL);
                pill.setBackground(roundBg(theme.card, 10, theme.green, 1));
                pill.setPadding(dp(12), dp(8), dp(8), dp(8));
                LinearLayout.LayoutParams pLp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                pLp.rightMargin = dp(8);
                pill.setLayoutParams(pLp);

                TextView label = new TextView(this);
                label.setText(s.title);
                label.setTextColor(theme.text);
                label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
                label.setTypeface(Typeface.DEFAULT_BOLD);
                pill.addView(label);

                TextView closeX = new TextView(this);
                closeX.setText("  ×");
                closeX.setTextColor(theme.danger);
                closeX.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
                closeX.setTypeface(Typeface.DEFAULT_BOLD);
                closeX.setOnClickListener(v -> {
                    SessionManager.closeAndRemove(s.handle);
                    refreshList();
                });
                pill.addView(closeX);

                pill.setOnClickListener(v -> reopenActiveSession(s));
                chipRow.addView(pill);
            }
            hScroll.addView(chipRow);
            listContainer.addView(hScroll);
        }

        // Section: Local Shell quick entry
        TextView localLabel = new TextView(this);
        localLabel.setText("本地终端");
        localLabel.setTextColor(theme.subtext);
        localLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams lLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lLp.bottomMargin = dp(6);
        localLabel.setLayoutParams(lLp);
        listContainer.addView(localLabel);

        listContainer.addView(buildConnectionCard(
                "Local Shell",
                "/system/bin/sh",
                true,
                () -> openLocalTerminal(),
                null,
                null));

        // Section: SSH list
        TextView sshLabel = new TextView(this);
        sshLabel.setText("SSH 远程主机 (" + connections.length() + ")");
        sshLabel.setTextColor(theme.subtext);
        sshLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams sLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        sLp.topMargin = dp(18);
        sLp.bottomMargin = dp(6);
        sshLabel.setLayoutParams(sLp);
        listContainer.addView(sshLabel);

        if (connections.length() == 0) {
            TextView empty = new TextView(this);
            empty.setText("暂无 SSH 远程终端\n点击右上角「+ SSH」新建连接");
            empty.setTextColor(theme.subtext);
            empty.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
            empty.setGravity(Gravity.CENTER);
            empty.setPadding(dp(20), dp(36), dp(20), dp(36));
            empty.setBackground(roundBg(theme.card, 12, theme.border, 1));
            listContainer.addView(empty);
            return;
        }

        for (int i = 0; i < connections.length(); i++) {
            final int idx = i;
            JSONObject obj = connections.optJSONObject(i);
            if (obj == null) continue;
            String name = obj.optString("name", "");
            String host = obj.optString("host", "");
            int port = obj.optInt("port", 22);
            String user = obj.optString("user", "root");
            String authType = obj.optString("authType", "password");
            String password = obj.optString("password", "");
            String keyPath = obj.optString("keyPath", "");
            String displayTitle = name.isEmpty() ? (user + "@" + host) : name;
            String displaySub = user + "@" + host + ":" + port + ("key".equals(authType) ? " [KEY]" : "");

            listContainer.addView(buildConnectionCard(
                    displayTitle,
                    displaySub,
                    false,
                    () -> openSshTerminal(displayTitle, host, port, user, authType, password, keyPath),
                    () -> showSshDialog(idx, obj),
                    () -> confirmDelete(idx, displayTitle)));
        }
    }

    private View buildConnectionCard(
            String titleText,
            String subText,
            boolean isLocal,
            Runnable onTap,
            Runnable onEdit,
            Runnable onDelete) {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.HORIZONTAL);
        card.setGravity(Gravity.CENTER_VERTICAL);
        card.setBackground(roundBg(theme.card, 12, theme.border, 1));
        card.setPadding(dp(14), dp(14), dp(12), dp(14));
        LinearLayout.LayoutParams cLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cLp.bottomMargin = dp(10);
        card.setLayoutParams(cLp);

        // Status dot
        View dot = new View(this);
        dot.setBackground(roundBg(isLocal ? theme.green : theme.accent, 5, 0, 0));
        LinearLayout.LayoutParams dLp = new LinearLayout.LayoutParams(dp(10), dp(10));
        dLp.rightMargin = dp(12);
        dot.setLayoutParams(dLp);
        card.addView(dot);

        // Texts
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setLayoutParams(new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView t = new TextView(this);
        t.setText(titleText);
        t.setTextColor(theme.text);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        col.addView(t);

        TextView s = new TextView(this);
        s.setText(subText);
        s.setTextColor(theme.subtext);
        s.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        s.setTypeface(Typeface.MONOSPACE);
        col.addView(s);
        card.addView(col);

        if (onEdit != null) {
            Button edit = new Button(this);
            edit.setText("编辑");
            edit.setAllCaps(false);
            edit.setTextColor(theme.accent);
            edit.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
            edit.setBackground(roundBg(theme.surface, 8, 0, 0));
            edit.setMinWidth(0);
            edit.setMinimumWidth(0);
            edit.setPadding(dp(10), dp(6), dp(10), dp(6));
            LinearLayout.LayoutParams eLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            eLp.rightMargin = dp(6);
            edit.setLayoutParams(eLp);
            edit.setOnClickListener(v -> onEdit.run());
            card.addView(edit);
        }

        if (onDelete != null) {
            Button del = new Button(this);
            del.setText("删除");
            del.setAllCaps(false);
            del.setTextColor(theme.danger);
            del.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
            del.setBackground(roundBg(theme.surface, 8, 0, 0));
            del.setMinWidth(0);
            del.setMinimumWidth(0);
            del.setPadding(dp(10), dp(6), dp(10), dp(6));
            del.setOnClickListener(v -> onDelete.run());
            card.addView(del);
        }

        card.setOnClickListener(v -> onTap.run());
        return card;
    }

    private EditText makeInput(String hint, int inputType, String initial) {
        EditText et = new EditText(this);
        et.setHint(hint);
        et.setHintTextColor(COL_SUBTEXT);
        et.setTextColor(COL_TEXT);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        et.setInputType(inputType);
        et.setSingleLine(true);
        et.setBackground(roundBg(COL_SURFACE, 8, COL_BORDER, 1));
        et.setPadding(dp(12), dp(10), dp(12), dp(10));
        if (initial != null) et.setText(initial);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(10);
        et.setLayoutParams(lp);
        return et;
    }

    private void showSshDialog(int editIndex, JSONObject existing) {
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setPadding(dp(18), dp(12), dp(18), dp(4));
        form.setBackgroundColor(COL_CARD);

        EditText nameEt = makeInput("名称（可选，如 生产服务器）", InputType.TYPE_CLASS_TEXT,
                existing != null ? existing.optString("name", "") : "");
        EditText hostEt = makeInput("主机 / IP（如 192.168.1.10）", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI,
                existing != null ? existing.optString("host", "") : "");
        EditText portEt = makeInput("端口（默认 22）", InputType.TYPE_CLASS_NUMBER,
                existing != null ? String.valueOf(existing.optInt("port", 22)) : "22");
        EditText userEt = makeInput("用户名（如 root / ubuntu）", InputType.TYPE_CLASS_TEXT,
                existing != null ? existing.optString("user", "root") : "root");
        EditText passEt = makeInput("密码", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD,
                existing != null ? existing.optString("password", "") : "");

        // Quick host preset templates
        TextView presetLabel = new TextView(this);
        presetLabel.setText("快速模板（点击填充用户名与端口）：");
        presetLabel.setTextColor(COL_SUBTEXT);
        presetLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams plLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        plLp.bottomMargin = dp(6);
        presetLabel.setLayoutParams(plLp);
        form.addView(presetLabel);

        HorizontalScrollView presetScroll = new HorizontalScrollView(this);
        presetScroll.setHorizontalScrollBarEnabled(false);
        LinearLayout.LayoutParams psLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        psLp.bottomMargin = dp(10);
        presetScroll.setLayoutParams(psLp);
        LinearLayout presetRow = new LinearLayout(this);
        presetRow.setOrientation(LinearLayout.HORIZONTAL);
        String[][] hostPresets = new String[][]{
                {"Ubuntu", "ubuntu", "22"},
                {"Root", "root", "22"},
                {"Debian", "debian", "22"},
                {"CentOS", "centos", "22"},
                {"Termux", "u0_a1", "8022"},
                {"NAS", "admin", "22"},
                {"自定义 2222", "root", "2222"},
        };
        for (String[] p : hostPresets) {
            Button chip = new Button(this);
            chip.setText(p[0]);
            chip.setAllCaps(false);
            chip.setTextColor(COL_ACCENT);
            chip.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
            chip.setBackground(roundBg(COL_SURFACE, 8, COL_BORDER, 1));
            chip.setMinWidth(0);
            chip.setMinimumWidth(0);
            chip.setMinHeight(0);
            chip.setMinimumHeight(0);
            chip.setPadding(dp(10), dp(6), dp(10), dp(6));
            LinearLayout.LayoutParams cpLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            cpLp.rightMargin = dp(6);
            chip.setLayoutParams(cpLp);
            chip.setOnClickListener(v -> {
                if (nameEt.getText().toString().trim().isEmpty()) nameEt.setText(p[0] + " 服务器");
                userEt.setText(p[1]);
                portEt.setText(p[2]);
            });
            presetRow.addView(chip);
        }
        presetScroll.addView(presetRow);
        form.addView(presetScroll);

        String existingAuth = existing != null ? existing.optString("authType", "password") : "password";
        String existingKeyPath = existing != null ? existing.optString("keyPath", "") : "";
        final boolean[] useKey = new boolean[]{"key".equals(existingAuth)};
        pendingKeyPath = existingKeyPath;

        // Auth type toggle: Password / Private Key
        LinearLayout authRow = new LinearLayout(this);
        authRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams arLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        arLp.bottomMargin = dp(8);
        authRow.setLayoutParams(arLp);

        Button pwTab = new Button(this);
        pwTab.setText("密码登录");
        pwTab.setAllCaps(false);
        pwTab.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams tabLp1 = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tabLp1.rightMargin = dp(6);
        pwTab.setLayoutParams(tabLp1);

        Button keyTab = new Button(this);
        keyTab.setText("私钥文件");
        keyTab.setAllCaps(false);
        keyTab.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        keyTab.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        authRow.addView(pwTab);
        authRow.addView(keyTab);

        LinearLayout keyBox = new LinearLayout(this);
        keyBox.setOrientation(LinearLayout.HORIZONTAL);
        keyBox.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams kbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        kbLp.bottomMargin = dp(10);
        keyBox.setLayoutParams(kbLp);

        pendingKeyPathView = new TextView(this);
        pendingKeyPathView.setText(pendingKeyPath.isEmpty() ? "未选择私钥文件" : new File(pendingKeyPath).getName());
        pendingKeyPathView.setTextColor(theme.subtext);
        pendingKeyPathView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        pendingKeyPathView.setSingleLine(true);
        pendingKeyPathView.setBackground(roundBg(theme.surface, 8, theme.border, 1));
        pendingKeyPathView.setPadding(dp(10), dp(10), dp(10), dp(10));
        LinearLayout.LayoutParams kpLp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        kpLp.rightMargin = dp(6);
        pendingKeyPathView.setLayoutParams(kpLp);

        Button pickKeyBtn = new Button(this);
        pickKeyBtn.setText("选择私钥");
        pickKeyBtn.setAllCaps(false);
        pickKeyBtn.setTextColor(theme.bg);
        pickKeyBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        pickKeyBtn.setBackground(roundBg(theme.accent, 8, 0, 0));
        pickKeyBtn.setPadding(dp(12), dp(8), dp(12), dp(8));
        pickKeyBtn.setOnClickListener(v -> {
            Intent it = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            it.addCategory(Intent.CATEGORY_OPENABLE);
            it.setType("*/*");
            startActivityForResult(it, REQ_PICK_KEY);
        });
        keyBox.addView(pendingKeyPathView);
        keyBox.addView(pickKeyBtn);

        Runnable syncAuthUi = () -> {
            pwTab.setBackground(roundBg(!useKey[0] ? theme.accent : theme.surface, 8, theme.border, 1));
            pwTab.setTextColor(!useKey[0] ? theme.bg : theme.text);
            keyTab.setBackground(roundBg(useKey[0] ? theme.accent : theme.surface, 8, theme.border, 1));
            keyTab.setTextColor(useKey[0] ? theme.bg : theme.text);
            passEt.setVisibility(useKey[0] ? View.GONE : View.VISIBLE);
            keyBox.setVisibility(useKey[0] ? View.VISIBLE : View.GONE);
        };
        pwTab.setOnClickListener(v -> {
            useKey[0] = false;
            syncAuthUi.run();
        });
        keyTab.setOnClickListener(v -> {
            useKey[0] = true;
            syncAuthUi.run();
        });
        syncAuthUi.run();

        form.addView(nameEt);
        form.addView(hostEt);
        form.addView(portEt);
        form.addView(userEt);
        form.addView(authRow);
        form.addView(passEt);
        form.addView(keyBox);

        AlertDialog dialog = new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(editIndex >= 0 ? "编辑 SSH 远程终端" : "添加 SSH 远程终端")
                .setView(form)
                .setNegativeButton("取消", null)
                .setNeutralButton("仅保存", null)
                .setPositiveButton("保存并连接", null)
                .create();

        dialog.setOnShowListener(d -> {
            Button saveOnly = dialog.getButton(AlertDialog.BUTTON_NEUTRAL);
            Button saveConnect = dialog.getButton(AlertDialog.BUTTON_POSITIVE);
            View.OnClickListener handler = v -> {
                String host = hostEt.getText().toString().trim();
                String user = userEt.getText().toString().trim();
                String password = passEt.getText().toString();
                String name = nameEt.getText().toString().trim();
                String portStr = portEt.getText().toString().trim();
                int port = 22;
                try {
                    if (!portStr.isEmpty()) port = Integer.parseInt(portStr);
                } catch (NumberFormatException ignored) {}
                if (port < 1 || port > 65535) port = 22;

                if (host.isEmpty()) {
                    Toast.makeText(this, "请填写主机或 IP 地址", Toast.LENGTH_SHORT).show();
                    return;
                }
                if (user.isEmpty()) user = "root";
                String authType = useKey[0] ? "key" : "password";
                String keyPath = useKey[0] ? pendingKeyPath : "";
                if (useKey[0] && keyPath.isEmpty()) {
                    Toast.makeText(this, "请选择私钥文件", Toast.LENGTH_SHORT).show();
                    return;
                }

                try {
                    JSONObject item = new JSONObject();
                    item.put("name", name);
                    item.put("host", host);
                    item.put("port", port);
                    item.put("user", user);
                    item.put("authType", authType);
                    item.put("password", useKey[0] ? "" : password);
                    item.put("keyPath", keyPath);
                    if (editIndex >= 0 && editIndex < connections.length()) {
                        connections.put(editIndex, item);
                    } else {
                        connections.put(item);
                    }
                    saveConnections();
                    refreshList();
                    dialog.dismiss();

                    if (v == saveConnect) {
                        String title = name.isEmpty() ? (user + "@" + host) : name;
                        openSshTerminal(title, host, port, user, authType, useKey[0] ? "" : password, keyPath);
                    }
                } catch (Exception e) {
                    Toast.makeText(this, "保存失败: " + e.getMessage(), Toast.LENGTH_SHORT).show();
                }
            };
            saveOnly.setOnClickListener(handler);
            saveConnect.setOnClickListener(handler);
        });
        dialog.show();
    }

    private void showThemePicker() {
        String[] names = new String[Themes.ALL.length];
        for (int i = 0; i < Themes.ALL.length; i++) {
            names[i] = Themes.ALL[i].name;
        }
        int checked = Themes.currentIndex(this);
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("选择主题（" + Themes.ALL.length + " 套）")
                .setSingleChoiceItems(names, checked, (dialog, which) -> {
                    Themes.Palette chosen = Themes.ALL[which];
                    Themes.save(this, chosen.id);
                    theme = chosen;
                    setContentView(buildRootView());
                    refreshList();
                    dialog.dismiss();
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void confirmDelete(int index, String label) {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("删除连接")
                .setMessage("确定删除「" + label + "」？")
                .setNegativeButton("取消", null)
                .setPositiveButton("删除", (d, w) -> {
                    JSONArray next = new JSONArray();
                    for (int i = 0; i < connections.length(); i++) {
                        if (i != index) {
                            next.put(connections.opt(i));
                        }
                    }
                    connections = next;
                    saveConnections();
                    refreshList();
                })
                .show();
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_PICK_KEY && resultCode == RESULT_OK && data != null && data.getData() != null) {
            Uri uri = data.getData();
            String name = queryDisplayName(uri);
            if (name == null || name.trim().isEmpty()) {
                name = "id_key_" + System.currentTimeMillis();
            }
            File dir = new File(getFilesDir(), "keys");
            //noinspection ResultOfMethodCallIgnored
            dir.mkdirs();
            File dst = new File(dir, name);
            try (InputStream in = getContentResolver().openInputStream(uri);
                 FileOutputStream out = new FileOutputStream(dst)) {
                if (in == null) throw new Exception("无法读取所选私钥");
                byte[] buf = new byte[8192];
                int n;
                while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                //noinspection ResultOfMethodCallIgnored
                dst.setReadable(false, false);
                //noinspection ResultOfMethodCallIgnored
                dst.setReadable(true, true);
                pendingKeyPath = dst.getAbsolutePath();
                if (pendingKeyPathView != null) {
                    pendingKeyPathView.setText(name);
                    pendingKeyPathView.setTextColor(theme.green);
                }
                Toast.makeText(this, "已导入私钥: " + name, Toast.LENGTH_SHORT).show();
            } catch (Exception e) {
                Toast.makeText(this, "导入私钥失败: " + e.getMessage(), Toast.LENGTH_LONG).show();
            }
        }
    }

    private String queryDisplayName(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) return c.getString(idx);
            }
        } catch (Exception ignored) {}
        return uri.getLastPathSegment();
    }

    private void reopenActiveSession(SessionManager.ActiveSession s) {
        Intent it = new Intent(this, TerminalActivity.class);
        it.putExtra("existingHandle", s.handle);
        it.putExtra("mode", s.mode);
        it.putExtra("title", s.title);
        it.putExtra("host", s.host);
        it.putExtra("port", s.port);
        it.putExtra("user", s.user);
        it.putExtra("authType", s.authType);
        it.putExtra("password", s.password);
        it.putExtra("keyPath", s.keyPath);
        startActivity(it);
    }

    private void openSshTerminal(String title, String host, int port, String user,
                                 String authType, String password, String keyPath) {
        Intent it = new Intent(this, TerminalActivity.class);
        it.putExtra("mode", "ssh");
        it.putExtra("title", title);
        it.putExtra("host", host);
        it.putExtra("port", port);
        it.putExtra("user", user);
        it.putExtra("authType", authType);
        it.putExtra("password", password);
        it.putExtra("keyPath", keyPath);
        startActivity(it);
    }

    private void openLocalTerminal() {
        Intent it = new Intent(this, TerminalActivity.class);
        it.putExtra("mode", "local");
        it.putExtra("title", "Local Shell");
        startActivity(it);
    }

    private void loadConnections() {
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String raw = prefs.getString(KEY_LIST, "[]");
        try {
            connections = new JSONArray(raw);
        } catch (Exception e) {
            connections = new JSONArray();
        }
    }

    private void saveConnections() {
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        prefs.edit().putString(KEY_LIST, connections.toString()).apply();
    }
}
