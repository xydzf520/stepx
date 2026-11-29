package com.stepx.companion.app;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.Handler;
import android.os.Looper;
import android.service.wallpaper.WallpaperService;
import android.view.SurfaceHolder;
import java.util.Calendar;

/**
 * Original time-of-day sky. Color stops match desktop/src/wallpaper.rs.
 * This is a home-screen live wallpaper. The public SDK does not expose the
 * ambient-mode callback, so always-on dimming stays with the system wallpaper
 * page. It does not reproduce a vendor depth scene.
 */
public final class StepXLiveWallpaper extends WallpaperService {
    private static final int[] MINUTE = {0, 300, 390, 540, 960, 1080, 1200, 1440};
    private static final int[] TOP = {0x0E1320, 0x302A48, 0xF2B48C, 0x7EB6E8, 0x7EB6E8, 0xE07A4C, 0x0E1320, 0x0E1320};
    private static final int[] BOTTOM = {0x1A2438, 0x5C404E, 0xF6D7B0, 0xD7ECFA, 0xD7ECFA, 0xF3C3A0, 0x1A2438, 0x1A2438};

    @Override public Engine onCreateEngine() { return new SkyEngine(); }

    private final class SkyEngine extends Engine {
        private final Handler handler = new Handler(Looper.getMainLooper());
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Runnable tick = new Runnable() {
            @Override public void run() {
                draw();
                handler.postDelayed(this, 60000L);
            }
        };

        @Override public void onCreate(SurfaceHolder holder) {
            super.onCreate(holder);
            setOffsetNotificationsEnabled(false);
        }

        @Override public void onVisibilityChanged(boolean visible) {
            handler.removeCallbacks(tick);
            if (visible) {
                draw();
                handler.postDelayed(tick, 60000L);
            }
        }

        @Override public void onSurfaceChanged(SurfaceHolder holder, int format, int width, int height) {
            super.onSurfaceChanged(holder, format, width, height);
            draw();
        }

        @Override public void onSurfaceDestroyed(SurfaceHolder holder) {
            handler.removeCallbacks(tick);
            super.onSurfaceDestroyed(holder);
        }

        private void draw() {
            SurfaceHolder holder = getSurfaceHolder();
            if (holder == null || holder.getSurface() == null || !holder.getSurface().isValid()) return;
            Canvas canvas = holder.lockCanvas();
            if (canvas == null) return;
            try {
                int width = canvas.getWidth();
                int height = canvas.getHeight();
                if (width <= 0 || height <= 0) return;
                Calendar now = Calendar.getInstance();
                int minute = now.get(Calendar.HOUR_OF_DAY) * 60 + now.get(Calendar.MINUTE);
                int top = colorAt(TOP, minute);
                int bottom = colorAt(BOTTOM, minute);
                for (int y = 0; y < height; y++) {
                    float blend = height == 1 ? 0f : y / (float) (height - 1);
                    paint.setColor(mix(top, bottom, blend));
                    canvas.drawLine(0, y, width, y, paint);
                }
                boolean sun = minute >= 360 && minute < 1080;
                float x = width * (0.16f + 0.68f * (minute / 1440f));
                float y;
                if (sun) {
                    float progress = (minute - 360f) / 720f;
                    if (progress < 0f) progress = 0f;
                    if (progress > 1f) progress = 1f;
                    y = height * (0.72f - (float) Math.sin(progress * Math.PI) * 0.46f);
                } else {
                    y = height * 0.22f;
                }
                paint.setColor(opaque(sun ? 0xFFF4D2 : 0xE7E1D1));
                canvas.drawCircle(x, y, Math.max(width, height) / 9f, paint);
            } finally {
                holder.unlockCanvasAndPost(canvas);
            }
        }
    }

    private static int colorAt(int[] colors, int minute) {
        if (minute < 0) minute = 0;
        if (minute > 1440) minute = 1440;
        int index = 0;
        while (index < MINUTE.length && MINUTE[index] < minute) index++;
        if (index <= 0) return opaque(colors[0]);
        if (index >= MINUTE.length) return opaque(colors[colors.length - 1]);
        if (MINUTE[index] == minute) return opaque(colors[index]);
        float blend = (minute - MINUTE[index - 1]) / (float) (MINUTE[index] - MINUTE[index - 1]);
        return mix(colors[index - 1], colors[index], blend);
    }

    private static int opaque(int rgb) {
        return 0xFF000000 | (rgb & 0xFFFFFF);
    }

    private static int mix(int from, int to, float blend) {
        if (blend < 0f) blend = 0f;
        if (blend > 1f) blend = 1f;
        return Color.rgb(
            channel(Color.red(from), Color.red(to), blend),
            channel(Color.green(from), Color.green(to), blend),
            channel(Color.blue(from), Color.blue(to), blend));
    }

    private static int channel(int from, int to, float blend) {
        return Math.round(from + (to - from) * blend);
    }

}
