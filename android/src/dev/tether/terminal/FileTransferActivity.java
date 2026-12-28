package dev.tether.terminal;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.OpenableColumns;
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

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public class FileTransferActivity extends Activity {
    private static final int REQ_PICK_UPLOAD = 1001;

    private long sessionHandle = 0;
    private String currentPath = "~";
    private Themes.Palette theme;
    private TextView pathView;
    private TextView statusView;
    private LinearLayout listContainer;
    private final ExecutorService executor = Executors.newSingleThreadExecutor();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        theme = Themes.current(this);
        sessionHandle = getIntent().getLongExtra("handle", 0);
        String title = getIntent().getStringExtra("title");
        if (title == null) title = "SFTP 文件传输";

        setContentView(buildRoot(title));
        loadDir("~");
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

    private View buildRoot(String titleText) {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(theme.bg);

        // Top bar
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(theme.bar);
        topBar.setPadding(dp(8), dp(8), dp(12), dp(8));

        Button backBtn = makePill("← 返回", theme.text, theme.surface);
        backBtn.setOnClickListener(v -> finish());
        topBar.addView(backBtn);

        TextView title = new TextView(this);
        title.setText("文件 · " + titleText);
        title.setTextColor(theme.text);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setSingleLine(true);
        LinearLayout.LayoutParams tLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        tLp.leftMargin = dp(10);
        title.setLayoutParams(tLp);
        topBar.addView(title);

        statusView = new TextView(this);
        statusView.setText("就绪");
        statusView.setTextColor(theme.green);
        statusView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        topBar.addView(statusView);

        root.addView(topBar);

        // Path bar
        LinearLayout pathBar = new LinearLayout(this);
        pathBar.setOrientation(LinearLayout.HORIZONTAL);
        pathBar.setGravity(Gravity.CENTER_VERTICAL);
        pathBar.setPadding(dp(10), dp(8), dp(10), dp(6));

        pathView = new TextView(this);
        pathView.setText(currentPath);
        pathView.setTextColor(theme.accent);
        pathView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        pathView.setTypeface(Typeface.MONOSPACE);
        pathView.setSingleLine(true);
        pathView.setBackground(roundBg(theme.card, 8, theme.border, 1));
        pathView.setPadding(dp(10), dp(7), dp(10), dp(7));
        LinearLayout.LayoutParams pLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        pLp.rightMargin = dp(8);
        pathView.setLayoutParams(pLp);
        pathView.setOnClickListener(v -> showJumpDialog());
        pathBar.addView(pathView);

        Button goBtn = makePill("跳转", theme.text, theme.surface);
        goBtn.setOnClickListener(v -> showJumpDialog());
        pathBar.addView(goBtn);

        root.addView(pathBar);

        // Action row
        LinearLayout actionRow = new LinearLayout(this);
        actionRow.setOrientation(LinearLayout.HORIZONTAL);
        actionRow.setPadding(dp(10), 0, dp(10), dp(8));

        actionRow.addView(makeActionBtn("上级", () -> loadDir(parentPath(currentPath))));
        actionRow.addView(makeActionBtn("刷新", () -> loadDir(currentPath)));
        actionRow.addView(makeActionBtn("+ 目录", this::showMkdirDialog));
        Button uploadBtn = makeActionBtn("上传", this::pickFileToUpload);
        uploadBtn.setBackground(roundBg(theme.accent, 8, 0, 0));
        uploadBtn.setTextColor(theme.bg);
        actionRow.addView(uploadBtn);

        root.addView(actionRow);

        // Divider
        View div = new View(this);
        div.setBackgroundColor(theme.border);
        div.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1));
        root.addView(div);

        // File list
        ScrollView sv = new ScrollView(this);
        sv.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        listContainer = new LinearLayout(this);
        listContainer.setOrientation(LinearLayout.VERTICAL);
        listContainer.setPadding(dp(10), dp(8), dp(10), dp(14));
        sv.addView(listContainer);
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

    private Button makePill(String label, int fg, int bg) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(fg);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        b.setBackground(roundBg(bg, 8, 0, 0));
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setPadding(dp(10), dp(6), dp(10), dp(6));
        return b;
    }

    private Button makeActionBtn(String label, Runnable action) {
        Button b = makePill(label, theme.text, theme.surface);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp.rightMargin = dp(6);
        b.setLayoutParams(lp);
        b.setOnClickListener(v -> action.run());
        return b;
    }

    private void setStatus(String text, int color) {
        runOnUiThread(() -> {
            statusView.setText(text);
            statusView.setTextColor(color);
        });
    }

    private void loadDir(String path) {
        if (sessionHandle == 0) {
            setStatus("会话无效", theme.danger);
            return;
        }
        setStatus("加载中...", theme.accent);
        executor.execute(() -> {
            String resp = NativeBridge.sftpList(sessionHandle, path);
            runOnUiThread(() -> {
                if (resp == null || resp.startsWith("error:")) {
                    String err = resp == null ? "未知错误" : resp.substring(6);
                    setStatus("失败", theme.danger);
                    listContainer.removeAllViews();
                    TextView tv = new TextView(this);
                    tv.setText("读取目录失败：" + err);
                    tv.setTextColor(theme.danger);
                    tv.setPadding(dp(12), dp(20), dp(12), dp(20));
                    listContainer.addView(tv);
                    return;
                }
                try {
                    JSONObject rootObj = new JSONObject(resp);
                    currentPath = rootObj.optString("path", "/");
                    pathView.setText(currentPath);
                    JSONArray arr = rootObj.optJSONArray("entries");
                    listContainer.removeAllViews();
                    if (arr == null || arr.length() == 0) {
                        TextView empty = new TextView(this);
                        empty.setText("空目录");
                        empty.setTextColor(theme.subtext);
                        empty.setGravity(Gravity.CENTER);
                        empty.setPadding(dp(16), dp(32), dp(16), dp(32));
                        listContainer.addView(empty);
                        setStatus("0 项", theme.green);
                        return;
                    }
                    for (int i = 0; i < arr.length(); i++) {
                        JSONObject e = arr.optJSONObject(i);
                        if (e == null) continue;
                        String name = e.optString("name", "");
                        boolean isDir = e.optBoolean("isDir", false);
                        long size = e.optLong("size", 0);
                        listContainer.addView(buildEntryRow(name, isDir, size));
                    }
                    setStatus(arr.length() + " 项", theme.green);
                } catch (Exception ex) {
                    setStatus("解析失败", theme.danger);
                    Toast.makeText(this, "解析目录失败: " + ex.getMessage(), Toast.LENGTH_SHORT).show();
                }
            });
        });
    }

    private View buildEntryRow(String name, boolean isDir, long size) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setBackground(roundBg(theme.card, 10, theme.border, 1));
        row.setPadding(dp(12), dp(11), dp(12), dp(11));
        LinearLayout.LayoutParams rLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rLp.bottomMargin = dp(6);
        row.setLayoutParams(rLp);

        TextView icon = new TextView(this);
        icon.setText(isDir ? "DIR" : "FILE");
        icon.setTextColor(isDir ? theme.bg : theme.text);
        icon.setTextSize(TypedValue.COMPLEX_UNIT_SP, 9.5f);
        icon.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        icon.setBackground(roundBg(isDir ? theme.accent : theme.surface, 5, 0, 0));
        icon.setPadding(dp(6), dp(3), dp(6), dp(3));
        LinearLayout.LayoutParams iLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        iLp.rightMargin = dp(10);
        icon.setLayoutParams(iLp);
        row.addView(icon);

        TextView nameTv = new TextView(this);
        nameTv.setText(name);
        nameTv.setTextColor(theme.text);
        nameTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        nameTv.setTypeface(Typeface.MONOSPACE);
        nameTv.setSingleLine(true);
        nameTv.setLayoutParams(new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        row.addView(nameTv);

        TextView sizeTv = new TextView(this);
        sizeTv.setText(isDir ? "目录" : formatSize(size));
        sizeTv.setTextColor(theme.subtext);
        sizeTv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        row.addView(sizeTv);

        String fullPath = joinPath(currentPath, name);
        row.setOnClickListener(v -> {
            if (isDir) {
                loadDir(fullPath);
            } else {
                showEntryActions(name, fullPath, false);
            }
        });
        row.setOnLongClickListener(v -> {
            showEntryActions(name, fullPath, isDir);
            return true;
        });
        return row;
    }

    private void showEntryActions(String name, String fullPath, boolean isDir) {
        String[] options = isDir
                ? new String[]{"进入目录", "重命名", "删除目录"}
                : new String[]{"下载到手机", "重命名", "删除文件"};
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(name)
                .setItems(options, (d, which) -> {
                    if (isDir) {
                        if (which == 0) loadDir(fullPath);
                        else if (which == 1) showRenameDialog(name, fullPath);
                        else confirmDelete(name, fullPath, true);
                    } else {
                        if (which == 0) downloadFile(name, fullPath);
                        else if (which == 1) showRenameDialog(name, fullPath);
                        else confirmDelete(name, fullPath, false);
                    }
                })
                .show();
    }

    private void downloadFile(String name, String remotePath) {
        File base = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (base == null) base = getFilesDir();
        File dstDir = new File(base, "Tether");
        //noinspection ResultOfMethodCallIgnored
        dstDir.mkdirs();
        File dst = new File(dstDir, name);

        setStatus("下载中...", theme.accent);
        executor.execute(() -> {
            String resp = NativeBridge.sftpDownload(sessionHandle, remotePath, dst.getAbsolutePath());
            runOnUiThread(() -> {
                if ("ok".equals(resp)) {
                    setStatus("下载完成", theme.green);
                    Toast.makeText(this, "已下载至:\n" + dst.getAbsolutePath(), Toast.LENGTH_LONG).show();
                } else {
                    setStatus("下载失败", theme.danger);
                    Toast.makeText(this, "下载失败: " + (resp == null ? "" : resp), Toast.LENGTH_LONG).show();
                }
            });
        });
    }

    private void pickFileToUpload() {
        Intent it = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        it.addCategory(Intent.CATEGORY_OPENABLE);
        it.setType("*/*");
        startActivityForResult(it, REQ_PICK_UPLOAD);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_PICK_UPLOAD && resultCode == RESULT_OK && data != null && data.getData() != null) {
            Uri uri = data.getData();
            uploadFromUri(uri);
        }
    }

    private void uploadFromUri(Uri uri) {
        String displayName = queryDisplayName(uri);
        if (displayName == null || displayName.trim().isEmpty()) {
            displayName = "upload_" + System.currentTimeMillis();
        }
        final String fileName = displayName;
        final String remotePath = joinPath(currentPath, fileName);
        setStatus("上传中...", theme.accent);

        executor.execute(() -> {
            File tmp = new File(getCacheDir(), fileName);
            try (InputStream in = getContentResolver().openInputStream(uri);
                 FileOutputStream out = new FileOutputStream(tmp)) {
                if (in == null) throw new Exception("无法读取所选文件");
                byte[] buf = new byte[16384];
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                }
            } catch (Exception e) {
                runOnUiThread(() -> {
                    setStatus("上传失败", theme.danger);
                    Toast.makeText(this, "读取本地文件失败: " + e.getMessage(), Toast.LENGTH_LONG).show();
                });
                return;
            }

            String resp = NativeBridge.sftpUpload(sessionHandle, tmp.getAbsolutePath(), remotePath);
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();

            runOnUiThread(() -> {
                if ("ok".equals(resp)) {
                    setStatus("上传成功", theme.green);
                    Toast.makeText(this, "已上传: " + fileName, Toast.LENGTH_SHORT).show();
                    loadDir(currentPath);
                } else {
                    setStatus("上传失败", theme.danger);
                    Toast.makeText(this, "上传失败: " + (resp == null ? "" : resp), Toast.LENGTH_LONG).show();
                }
            });
        });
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

    private void showJumpDialog() {
        EditText et = new EditText(this);
        et.setText(currentPath);
        et.setSingleLine(true);
        et.setTypeface(Typeface.MONOSPACE);
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("跳转到远程目录")
                .setView(et)
                .setNegativeButton("取消", null)
                .setPositiveButton("跳转", (d, w) -> {
                    String p = et.getText().toString().trim();
                    if (!p.isEmpty()) loadDir(p);
                })
                .show();
    }

    private void showMkdirDialog() {
        EditText et = new EditText(this);
        et.setHint("新文件夹名称");
        et.setSingleLine(true);
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("新建目录")
                .setView(et)
                .setNegativeButton("取消", null)
                .setPositiveButton("创建", (d, w) -> {
                    String name = et.getText().toString().trim();
                    if (name.isEmpty()) return;
                    String target = joinPath(currentPath, name);
                    setStatus("创建中...", theme.accent);
                    executor.execute(() -> {
                        String resp = NativeBridge.sftpMkdir(sessionHandle, target);
                        runOnUiThread(() -> {
                            if ("ok".equals(resp)) {
                                loadDir(currentPath);
                            } else {
                                setStatus("创建失败", theme.danger);
                                Toast.makeText(this, "创建失败: " + resp, Toast.LENGTH_LONG).show();
                            }
                        });
                    });
                })
                .show();
    }

    private void showRenameDialog(String oldName, String oldPath) {
        EditText et = new EditText(this);
        et.setText(oldName);
        et.setSingleLine(true);
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("重命名")
                .setView(et)
                .setNegativeButton("取消", null)
                .setPositiveButton("确定", (d, w) -> {
                    String newName = et.getText().toString().trim();
                    if (newName.isEmpty() || newName.equals(oldName)) return;
                    String newPath = joinPath(parentPath(oldPath), newName);
                    setStatus("重命名中...", theme.accent);
                    executor.execute(() -> {
                        String resp = NativeBridge.sftpRename(sessionHandle, oldPath, newPath);
                        runOnUiThread(() -> {
                            if ("ok".equals(resp)) {
                                loadDir(currentPath);
                            } else {
                                setStatus("重命名失败", theme.danger);
                                Toast.makeText(this, "重命名失败: " + resp, Toast.LENGTH_LONG).show();
                            }
                        });
                    });
                })
                .show();
    }

    private void confirmDelete(String name, String fullPath, boolean isDir) {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("确认删除")
                .setMessage("确定删除「" + name + "」？" + (isDir ? "（仅支持删除空目录）" : ""))
                .setNegativeButton("取消", null)
                .setPositiveButton("删除", (d, w) -> {
                    setStatus("删除中...", theme.accent);
                    executor.execute(() -> {
                        String resp = NativeBridge.sftpDelete(sessionHandle, fullPath, isDir ? 1 : 0);
                        runOnUiThread(() -> {
                            if ("ok".equals(resp)) {
                                loadDir(currentPath);
                            } else {
                                setStatus("删除失败", theme.danger);
                                Toast.makeText(this, "删除失败: " + resp, Toast.LENGTH_LONG).show();
                            }
                        });
                    });
                })
                .show();
    }

    private static String joinPath(String base, String name) {
        if (base == null || base.isEmpty() || "/".equals(base)) {
            return "/" + name;
        }
        return base.endsWith("/") ? (base + name) : (base + "/" + name);
    }

    private static String parentPath(String path) {
        if (path == null || path.isEmpty() || "/".equals(path)) return "/";
        String trimmed = path.endsWith("/") ? path.substring(0, path.length() - 1) : path;
        int idx = trimmed.lastIndexOf('/');
        if (idx <= 0) return "/";
        return trimmed.substring(0, idx);
    }

    private static String formatSize(long bytes) {
        if (bytes < 1024) return bytes + " B";
        if (bytes < 1024 * 1024) return String.format("%.1f KB", bytes / 1024.0);
        if (bytes < 1024 * 1024 * 1024) return String.format("%.1f MB", bytes / (1024.0 * 1024.0));
        return String.format("%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0));
    }
}
