package com.stepx.companion.app;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Locale;

/** Write-only desktop import, protected by the manifest's DUMP permission. */
public final class WallpaperImportProvider extends ContentProvider {
    private static final long LIMIT = 64L * 1024 * 1024;
    @Override public boolean onCreate() { return true; }

    private File dir() {
        File dir = new File(getContext().getCacheDir(), "wallpaper-imports");
        if (!dir.isDirectory() && !dir.mkdirs() && !dir.isDirectory()) {
            throw new IllegalStateException("无法创建图片缓存");
        }
        return dir;
    }

    private File partial(String token) {
        if (token == null || !token.matches("[0-9a-f]{32}")) throw new IllegalArgumentException("无效的传输编号");
        return new File(dir(), token + ".part");
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        getContext().enforceCallingOrSelfPermission(android.Manifest.permission.DUMP, "Desktop import");
        if (!"w".equals(mode) || uri.getPathSegments().size() != 1) throw new FileNotFoundException();
        File file = partial(uri.getLastPathSegment());
        // Also reap interrupted transfers and old previews when a new import starts.
        File[] expired = file.getParentFile().listFiles();
        long cutoff = System.currentTimeMillis() - 86_400_000L;
        if (expired != null) for (File candidate : expired) {
            if (candidate.isFile() && candidate.lastModified() < cutoff) candidate.delete();
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_CREATE
                | ParcelFileDescriptor.MODE_TRUNCATE | ParcelFileDescriptor.MODE_WRITE_ONLY);
    }

    @Override public Bundle call(String method, String token, Bundle extras) {
        getContext().enforceCallingOrSelfPermission(android.Manifest.permission.DUMP, "Desktop import");
        if (!"finish".equals(method)) throw new IllegalArgumentException("不支持的操作");
        File file = partial(token);
        String expected = extras == null ? null : extras.getString("digest");
        if (expected == null || !expected.matches("[0-9a-f]{64}")) throw new IllegalArgumentException("无效的图片校验值");
        try {
            if (file.length() == 0 || file.length() > LIMIT) throw new IOException("图片大小无效");
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            try (FileInputStream in = new FileInputStream(file)) {
                byte[] block = new byte[65536];
                int count;
                while ((count = in.read(block)) != -1) digest.update(block, 0, count);
            }
            StringBuilder actual = new StringBuilder(64);
            for (byte value : digest.digest()) actual.append(String.format(Locale.ROOT, "%02x", value));
            if (!actual.toString().equals(expected)) throw new IOException("图片传输校验失败");
            Files.move(file.toPath(), new File(dir(), expected + ".img").toPath(), StandardCopyOption.ATOMIC_MOVE);
            Bundle result = new Bundle();
            result.putString("import", "verified");
            return result;
        } catch (IOException | NoSuchAlgorithmException failure) {
            throw new IllegalStateException("壁纸导入失败", failure);
        } finally {
            file.delete();
        }
    }

    @Override public Cursor query(Uri u, String[] p, String s, String[] a, String o) { throw new UnsupportedOperationException(); }
    @Override public Uri insert(Uri u, ContentValues v) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri u, ContentValues v, String s, String[] a) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri u, String s, String[] a) { throw new UnsupportedOperationException(); }
    @Override public String getType(Uri u) { return null; }
}
