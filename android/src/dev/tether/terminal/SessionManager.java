package dev.tether.terminal;

import java.util.ArrayList;
import java.util.List;

/**
 * Keeps active SSH/local terminal sessions alive when switching between
 * TerminalActivity and MainActivity or juggling multiple remote hosts.
 */
public final class SessionManager {
    public static final class ActiveSession {
        public final long handle;
        public final String title;
        public final String mode;
        public final String host;
        public final int port;
        public final String user;
        public final String authType;
        public final String password;
        public final String keyPath;

        public ActiveSession(long handle, String title, String mode, String host, int port,
                             String user, String authType, String password, String keyPath) {
            this.handle = handle;
            this.title = title;
            this.mode = mode;
            this.host = host;
            this.port = port;
            this.user = user;
            this.authType = authType;
            this.password = password;
            this.keyPath = keyPath;
        }
    }

    private static final List<ActiveSession> SESSIONS = new ArrayList<>();

    private SessionManager() {}

    public static synchronized List<ActiveSession> list() {
        return new ArrayList<>(SESSIONS);
    }

    public static synchronized ActiveSession find(long handle) {
        for (ActiveSession s : SESSIONS) {
            if (s.handle == handle) return s;
        }
        return null;
    }

    public static synchronized void add(ActiveSession session) {
        removeRefOnly(session.handle);
        SESSIONS.add(session);
    }

    public static synchronized void removeRefOnly(long handle) {
        SESSIONS.removeIf(s -> s.handle == handle);
    }

    public static synchronized void closeAndRemove(long handle) {
        SESSIONS.removeIf(s -> s.handle == handle);
        if (handle != 0) {
            NativeBridge.close(handle);
        }
    }
}
