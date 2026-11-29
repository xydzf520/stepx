package com.stepx.wallpapers;

import android.app.Activity;
import android.app.WallpaperInfo;
import android.app.WallpaperManager;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.ImageDecoder;
import android.graphics.Insets;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import android.provider.MediaStore;
import android.util.Size;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.RadioGroup;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;

import java.io.File;
import java.io.IOException;
import java.util.Arrays;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;

public final class WallpaperActivity extends Activity {
    private static final int PICK = 41;
    private static final int LIVE = 42;
    private static final int INK = 0xff18342e;
    private static final int MUTED = 0xff435d55;
    private static final int PAPER = 0xfff5f8f5;
    private static final String PHOTO = "photo";
    private static final String CATALOG = "catalog";
    private static final String LOCAL = "local";
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private Future<?> pendingPreview;
    private int generation;
    private String kind = "home";
    private String id;
    private Uri photo;
    private int position = 50;
    private int destination = WallpaperManager.FLAG_SYSTEM;
    private boolean applying;
    private Intent queuedRequest;
    private LinearLayout body;
    private ScrollView scroll;
    private ImageView preview;
    private TextView status;
    private Button apply;
    private LinearLayout framing;
    private TextView direction;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        scroll = new ScrollView(this);
        scroll.setBackgroundColor(PAPER);
        scroll.setFillViewport(true);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        scroll.setOnApplyWindowInsetsListener((view, windowInsets) -> {
            Insets insets = windowInsets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            view.setPadding(insets.left, insets.top, insets.right, insets.bottom);
            return windowInsets;
        });
        body = new LinearLayout(this);
        body.setOrientation(LinearLayout.VERTICAL);
        body.setPadding(dp(20), dp(12), dp(20), dp(20));
        scroll.addView(body);
        setContentView(scroll);
        WindowInsetsController bars = getWindow().getInsetsController();
        int lightBars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        if (bars != null) bars.setSystemBarsAppearance(lightBars, lightBars);
        if (state != null) {
            kind = state.getString("kind", "home");
            id = state.getString("id");
            photo = state.getParcelable("photo", Uri.class);
            position = state.getInt("position", 50);
            destination = state.getInt("destination", WallpaperManager.FLAG_SYSTEM);
            if (isStatic()) showPreview();
            else home(state.getString("notice", ""));
            return;
        }
        openIntent(getIntent());
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (applying) queuedRequest = intent;
        else openIntent(intent);
    }

    private void openIntent(Intent intent) {
        String mode = intent.getStringExtra("mode");
        String requested = intent.getStringExtra("id");
        home("");
        if (CATALOG.equals(mode)) openCatalog(requested);
        else if (LOCAL.equals(mode)) {
            if (requested != null && requested.matches("[a-f0-9]{64}\\.img")) {
                openStatic(LOCAL, requested, null);
            } else {
                home("电脑图片无效，请重新传送或选择手机照片。");
            }
        } else if ("gallery".equals(mode)) pickPhoto();
        else if ("live".equals(mode)) openLive();
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putString("kind", kind);
        state.putString("id", id);
        state.putParcelable("photo", photo);
        state.putInt("position", position);
        state.putInt("destination", destination);
        if (!isStatic() && status != null) state.putString("notice", status.getText().toString());
    }

    @Override protected void onDestroy() {
        generation++;
        if (pendingPreview != null) pendingPreview.cancel(true);
        worker.shutdown();
        super.onDestroy();
    }

    private boolean isStatic() {
        return CATALOG.equals(kind) || PHOTO.equals(kind) || LOCAL.equals(kind);
    }

    private void clearPage() {
        generation++;
        if (pendingPreview != null) pendingPreview.cancel(true);
        body.removeAllViews();
        scroll.scrollTo(0, 0);
    }

    private void home(String message) {
        clearPage();
        kind = "home";
        id = null;
        photo = null;
        preview = null;
        label("壁纸", 30, true);
        status = label(message, 15, false);
        status.setVisibility(message.isEmpty() ? View.GONE : View.VISIBLE);
        button("选择手机照片", this::pickPhoto);
        heading("动态壁纸 · 极光山峦");
        button("预览动态壁纸", this::openLive);
        heading("在线壁纸");
        for (String entry : Catalog.ids()) button(Catalog.title(entry), () -> openCatalog(entry));
    }

    private void openCatalog(String requested) {
        if (!Arrays.asList(Catalog.ids()).contains(requested)) {
            home("未找到这张在线壁纸，请重新选择。");
            return;
        }
        openStatic(CATALOG, requested, null);
    }

    private void openStatic(String sourceKind, String sourceId, Uri uri) {
        kind = sourceKind;
        id = sourceId;
        photo = uri;
        position = 50;
        destination = WallpaperManager.FLAG_SYSTEM;
        showPreview();
    }

    private void pickPhoto() {
        try {
            startActivityForResult(new Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*"), PICK);
        } catch (ActivityNotFoundException unavailable) {
            try {
                Intent document = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("image/*");
                startActivityForResult(document.addCategory(Intent.CATEGORY_OPENABLE), PICK);
            } catch (ActivityNotFoundException e) {
                home("手机没有可用的照片选择器。");
            }
        }
    }

    private void openLive() {
        WallpaperManager manager = getSystemService(WallpaperManager.class);
        if (!manager.isWallpaperSupported() || !manager.isSetWallpaperAllowed()) {
            home("当前设备或用户策略限制了壁纸设置。");
            return;
        }
        Intent systemPreview = new Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER)
                .putExtra(WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT,
                        new ComponentName(this, AmbientWallpaperService.class));
        try {
            startActivityForResult(systemPreview, LIVE);
        } catch (ActivityNotFoundException | SecurityException unavailable) {
            try {
                home("请在系统动态壁纸列表中选择「极光山峦」。");
                startActivityForResult(new Intent(WallpaperManager.ACTION_LIVE_WALLPAPER_CHOOSER), LIVE);
            } catch (ActivityNotFoundException | SecurityException e) {
                home("本机系统未提供动态壁纸预览。");
            }
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK && result == RESULT_OK && data != null) {
            Uri selected = data.getData();
            if (selected != null && "content".equals(selected.getScheme())) openStatic(PHOTO, null, selected);
            else home("无法读取所选照片，请重新选择。");
        } else if (request == LIVE) {
            home(usesAmbientWallpaper() ? "当前主屏幕正在使用「极光山峦」。"
                    : result == RESULT_OK ? "系统已完成动态壁纸设置。" : "");
        }
    }

    private boolean usesAmbientWallpaper() {
        try {
            WallpaperInfo active = getSystemService(WallpaperManager.class).getWallpaperInfo();
            return active != null
                    && new ComponentName(this, AmbientWallpaperService.class).equals(active.getComponent());
        } catch (SecurityException restricted) {
            // Some launchers restrict inspection even after the user confirms their system preview.
            return false;
        }
    }

    private Size screenSize() {
        Rect bounds = getWindowManager().getMaximumWindowMetrics().getBounds();
        return new Size(bounds.width(), bounds.height());
    }

    private void showPreview() {
        clearPage();
        String name = CATALOG.equals(kind) ? Catalog.title(id) : PHOTO.equals(kind) ? "手机照片" : "电脑传入的图片";
        label(name, 26, true);
        Size screen = screenSize();
        label(screen.getWidth() + " × " + screen.getHeight() + " · 壁纸预览", 14, false);
        preview = new ImageView(this);
        preview.setContentDescription("壁纸裁切预览");
        preview.setScaleType(ImageView.ScaleType.FIT_CENTER);
        int height = Math.min(dp(346), getWindowManager().getCurrentWindowMetrics().getBounds().height() * 4 / 10);
        LinearLayout.LayoutParams frame = new LinearLayout.LayoutParams(-1, height);
        frame.topMargin = dp(10);
        body.addView(preview, frame);
        if (CATALOG.equals(kind)) label(Catalog.credit(id), 13, false);

        framing = new LinearLayout(this);
        framing.setOrientation(LinearLayout.VERTICAL);
        framing.setVisibility(View.GONE);
        body.addView(framing);
        direction = new TextView(this);
        direction.setTextColor(MUTED);
        framing.addView(direction);
        SeekBar adjustment = new SeekBar(this);
        adjustment.setContentDescription("调整壁纸构图");
        adjustment.setMax(100);
        adjustment.setProgress(position);
        framing.addView(adjustment, new LinearLayout.LayoutParams(-1, dp(42)));
        adjustment.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            boolean dragging;
            public void onProgressChanged(SeekBar bar, int value, boolean fromUser) {
                if (!fromUser) return;
                position = value;
                if (!dragging) loadPreview();
                else apply.setEnabled(false);
            }
            public void onStartTrackingTouch(SeekBar bar) { dragging = true; }
            public void onStopTrackingTouch(SeekBar bar) { dragging = false; loadPreview(); }
        });

        RadioGroup destinations = new RadioGroup(this);
        destinations.setOrientation(RadioGroup.HORIZONTAL);
        addTarget(destinations, "主屏幕", WallpaperManager.FLAG_SYSTEM);
        addTarget(destinations, "锁定屏幕", WallpaperManager.FLAG_LOCK);
        addTarget(destinations, "两者", WallpaperManager.FLAG_SYSTEM | WallpaperManager.FLAG_LOCK);
        body.addView(destinations);
        status = label("", 14, false);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        apply = button("设为壁纸", this::applySelected);
        int[][] states = { { android.R.attr.state_enabled }, {} };
        apply.setBackgroundTintList(new ColorStateList(states, new int[] { 0xff195d50, 0xffcbd4d0 }));
        apply.setTextColor(new ColorStateList(states, new int[] { Color.WHITE, 0xff41524c }));
        button("选择其他壁纸", () -> { if (!applying) home(""); });
        loadPreview();
    }

    private void addTarget(RadioGroup group, String name, int value) {
        RadioButton option = new RadioButton(this);
        option.setId(View.generateViewId());
        option.setText(name);
        option.setTextColor(INK);
        option.setTextSize(14);
        option.setMinHeight(dp(44));
        group.addView(option, new RadioGroup.LayoutParams(0, -2, 1));
        if (destination == value) group.check(option.getId());
        option.setOnClickListener(v -> destination = value);
    }

    private ImageDecoder.Source imageSource(String sourceKind, String sourceId, Uri uri) throws IOException {
        if (CATALOG.equals(sourceKind)) return ImageDecoder.createSource(Catalog.load(this, sourceId));
        if (PHOTO.equals(sourceKind)) return ImageDecoder.createSource(getContentResolver(), uri);
        if (LOCAL.equals(sourceKind) && sourceId != null && sourceId.matches("[a-f0-9]{64}\\.img")) {
            File directory = new File(getCacheDir(), "incoming").getCanonicalFile();
            File image = new File(directory, sourceId).getCanonicalFile();
            if (directory.equals(image.getParentFile()) && image.isFile()) return ImageDecoder.createSource(image);
            throw new IOException("未找到传入的图片，请从电脑重新发送");
        }
        throw new IOException("图片来源无效");
    }

    private void loadPreview() {
        int token = ++generation;
        if (pendingPreview != null) pendingPreview.cancel(true);
        apply.setEnabled(false);
        status.setText("正在准备预览…");
        String sourceKind = kind;
        String sourceId = id;
        Uri uri = photo;
        int alignment = position;
        Size screen = screenSize();
        pendingPreview = worker.submit(() -> {
            try {
                WallpaperCrop result = WallpaperCrop.decode(imageSource(sourceKind, sourceId, uri),
                        screen, alignment, true);
                runOnUiThread(() -> {
                    if (token != generation) {
                        result.image.recycle();
                        return;
                    }
                    preview.setImageBitmap(result.image);
                    direction.setText(result.axis == WallpaperCrop.HORIZONTAL ? "左右取景" : "上下取景");
                    framing.setVisibility(result.axis == 0 ? View.GONE : View.VISIBLE);
                    status.setText("");
                    apply.setEnabled(true);
                });
            } catch (IOException | RuntimeException e) {
                runOnUiThread(() -> {
                    if (token != generation) return;
                    preview.setImageDrawable(null);
                    status.setText("无法预览图片。" + reason(e));
                    button("重试", this::showPreview);
                    if (LOCAL.equals(kind) || PHOTO.equals(kind)) button("选择手机照片", this::pickPhoto);
                });
            }
        });
    }

    private void applySelected() {
        if (applying || !apply.isEnabled()) return;
        WallpaperManager manager = getSystemService(WallpaperManager.class);
        if (!manager.isWallpaperSupported() || !manager.isSetWallpaperAllowed()) {
            status.setText("当前设备或用户策略限制了壁纸设置。");
            return;
        }
        applying = true;
        setEnabled(body, false);
        status.setText("正在设置壁纸…");
        String sourceKind = kind;
        String sourceId = id;
        Uri uri = photo;
        int alignment = position;
        int where = destination;
        Size screen = screenSize();
        worker.submit(() -> {
            try {
                WallpaperCrop full = WallpaperCrop.decode(imageSource(sourceKind, sourceId, uri),
                        screen, alignment, false);
                int wallpaperId;
                try {
                    wallpaperId = manager.setBitmap(full.image, null, false, where);
                } finally {
                    full.image.recycle();
                }
                if (wallpaperId <= 0) throw new IOException("系统未接受此次设置");
                String target = where == WallpaperManager.FLAG_SYSTEM ? "主屏幕"
                        : where == WallpaperManager.FLAG_LOCK ? "锁定屏幕" : "主屏幕和锁屏";
                finishApply("已设置" + target + "壁纸");
            } catch (IOException | RuntimeException e) {
                finishApply("壁纸设置失败。" + reason(e));
            }
        });
    }

    private void finishApply(String message) {
        runOnUiThread(() -> {
            if (isDestroyed() || isFinishing()) return;
            applying = false;
            setEnabled(body, true);
            status.setText(message);
            if (queuedRequest != null) {
                Intent requested = queuedRequest;
                queuedRequest = null;
                openIntent(requested);
            }
        });
    }

    private static String reason(Exception e) {
        return e.getLocalizedMessage() == null ? "请重试或选择其他图片。" : e.getLocalizedMessage();
    }

    private void setEnabled(View view, boolean enabled) {
        view.setEnabled(enabled);
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) setEnabled(group.getChildAt(i), enabled);
        }
    }

    private int dp(int value) { return Math.round(value * getResources().getDisplayMetrics().density); }

    private TextView label(String text, int sp, boolean bold) {
        TextView label = new TextView(this);
        label.setText(text);
        label.setTextColor(bold ? INK : MUTED);
        label.setTextSize(sp);
        if (bold) label.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        label.setPadding(0, dp(3), 0, dp(3));
        body.addView(label);
        return label;
    }

    private void heading(String text) {
        label(text, 19, true).setPadding(0, dp(15), 0, dp(3));
    }

    private Button button(String text, Runnable action) {
        Button button = new Button(this);
        button.setText(text);
        button.setAllCaps(false);
        button.setTextColor(INK);
        button.setGravity(Gravity.CENTER);
        button.setOnClickListener(v -> action.run());
        body.addView(button, new LinearLayout.LayoutParams(-1, -2));
        return button;
    }
}
