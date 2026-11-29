package com.stepx.companion.app;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.app.WallpaperManager;
import android.util.Base64;
import java.io.File;
import org.json.JSONObject;

/** Shell-only wallpaper writer. Live wallpapers still require the system confirmation screen. */
public final class WallpaperBridgeProvider extends ContentProvider {
    private static final String PNG = "/sdcard/Pictures/StepX/wallpaper-incoming.png";
    private static final String JPG = "/sdcard/Pictures/StepX/wallpaper-incoming.jpg";

    @Override public boolean onCreate() { return true; }

    @Override public Bundle call(String method, String arg, Bundle extras) {
        int uid = Binder.getCallingUid();
        if ((uid != 2000 && uid != 1000) || Binder.getCallingPid() <= 0 || !"set".equals(method) || arg != null) {
            throw new SecurityException("Untrusted wallpaper request");
        }
        long identity = Binder.clearCallingIdentity();
        try {
            int both = WallpaperManager.FLAG_SYSTEM | WallpaperManager.FLAG_LOCK;
            int which = extras == null ? both : extras.getInt("which", both);
            if (which != WallpaperManager.FLAG_SYSTEM && which != WallpaperManager.FLAG_LOCK && which != both) {
                return pack(false, "壁纸目标无效");
            }
            String path = extras == null ? PNG : extras.getString("path", PNG);
            if (!PNG.equals(path) && !JPG.equals(path)) return pack(false, "壁纸路径无效");
            File file = new File(path);
            if (!file.isFile() || file.length() <= 0L || file.length() > 12L * 1024L * 1024L) {
                return pack(false, "壁纸文件无效");
            }
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(path, bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0 || bounds.outWidth > 8000 || bounds.outHeight > 8000) {
                return pack(false, "壁纸尺寸无效");
            }
            Bitmap bitmap = BitmapFactory.decodeFile(path);
            if (bitmap == null) return pack(false, "无法读取壁纸");
            try {
                WallpaperManager.getInstance(getContext()).setBitmap(bitmap, null, true, which);
            } finally {
                bitmap.recycle();
            }
            JSONObject ok = new JSONObject();
            ok.put("ok", true);
            ok.put("which", which);
            ok.put("width", bounds.outWidth);
            ok.put("height", bounds.outHeight);
            return pack(ok);
        } catch (Exception failure) {
            String message = failure.getMessage();
            return pack(false, message == null ? "壁纸设置失败" : message);
        } finally {
            Binder.restoreCallingIdentity(identity);
        }
    }

    private static Bundle pack(boolean ok, String error) {
        try {
            JSONObject value = new JSONObject();
            value.put("ok", ok);
            value.put("error", error == null ? "" : error);
            return pack(value);
        } catch (Exception failure) {
            throw new IllegalStateException("壁纸服务无法返回结果", failure);
        }
    }

    private static Bundle pack(JSONObject value) {
        Bundle bundle = new Bundle();
        bundle.putString("result", Base64.encodeToString(value.toString().getBytes(), Base64.NO_WRAP));
        return bundle;
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String sort) { return null; }
    @Override public String getType(Uri uri) { return null; }
    @Override public Uri insert(Uri uri, ContentValues values) { return null; }
    @Override public int delete(Uri uri, String selection, String[] args) { return 0; }
    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) { return 0; }
}
