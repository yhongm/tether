package dev.tether.terminal;

import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Color;

public final class Themes {
    private static final String PREFS = "tether_prefs";
    private static final String KEY_THEME = "active_theme_id";

    public static final class Palette {
        public final String id;
        public final String name;
        public final int bg;
        public final int bar;
        public final int card;
        public final int surface;
        public final int border;
        public final int text;
        public final int subtext;
        public final int accent;
        public final int green;
        public final int danger;

        public Palette(String id, String name, int bg, int bar, int card, int surface,
                       int border, int text, int subtext, int accent, int green, int danger) {
            this.id = id;
            this.name = name;
            this.bg = bg;
            this.bar = bar;
            this.card = card;
            this.surface = surface;
            this.border = border;
            this.text = text;
            this.subtext = subtext;
            this.accent = accent;
            this.green = green;
            this.danger = danger;
        }
    }

    public static final Palette[] ALL = new Palette[]{
            new Palette("catppuccin_mocha", "Catppuccin Mocha",
                    Color.rgb(0x1E, 0x1E, 0x2E), Color.rgb(0x18, 0x18, 0x25),
                    Color.rgb(0x28, 0x2A, 0x3A), Color.rgb(0x31, 0x32, 0x44),
                    Color.rgb(0x45, 0x47, 0x5A), Color.rgb(0xCD, 0xD6, 0xF4),
                    Color.rgb(0xA6, 0xAD, 0xC8), Color.rgb(0x89, 0xB4, 0xFA),
                    Color.rgb(0xA6, 0xE3, 0xA1), Color.rgb(0xF3, 0x8B, 0xA8)),
            new Palette("tokyo_night", "Tokyo Night",
                    Color.rgb(0x1A, 0x1B, 0x26), Color.rgb(0x16, 0x16, 0x1E),
                    Color.rgb(0x24, 0x28, 0x3B), Color.rgb(0x29, 0x2E, 0x42),
                    Color.rgb(0x3B, 0x42, 0x61), Color.rgb(0xC0, 0xCA, 0xF5),
                    Color.rgb(0x9A, 0xA5, 0xCE), Color.rgb(0x7A, 0xA2, 0xF7),
                    Color.rgb(0x9E, 0xCE, 0x6A), Color.rgb(0xF7, 0x76, 0x8E)),
            new Palette("dracula", "Dracula",
                    Color.rgb(0x28, 0x2A, 0x36), Color.rgb(0x21, 0x22, 0x2C),
                    Color.rgb(0x34, 0x37, 0x46), Color.rgb(0x44, 0x47, 0x5A),
                    Color.rgb(0x62, 0x72, 0xA4), Color.rgb(0xF8, 0xF8, 0xF2),
                    Color.rgb(0xBD, 0x93, 0xF9), Color.rgb(0xFF, 0x79, 0xC6),
                    Color.rgb(0x50, 0xFA, 0x7B), Color.rgb(0xFF, 0x55, 0x55)),
            new Palette("gruvbox_dark", "Gruvbox Dark",
                    Color.rgb(0x28, 0x28, 0x28), Color.rgb(0x1D, 0x20, 0x21),
                    Color.rgb(0x32, 0x30, 0x2F), Color.rgb(0x3C, 0x38, 0x36),
                    Color.rgb(0x50, 0x49, 0x45), Color.rgb(0xEB, 0xDB, 0xB2),
                    Color.rgb(0xA8, 0x99, 0x84), Color.rgb(0xFA, 0xBD, 0x2F),
                    Color.rgb(0xB8, 0xBB, 0x26), Color.rgb(0xFB, 0x49, 0x34)),
            new Palette("nord", "Nord",
                    Color.rgb(0x2E, 0x34, 0x40), Color.rgb(0x24, 0x29, 0x33),
                    Color.rgb(0x3B, 0x42, 0x52), Color.rgb(0x43, 0x4C, 0x5E),
                    Color.rgb(0x4C, 0x56, 0x6A), Color.rgb(0xEC, 0xEF, 0xF4),
                    Color.rgb(0xD8, 0xDE, 0xE9), Color.rgb(0x88, 0xC0, 0xD0),
                    Color.rgb(0xA3, 0xBE, 0x8C), Color.rgb(0xBF, 0x61, 0x6A)),
            new Palette("one_dark", "One Dark",
                    Color.rgb(0x28, 0x2C, 0x34), Color.rgb(0x21, 0x25, 0x2B),
                    Color.rgb(0x2C, 0x31, 0x3A), Color.rgb(0x35, 0x3B, 0x45),
                    Color.rgb(0x4B, 0x52, 0x63), Color.rgb(0xAB, 0xB2, 0xBF),
                    Color.rgb(0x7F, 0x84, 0x8E), Color.rgb(0x61, 0xAF, 0xEF),
                    Color.rgb(0x98, 0xC3, 0x79), Color.rgb(0xE0, 0x6C, 0x75)),
            new Palette("solarized_dark", "Solarized Dark",
                    Color.rgb(0x00, 0x2B, 0x36), Color.rgb(0x00, 0x21, 0x2B),
                    Color.rgb(0x07, 0x36, 0x42), Color.rgb(0x0E, 0x43, 0x52),
                    Color.rgb(0x58, 0x6E, 0x75), Color.rgb(0xEE, 0xE8, 0xD5),
                    Color.rgb(0x93, 0xA1, 0xA1), Color.rgb(0x26, 0x8B, 0xD2),
                    Color.rgb(0x85, 0x99, 0x00), Color.rgb(0xDC, 0x32, 0x2F)),
            new Palette("catppuccin_latte", "Catppuccin Latte (亮色)",
                    Color.rgb(0xEF, 0xF1, 0xF5), Color.rgb(0xE6, 0xE9, 0xEF),
                    Color.rgb(0xFF, 0xFF, 0xFF), Color.rgb(0xCC, 0xD0, 0xDA),
                    Color.rgb(0xBC, 0xC0, 0xCC), Color.rgb(0x4C, 0x4F, 0x69),
                    Color.rgb(0x6C, 0x6F, 0x85), Color.rgb(0x1E, 0x66, 0xF5),
                    Color.rgb(0x40, 0xA0, 0x2B), Color.rgb(0xD2, 0x0F, 0x39)),
    };

    private Themes() {}

    public static Palette current(Context ctx) {
        SharedPreferences sp = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String id = sp.getString(KEY_THEME, ALL[0].id);
        for (Palette p : ALL) {
            if (p.id.equals(id)) return p;
        }
        return ALL[0];
    }

    public static void save(Context ctx, String id) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putString(KEY_THEME, id)
                .apply();
    }

    public static int currentIndex(Context ctx) {
        Palette cur = current(ctx);
        for (int i = 0; i < ALL.length; i++) {
            if (ALL[i].id.equals(cur.id)) return i;
        }
        return 0;
    }
}
