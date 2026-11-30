package com.stepx.companion.app;

import android.content.Context;
import android.graphics.BitmapFactory;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.concurrent.TimeUnit;
import javax.net.ssl.HttpsURLConnection;

/** Selected CC0 photographs from elementary/wallpapers. All file I/O runs on the caller's worker. */
final class WallpaperCatalog {
    private static final String BASE = "https://raw.githubusercontent.com/elementary/wallpapers/"
            + "e5d614c1ad9190c2b2568f88ee9614a787c686ed/backgrounds/";
    private static final Entry[] ENTRIES = {
        new Entry("ashim", "岩谷天光", "Ashim D’Silva", "Ashim%20DSilva.jpg", 3072, 2048, 1221365,
                "bf2fdee8ddab837f0d978801d451ebf5e6f9d82461af0ece37a28051d4a406c0"),
        new Entry("canazei", "卡纳泽伊山脊", "Benjamin Voros", "Canazei%20Granite%20Ridges.jpg", 5472, 3648, 5239119,
                "0eff9cd7fe92aabb8937644ca154436ba926310808dd99a2902cdde335b0868c"),
        new Entry("mr-lee", "墨色纸灯", "mr.lee 李", "Mr.%20Lee.jpg", 4476, 2984, 3569965,
                "6796ce736bcb92e18ede68efaa743412e1208018c1823ba8b6309c34167260df"),
        new Entry("spacex", "轨道上的飞船", "SpaceX", "Photo%20by%20SpaceX.jpg", 3000, 1688, 804013,
                "a1396b571f858fbb61c51a1c885a5b89f2b844708581541dd2c7ceeb0750478c"),
        new Entry("pier", "栈桥落日", "Paul Carmona", "Sunset%20by%20the%20Pier.jpg", 5470, 3646, 1244157,
                "b13f5a16af1cecb399a1c533b00a4fc935a3e8ce80b2b34ed435eadb3f1b9481")
    };

    private WallpaperCatalog() {}

    private static final class Entry {
        final String id, title, author, path, sha256;
        final int width, height, bytes;

        Entry(String id, String title, String author, String path, int width, int height,
              int bytes, String sha256) {
            this.id = id;
            this.title = title;
            this.author = author;
            this.path = path;
            this.width = width;
            this.height = height;
            this.bytes = bytes;
            this.sha256 = sha256;
        }
    }

    static String[] ids() {
        String[] result = new String[ENTRIES.length];
        for (int i = 0; i < ENTRIES.length; i++) result[i] = ENTRIES[i].id;
        return result;
    }

    static String title(String id) {
        Entry entry = find(id);
        return entry == null ? "" : entry.title;
    }

    static String author(String id) {
        Entry entry = find(id);
        return entry == null ? "" : entry.author;
    }

    static String credit(String id) {
        Entry entry = find(id);
        return entry == null ? "" : entry.author + " · CC0 · elementary/wallpapers";
    }

    private static Entry find(String id) {
        for (Entry entry : ENTRIES) {
            if (entry.id.equals(id)) return entry;
        }
        return null;
    }

    static File load(Context context, String id) throws IOException {
        Entry entry = find(id);
        if (entry == null) throw new IOException("未知的壁纸");
        synchronized (entry) {
            File directory = new File(context.getCacheDir(), "wallpapers");
            if (!directory.isDirectory() && !directory.mkdirs() && !directory.isDirectory()) {
                throw new IOException("无法创建壁纸缓存目录");
            }
            File cached = new File(directory, entry.id + ".jpg");
            if (cached.isFile() && cached.length() == entry.bytes && matchesDigest(cached, entry)) {
                return cached;
            }
            File temporary = File.createTempFile(entry.id, ".part", directory);
            try {
                download(entry, temporary);
                if (!temporary.renameTo(cached)) throw new IOException("保存壁纸缓存失败");
                return cached;
            } finally {
                temporary.delete();
            }
        }
    }

    private static MessageDigest sha256() {
        try {
            return MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException e) {
            throw new AssertionError(e);
        }
    }

    private static boolean digestEquals(MessageDigest digest, String hex) {
        byte[] bytes = digest.digest();
        for (int i = 0; i < bytes.length; i++) {
            int value = Integer.parseInt(hex.substring(i * 2, i * 2 + 2), 16);
            if ((bytes[i] & 255) != value) return false;
        }
        return true;
    }

    private static boolean matchesDigest(File path, Entry entry) throws IOException {
        MessageDigest digest = sha256();
        try (InputStream stream = new FileInputStream(path)) {
            byte[] buffer = new byte[32768];
            int length;
            while ((length = stream.read(buffer)) != -1) digest.update(buffer, 0, length);
        }
        return digestEquals(digest, entry.sha256);
    }

    private static void download(Entry entry, File destination) throws IOException {
        HttpsURLConnection connection = (HttpsURLConnection) new URL(BASE + entry.path).openConnection();
        try {
            connection.setInstanceFollowRedirects(false);
            connection.setConnectTimeout(10000);
            connection.setReadTimeout(15000);
            connection.setRequestProperty("Accept-Encoding", "identity");
            connection.setRequestProperty("User-Agent", "StepX-Wallpapers");
            int status = connection.getResponseCode();
            if (status != 200) throw new IOException("GitHub 壁纸下载失败（HTTP " + status + "）");
            MessageDigest digest = sha256();
            long started = System.nanoTime();
            int total = 0;
            try (InputStream input = connection.getInputStream();
                 FileOutputStream output = new FileOutputStream(destination)) {
                byte[] buffer = new byte[32768];
                int length;
                while ((length = input.read(buffer)) != -1) {
                    if (Thread.currentThread().isInterrupted()) throw new IOException("已取消下载");
                    if (System.nanoTime() - started > TimeUnit.SECONDS.toNanos(90)) {
                        throw new IOException("下载超时，请重试");
                    }
                    total += length;
                    if (total > entry.bytes) throw new IOException("壁纸文件大小异常");
                    digest.update(buffer, 0, length);
                    output.write(buffer, 0, length);
                }
            }
            if (total != entry.bytes || !digestEquals(digest, entry.sha256)) {
                throw new IOException("壁纸下载不完整或校验失败，请重试");
            }
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(destination.getAbsolutePath(), bounds);
            if (bounds.outWidth != entry.width || bounds.outHeight != entry.height) {
                throw new IOException("壁纸尺寸与图库记录不符");
            }
        } finally {
            connection.disconnect();
        }
    }
}
