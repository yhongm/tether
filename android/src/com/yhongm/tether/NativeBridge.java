package com.yhongm.tether;

public final class NativeBridge {
    static {
        System.loadLibrary("tether_android");
    }

    private NativeBridge() {}

    public static native long connectSsh(
            String host, int port, String user, String password, int cols, int rows);

    public static native long connectSshKey(
            String host, int port, String user, String keyPath, int cols, int rows);

    public static native long connectLocal(int cols, int rows);

    public static native String getStatus(long handle);

    public static native void sendBytes(long handle, byte[] data);

    public static native void resize(long handle, int cols, int rows);

    public static native void scroll(long handle, int deltaLines);

    public static native byte[] snapshot(long handle);

    public static native void close(long handle);

    public static native String sftpList(long handle, String path);

    public static native String sftpDownload(long handle, String remotePath, String localPath);

    public static native String sftpUpload(long handle, String localPath, String remotePath);

    public static native String sftpMkdir(long handle, String remotePath);

    public static native String sftpDelete(long handle, String remotePath, int isDir);

    public static native String sftpRename(long handle, String oldPath, String newPath);

    public static native String askAi(
            String provider,
            String baseUrl,
            String model,
            String apiKey,
            int temperatureX100,
            int maxTokens,
            String systemPrompt,
            String prompt,
            String shellHint);

    public static native String renderMermaidJson(String source);
}
