package com.stepx.companion.app;

import android.graphics.Bitmap;
import android.graphics.ColorSpace;
import android.graphics.ImageDecoder;
import android.graphics.Rect;
import android.util.Size;

import java.io.IOException;

/** The preview and the final bitmap use the same crop in EXIF-oriented coordinates. */
final class WallpaperCrop {
    static final int HORIZONTAL = 1;
    static final int VERTICAL = 2;
    final Bitmap image;
    final int axis;

    private WallpaperCrop(Bitmap image, int axis) {
        this.image = image;
        this.axis = axis;
    }

    static WallpaperCrop decode(ImageDecoder.Source source, Size screen, int position, boolean preview)
            throws IOException {
        int screenWidth = screen.getWidth();
        int screenHeight = screen.getHeight();
        double outputScale = preview ? Math.min(1d, 1080d / Math.max(screenWidth, screenHeight)) : 1d;
        int outputWidth = Math.max(1, (int) Math.round(screenWidth * outputScale));
        int outputHeight = Math.max(1, (int) Math.round(screenHeight * outputScale));
        int[] axis = new int[1];
        Bitmap cropped = ImageDecoder.decodeBitmap(source, (decoder, info, ignored) -> {
            int width = info.getSize().getWidth();
            int height = info.getSize().getHeight();
            double fillScale = Math.max((double) outputWidth / width, (double) outputHeight / height);
            // Limit the intermediate surface even for extremely wide panoramas or very thin strips.
            double maxScale = Math.min(16384d / Math.max(width, height),
                    Math.sqrt(12_000_000d / ((double) width * height)));
            double scale = Math.min(fillScale, maxScale);
            int scaledWidth = Math.max(1, (int) Math.ceil(width * scale));
            int scaledHeight = Math.max(1, (int) Math.ceil(height * scale));
            double ratio = (double) screenWidth / screenHeight;
            int cropWidth = Math.max(1, Math.min(scaledWidth, (int) Math.round(scaledHeight * ratio)));
            int cropHeight = Math.max(1, Math.min(scaledHeight, (int) Math.round(scaledWidth / ratio)));
            int dx = scaledWidth - cropWidth;
            int dy = scaledHeight - cropHeight;
            axis[0] = dx > 1 ? HORIZONTAL : dy > 1 ? VERTICAL : 0;
            double fraction = Math.min(100, Math.max(0, position)) / 100d;
            int left = (int) Math.round(dx * fraction);
            int top = (int) Math.round(dy * fraction);
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB));
            decoder.setTargetSize(scaledWidth, scaledHeight);
            decoder.setCrop(new Rect(left, top, left + cropWidth, top + cropHeight));
        });
        if (cropped.getWidth() == outputWidth && cropped.getHeight() == outputHeight) {
            return new WallpaperCrop(cropped, axis[0]);
        }
        Bitmap sized = Bitmap.createScaledBitmap(cropped, outputWidth, outputHeight, true);
        cropped.recycle();
        return new WallpaperCrop(sized, axis[0]);
    }
}
