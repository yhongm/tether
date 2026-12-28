package dev.tether.terminal;

import android.content.Context;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Handler;
import android.os.Looper;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Full English built-in terminal keyboard with embedded common SSH commands,
 * sticky Shift / Ctrl / Alt modifiers, and a full ASCII symbol layer.
 */
public class BuiltInKeyboard extends LinearLayout {
    public interface Listener {
        void onSendBytes(byte[] bytes);
        void onSendText(String text);
        void onSwitchToSystemIme();
        void onHideKeyboard();
        boolean isCtrlSticky();
        boolean isAltSticky();
        void onToggleCtrl();
        void onToggleAlt();
    }

    // Embedded common commands: {label, payload}
    // Commands ending with '\r' execute immediately; ending with ' ' insert for editing args.
    private static final String[][] QUICK_COMMANDS = new String[][]{
            {"ls -la", "ls -la\r"},
            {"cd ..", "cd ..\r"},
            {"pwd", "pwd\r"},
            {"clear", "clear\r"},
            {"sudo ", "sudo "},
            {"cat ", "cat "},
            {"cd ", "cd "},
            {"vi ", "vi "},
            {"git status", "git status\r"},
            {"git pull", "git pull\r"},
            {"docker ps", "docker ps\r"},
            {"df -h", "df -h\r"},
            {"free -h", "free -h\r"},
            {"top", "top\r"},
            {"ip a", "ip a\r"},
            {"history", "history\r"},
            {"tmux ls", "tmux ls\r"},
            {"exit", "exit\r"},
    };

    // Always-visible common symbols row (optimized for vi / shell / CLI editing)
    private static final String[] COMMON_SYMBOLS = {
            "\"", "'", ":", ";", "/", "\\", "|", "-", "_", "=", "+",
            "$", "&", "*", "~", "`", "!", "?", "@", "#", "%", "^",
            "(", ")", "[", "]", "{", "}", "<", ">", ",", "."
    };

    private static final String[] NUM_LOWER = {"1", "2", "3", "4", "5", "6", "7", "8", "9", "0"};
    private static final String[] NUM_UPPER = {"!", "@", "#", "$", "%", "^", "&", "*", "(", ")"};
    private static final String[] ROW1 = {"q", "w", "e", "r", "t", "y", "u", "i", "o", "p"};
    private static final String[] ROW2 = {"a", "s", "d", "f", "g", "h", "j", "k", "l"};
    private static final String[] ROW3 = {"z", "x", "c", "v", "b", "n", "m"};

    private static final String[] SYM_ROW1 = {"`", "~", "!", "@", "#", "$", "%", "^", "&", "*"};
    private static final String[] SYM_ROW2 = {"(", ")", "_", "+", "-", "=", "[", "]", "{", "}"};
    private static final String[] SYM_ROW3 = {"\\", "|", ";", ":", "'", "\"", ",", ".", "<", ">"};

    private final Listener listener;
    private Themes.Palette theme;
    private boolean shiftOn = false;
    private boolean symMode = false;

    private final LinearLayout symStripRow;
    private final LinearLayout rowsContainer;
    private final List<TextView> modViews = new ArrayList<>();
    private final Handler repeatHandler = new Handler(Looper.getMainLooper());
    private TextView ctrlKey;
    private TextView altKey;
    private TextView shiftKey;
    private TextView symKey;

    public BuiltInKeyboard(Context ctx, Themes.Palette theme, Listener listener) {
        super(ctx);
        this.theme = theme;
        this.listener = listener;
        setOrientation(VERTICAL);
        setPadding(dp(3), dp(4), dp(3), dp(6));

        // Embedded common commands strip
        HorizontalScrollView cmdScroll = new HorizontalScrollView(ctx);
        cmdScroll.setHorizontalScrollBarEnabled(false);
        LinearLayout cmdRow = new LinearLayout(ctx);
        cmdRow.setOrientation(HORIZONTAL);
        cmdRow.setPadding(dp(2), dp(2), dp(2), dp(5));
        for (String[] pair : QUICK_COMMANDS) {
            final String label = pair[0];
            final String payload = pair[1];
            TextView chip = new TextView(ctx);
            chip.setText(label.trim());
            chip.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f);
            chip.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
            chip.setGravity(Gravity.CENTER);
            chip.setPadding(dp(9), dp(5), dp(9), dp(5));
            LayoutParams lp = new LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.rightMargin = dp(4);
            chip.setLayoutParams(lp);
            chip.setTag(payload);
            chip.setOnClickListener(v -> listener.onSendBytes(payload.getBytes(StandardCharsets.UTF_8)));
            cmdRow.addView(chip);
        }
        cmdScroll.addView(cmdRow);
        addView(cmdScroll);

        // Always-visible common symbols strip (e.g. " ' : ; / | - _ = $)
        HorizontalScrollView symScroll = new HorizontalScrollView(ctx);
        symScroll.setHorizontalScrollBarEnabled(false);
        symStripRow = new LinearLayout(ctx);
        symStripRow.setOrientation(HORIZONTAL);
        symStripRow.setPadding(dp(2), 0, dp(2), dp(4));
        for (String sym : COMMON_SYMBOLS) {
            final String s = sym;
            TextView key = new TextView(ctx);
            key.setText(s);
            key.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f);
            key.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
            key.setGravity(Gravity.CENTER);
            key.setMinimumWidth(dp(34));
            key.setPadding(dp(8), dp(5), dp(8), dp(5));
            LayoutParams lp = new LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(34));
            lp.rightMargin = dp(3);
            key.setLayoutParams(lp);
            key.setOnTouchListener((v, ev) -> {
                int act = ev.getActionMasked();
                if (act == MotionEvent.ACTION_DOWN) {
                    key.setAlpha(0.6f);
                    listener.onSendText(s);
                    return true;
                } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                    key.setAlpha(1.0f);
                    return true;
                }
                return true;
            });
            symStripRow.addView(key);
        }
        symScroll.addView(symStripRow);
        addView(symScroll);

        rowsContainer = new LinearLayout(ctx);
        rowsContainer.setOrientation(VERTICAL);
        addView(rowsContainer);

        applyTheme(theme);
    }

    public void applyTheme(Themes.Palette newTheme) {
        this.theme = newTheme;
        setBackgroundColor(theme.bar);
        // Refresh quick command chips
        if (getChildCount() > 0 && getChildAt(0) instanceof HorizontalScrollView) {
            HorizontalScrollView hsv = (HorizontalScrollView) getChildAt(0);
            if (hsv.getChildCount() > 0 && hsv.getChildAt(0) instanceof LinearLayout) {
                LinearLayout cmdRow = (LinearLayout) hsv.getChildAt(0);
                for (int i = 0; i < cmdRow.getChildCount(); i++) {
                    View child = cmdRow.getChildAt(i);
                    if (child instanceof TextView) {
                        TextView tv = (TextView) child;
                        String payload = (String) tv.getTag();
                        boolean execNow = payload != null && payload.endsWith("\r");
                        tv.setTextColor(execNow ? theme.green : theme.accent);
                        tv.setBackground(keyBg(theme.card, 6, theme.border));
                    }
                }
            }
        }
        for (int i = 0; i < symStripRow.getChildCount(); i++) {
            View child = symStripRow.getChildAt(i);
            if (child instanceof TextView) {
                TextView tv = (TextView) child;
                tv.setTextColor(theme.text);
                tv.setBackground(keyBg(theme.surface, 6, theme.border));
            }
        }
        rebuildRows();
    }

    public void refreshModifiers() {
        if (ctrlKey != null) styleModKey(ctrlKey, listener.isCtrlSticky());
        if (altKey != null) styleModKey(altKey, listener.isAltSticky());
        if (shiftKey != null) styleModKey(shiftKey, shiftOn);
        if (symKey != null) styleModKey(symKey, symMode);
    }

    private void rebuildRows() {
        rowsContainer.removeAllViews();
        modViews.clear();
        ctrlKey = null;
        altKey = null;
        shiftKey = null;
        symKey = null;

        if (symMode) {
            rowsContainer.addView(buildCharRow(SYM_ROW1, 0));
            rowsContainer.addView(buildCharRow(SYM_ROW2, 0));
            rowsContainer.addView(buildCharRow(SYM_ROW3, 0));
            LinearLayout r4 = newRow();
            r4.addView(makeKey("ABC", 1.5f, true, () -> {
                symMode = false;
                rebuildRows();
            }));
            r4.addView(makeCharKey("/", 1f));
            r4.addView(makeCharKey("?", 1f));
            r4.addView(makeCharKey("-", 1f));
            r4.addView(makeCharKey("_", 1f));
            r4.addView(makeCharKey("=", 1f));
            r4.addView(makeCharKey("$", 1f));
            r4.addView(makeRepeatKey("⌫", 1.5f, true, () -> listener.onSendBytes(new byte[]{0x7f})));
            rowsContainer.addView(r4);
        } else {
            rowsContainer.addView(buildCharRow(shiftOn ? NUM_UPPER : NUM_LOWER, 0));
            rowsContainer.addView(buildCharRow(shiftOn ? upperAll(ROW1) : ROW1, 0));
            LinearLayout r2 = buildCharRow(shiftOn ? upperAll(ROW2) : ROW2, dp(8));
            r2.addView(makeCharKey(shiftOn ? "\"" : "'", 1f));
            rowsContainer.addView(r2);

            LinearLayout r3 = newRow();
            shiftKey = makeKey("⇧", 1.4f, true, () -> {
                shiftOn = !shiftOn;
                rebuildRows();
            });
            r3.addView(shiftKey);
            for (String ch : (shiftOn ? upperAll(ROW3) : ROW3)) {
                r3.addView(makeCharKey(ch, 1f));
            }
            r3.addView(makeCharKey(shiftOn ? "_" : "-", 1f));
            r3.addView(makeRepeatKey("⌫", 1.4f, true, () -> listener.onSendBytes(new byte[]{0x7f})));
            rowsContainer.addView(r3);
        }

        // Bottom control row
        LinearLayout r5 = newRow();
        symKey = makeKey(symMode ? "ABC" : "SYM", 1.25f, true, () -> {
            symMode = !symMode;
            rebuildRows();
        });
        r5.addView(symKey);
        ctrlKey = makeKey("CTRL", 1.15f, true, () -> {
            listener.onToggleCtrl();
            refreshModifiers();
        });
        r5.addView(ctrlKey);
        altKey = makeKey("ALT", 1.0f, true, () -> {
            listener.onToggleAlt();
            refreshModifiers();
        });
        r5.addView(altKey);
        r5.addView(makeCharKey("/", 0.75f));
        r5.addView(makeKey("SPACE", 2.6f, false, () -> {
            listener.onSendText(" ");
            if (shiftOn) {
                shiftOn = false;
                rebuildRows();
            }
        }));
        r5.addView(makeCharKey(".", 0.75f));
        r5.addView(makeKey("系统", 1.15f, true, listener::onSwitchToSystemIme));
        r5.addView(makeEnterKey(1.35f));
        rowsContainer.addView(r5);

        refreshModifiers();
    }

    private LinearLayout buildCharRow(String[] chars, int sidePadPx) {
        LinearLayout row = newRow();
        if (sidePadPx > 0) row.setPadding(sidePadPx, 0, sidePadPx, 0);
        for (String ch : chars) {
            row.addView(makeCharKey(ch, 1f));
        }
        return row;
    }

    private LinearLayout newRow() {
        LinearLayout row = new LinearLayout(getContext());
        row.setOrientation(HORIZONTAL);
        LayoutParams lp = new LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(4);
        row.setLayoutParams(lp);
        return row;
    }

    private TextView makeCharKey(String ch, float weight) {
        return makeKey(ch, weight, false, () -> {
            listener.onSendText(ch);
            if (shiftOn && !symMode) {
                shiftOn = false;
                rebuildRows();
            }
        });
    }

    private TextView makeEnterKey(float weight) {
        TextView tv = new TextView(getContext());
        tv.setText("⏎");
        tv.setTextColor(theme.bg);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        tv.setGravity(Gravity.CENTER);
        tv.setBackground(keyBg(theme.accent, 6, theme.accent));
        LayoutParams lp = new LayoutParams(0, dp(38), weight);
        lp.leftMargin = dp(2);
        lp.rightMargin = dp(2);
        tv.setLayoutParams(lp);
        tv.setOnTouchListener((v, ev) -> {
            if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
                listener.onSendBytes(new byte[]{'\r'});
                return true;
            }
            return true;
        });
        return tv;
    }

    private TextView makeRepeatKey(String label, float weight, boolean isFunc, Runnable action) {
        TextView tv = new TextView(getContext());
        tv.setText(label);
        tv.setTextColor(isFunc ? theme.subtext : theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f);
        tv.setTypeface(isFunc ? Typeface.DEFAULT_BOLD : Typeface.MONOSPACE);
        tv.setGravity(Gravity.CENTER);
        int bgColor = isFunc ? theme.card : theme.surface;
        tv.setBackground(keyBg(bgColor, 6, theme.border));
        LayoutParams lp = new LayoutParams(0, dp(38), weight);
        lp.leftMargin = dp(2);
        lp.rightMargin = dp(2);
        tv.setLayoutParams(lp);

        final Runnable[] repeater = new Runnable[1];
        repeater[0] = () -> {
            action.run();
            repeatHandler.postDelayed(repeater[0], 55);
        };
        tv.setOnTouchListener((v, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                tv.setAlpha(0.65f);
                action.run();
                repeatHandler.removeCallbacks(repeater[0]);
                repeatHandler.postDelayed(repeater[0], 380);
                return true;
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                tv.setAlpha(1.0f);
                repeatHandler.removeCallbacks(repeater[0]);
                return true;
            }
            return true;
        });
        return tv;
    }

    private TextView makeKey(String label, float weight, boolean isFunc, Runnable action) {
        TextView tv = new TextView(getContext());
        tv.setText(label);
        tv.setTextColor(isFunc ? theme.subtext : theme.text);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, label.length() > 2 ? 11f : 15f);
        tv.setTypeface(isFunc ? Typeface.DEFAULT_BOLD : Typeface.MONOSPACE);
        tv.setGravity(Gravity.CENTER);
        int bgColor = isFunc ? theme.card : theme.surface;
        tv.setBackground(keyBg(bgColor, 6, theme.border));
        LayoutParams lp = new LayoutParams(0, dp(38), weight);
        lp.leftMargin = dp(2);
        lp.rightMargin = dp(2);
        tv.setLayoutParams(lp);

        tv.setOnTouchListener((v, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                tv.setAlpha(0.65f);
                action.run();
                return true;
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                tv.setAlpha(1.0f);
                return true;
            }
            return true;
        });
        if (isFunc) modViews.add(tv);
        return tv;
    }

    private void styleModKey(TextView tv, boolean active) {
        tv.setBackground(keyBg(active ? theme.accent : theme.card, 6, active ? theme.accent : theme.border));
        tv.setTextColor(active ? theme.bg : theme.subtext);
    }

    private GradientDrawable keyBg(int color, int radiusDp, int strokeColor) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        d.setStroke(1, strokeColor);
        return d;
    }

    private String[] upperAll(String[] src) {
        String[] out = new String[src.length];
        for (int i = 0; i < src.length; i++) out[i] = src[i].toUpperCase();
        return out;
    }

    private int dp(int v) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, v, getResources().getDisplayMetrics());
    }
}
