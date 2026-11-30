package com.stepx.companion.app;

import android.app.WallpaperColors;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.service.wallpaper.WallpaperService;
import android.view.Surface;
import android.view.SurfaceHolder;

import java.util.Random;

/** An offline, procedurally drawn live wallpaper. Preview and applied engines own their state. */
public final class AmbientWallpaperService extends WallpaperService {
    @Override
    public Engine onCreateEngine() {
        return new AuroraEngine();
    }

    private final class AuroraEngine extends Engine {
        private final Handler handler = new Handler(Looper.getMainLooper());
        private final Runnable frame = this::draw;
        private final Scene scene = new Scene();
        private final PowerManager power = getSystemService(PowerManager.class);
        private boolean hasSurface, visible, destroyed;
        private long lastFrame, elapsed, nextPowerCheck, frameMillis = 42;
        private float offset = 0.5f, zoom = 1f;

        @Override
        public void onVisibilityChanged(boolean isVisible) {
            visible = isVisible;
            lastFrame = 0;
            handler.removeCallbacks(frame);
            if (visible && hasSurface) draw();
        }

        @Override
        public void onSurfaceChanged(SurfaceHolder holder, int format, int width, int height) {
            super.onSurfaceChanged(holder, format, width, height);
            hasSurface = true;
            draw();
        }

        @Override
        public void onSurfaceRedrawNeeded(SurfaceHolder holder) {
            super.onSurfaceRedrawNeeded(holder);
            draw();  // Satisfy system redraws with one frame even before visibility is reported.
        }

        @Override
        public void onOffsetsChanged(float x, float y, float xStep, float yStep, int xPixels, int yPixels) {
            offset = Math.max(0f, Math.min(1f, x));
        }

        @Override
        public void onZoomChanged(float value) {
            zoom = Math.max(0f, Math.min(1f, value));
        }

        @Override
        public WallpaperColors onComputeColors() {
            return new WallpaperColors(Color.valueOf(0xff142635), Color.valueOf(0xff366b78),
                    Color.valueOf(0xff9794b2));
        }

        @Override
        public void onSurfaceDestroyed(SurfaceHolder holder) {
            hasSurface = false;
            lastFrame = 0;
            handler.removeCallbacks(frame);
            super.onSurfaceDestroyed(holder);
        }

        @Override
        public void onDestroy() {
            destroyed = true;
            handler.removeCallbacks(frame);
            super.onDestroy();
        }

        private void draw() {
            handler.removeCallbacks(frame);
            if (!hasSurface || destroyed) return;
            long now = SystemClock.uptimeMillis();
            if (visible && lastFrame != 0) elapsed += Math.min(now - lastFrame, 250);
            lastFrame = visible ? now : 0;
            SurfaceHolder holder = getSurfaceHolder();
            Canvas canvas = null;
            boolean retryLater = false;
            try {
                if (holder.getSurface().isValid()) {
                    canvas = holder.lockHardwareCanvas();
                    if (canvas != null) scene.draw(canvas, elapsed / 1000.0, offset, zoom);
                }
            } catch (Surface.OutOfResourcesException ignored) {
                retryLater = true;
            } catch (IllegalStateException | IllegalArgumentException ignored) {
                // Android can revoke the surface between isValid() and locking it.
            } finally {
                if (canvas != null) {
                    try {
                        holder.unlockCanvasAndPost(canvas);
                    } catch (IllegalStateException | IllegalArgumentException ignored) {
                        // A surface transition already discarded this frame.
                    }
                }
            }
            if (visible) {
                if (now >= nextPowerCheck) {
                    frameMillis = power != null && power.isPowerSaveMode() ? 100 : 42;
                    nextPowerCheck = now + 2000;
                }
                handler.postAtTime(frame, now + (retryLater ? 1000 : frameMillis));
            }
        }
    }

    private static final class Scene {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path wave = new Path();
        private final Path[] hills = {new Path(), new Path(), new Path()};
        private final float[] starX = new float[55], starY = new float[55], starSize = new float[55];
        private int width, height;
        private float shortEdge;
        private Shader sky, moon, green, violet;
        private static final int[] HILL_COLORS = {0xff394866, 0xff22364b, 0xff101e30};

        Scene() {
            Random random = new Random(7241);
            for (int i = 0; i < starX.length; i++) {
                starX[i] = random.nextFloat();
                starY[i] = 0.035f + 0.57f * random.nextFloat();
                starSize[i] = 0.00055f + 0.00105f * random.nextFloat();
            }
        }

        private void resize(int w, int h) {
            width = w;
            height = h;
            shortEdge = Math.min(w, h);
            sky = new LinearGradient(0, 0, 0, h, new int[]{0xff080f25, 0xff193647,
                    0xff698591, 0xffd9a99e, 0xff29384e}, new float[]{0f, .39f, .61f, .74f, 1f},
                    Shader.TileMode.CLAMP);
            moon = new RadialGradient(w * .73f, h * .203f, shortEdge * .115f,
                    new int[]{0x91f3f4ed, 0x25cff1ed, 0x00d0ffee}, new float[]{0f, .28f, 1f},
                    Shader.TileMode.CLAMP);
            green = new LinearGradient(0, h * .16f, 0, h * .61f,
                    new int[]{0x002d8390, 0x3039baba, 0x9854edc4, 0x004bbb9d},
                    new float[]{0f, .29f, .68f, 1f}, Shader.TileMode.CLAMP);
            violet = new LinearGradient(0, h * .12f, 0, h * .56f,
                    new int[]{0x008f71ce, 0x396887c6, 0x7588aadc, 0x006998af},
                    new float[]{0f, .34f, .73f, 1f}, Shader.TileMode.CLAMP);
            for (int layer = 0; layer < hills.length; layer++) {
                Path hill = hills[layer];
                hill.rewind();
                hill.moveTo(-.07f * w, h);
                for (int i = -4; i <= 68; i++) {
                    double x = i / 64.0;
                    double ridge = .043 * Math.sin(x * 8 + layer * 3.1)
                            + .024 * Math.sin(x * 17 - layer * 4)
                            + .012 * Math.sin(x * 39 + layer)
                            + .005 * Math.sin(x * 113 + 31 * layer);
                    hill.lineTo((float) x * w, (float) (.69 + layer * .083 + ridge) * h);
                }
                hill.lineTo(w * 1.07f, h);
                hill.close();
            }
        }

        void draw(Canvas canvas, double seconds, float offset, float zoom) {
            int w = canvas.getWidth(), h = canvas.getHeight();
            if (w <= 0 || h <= 0) return;
            if (width != w || height != h) resize(w, h);
            canvas.save();
            float scale = 1f + .025f * (1f - zoom);
            canvas.scale(scale, scale, w * .5f, h * .5f);
            paint.setColor(Color.WHITE);
            paint.setShader(sky);
            canvas.drawRect(0, 0, w, h, paint);
            paint.setShader(null);
            paint.setColor(0x9ad7eaec);
            for (int i = 0; i < starX.length; i++) {
                canvas.drawCircle(starX[i] * w, starY[i] * h, Math.max(.6f, starSize[i] * shortEdge), paint);
            }
            paint.setColor(Color.WHITE);
            paint.setShader(moon);
            canvas.drawCircle(w * .73f, h * .203f, shortEdge * .115f, paint);
            paint.setShader(null);
            paint.setColor(0xffe4f3ef);
            canvas.drawCircle(w * .73f, h * .203f, shortEdge * .017f, paint);
            double phase = seconds * .14;
            ribbon(canvas, phase + 1.7, .282, violet);
            ribbon(canvas, phase, .376, green);
            paint.setShader(null);
            for (int i = 0; i < hills.length; i++) {
                canvas.save();
                canvas.translate((.5f - offset) * (i + 1) * .012f * w, 0);
                paint.setColor(HILL_COLORS[i]);
                canvas.drawPath(hills[i], paint);
                canvas.restore();
            }
            canvas.restore();
        }

        private double fold(double x, double phase) {
            return .052 * Math.sin(x * 6.6 + phase) + .028 * Math.sin(x * 11.8 - phase * .61);
        }

        private void ribbon(Canvas canvas, double phase, double center, Shader shader) {
            final int segments = 52;
            wave.rewind();
            for (int i = 0; i <= segments; i++) {
                double x = (double) i / segments;
                float y = (float) (center + fold(x, phase) - .097 + .028 * Math.sin(x * 17 + phase)) * height;
                if (i == 0) wave.moveTo(0, y);
                else wave.lineTo((float) x * width, y);
            }
            for (int i = segments; i >= 0; i--) {
                double x = (double) i / segments;
                wave.lineTo((float) x * width, (float) (center + fold(x, phase) + .055) * height);
            }
            wave.close();
            paint.setColor(Color.WHITE);
            paint.setShader(shader);
            canvas.drawPath(wave, paint);
        }
    }
}
