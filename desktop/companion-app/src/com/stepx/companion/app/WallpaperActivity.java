package com.stepx.companion.app;

import android.app.Activity;
import android.app.WallpaperManager;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.ImageDecoder;
import android.graphics.Insets;
import android.graphics.Rect;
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
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;

public final class WallpaperActivity extends Activity {
    private static final int PICK = 41;
    private static final int LIVE = 42;
    private static final int INK = CompanionUi.INK;
    private static final int MUTED = CompanionUi.MUTED;
    private static final int PAPER = CompanionUi.SURFACE;
    private static final String PHOTO = "photo";
    private static final String CATALOG = "catalog";
    private static final String LOCAL = "local";
    private static final String ONLINE = "online";
    private static final String MODE_HOME = "home";
    private static final String MODE_GALLERY = "gallery";
    private static final String MODE_LIVE = "live";
    private static final String MODE_TIME = "time";
    private static final String ALL_PROVIDERS = "全部来源";
    private static final String ALL_CATEGORIES = "全部题材";
    private static final String FAVORITES = "我的收藏";
    private static final int PAGE_SIZE = 6;
    private static final String[] PROVIDERS = {ALL_PROVIDERS, "CalyxOS", "KDE Plasma", "GNOME", "Openverse", "Wikimedia Commons", "NASA 图像库", FAVORITES};
    private static final String[] CATEGORIES = {ALL_CATEGORIES, "风景", "花鸟草木", "城市建筑", "静物", "抽象", "星空"};
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final ExecutorService galleryWorker = Executors.newSingleThreadExecutor();
    private Future<?> pendingPreview;
    private Future<?> pendingGallery;
    private WallpaperOnline online;
    private WallpaperOnline.Listing listing;
    private int onlinePage;
    private String provider = ALL_PROVIDERS, category = ALL_CATEGORIES;
    private CompanionUi design;
    private int generation;
    private String kind = MODE_HOME;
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
    private TextView statusTitle;
    private Button apply;
    private LinearLayout framing;
    private TextView direction;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        design = new CompanionUi(this);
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
            kind = state.getString("kind", MODE_HOME);
            id = state.getString("id");
            photo = state.getParcelable("photo", Uri.class);
            position = state.getInt("position", 50);
            destination = state.getInt("destination", WallpaperManager.FLAG_SYSTEM);
            onlinePage = state.getInt("onlinePage");
            provider = state.getString("provider", ALL_PROVIDERS);
            category = state.getString("category", ALL_CATEGORIES);
            if (isStatic()) showPreview();
            else if (MODE_GALLERY.equals(kind)) showOnline(false);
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
            if (validLocalImportId(requested)) {
                openStatic(LOCAL, requested, null);
            } else {
                home("电脑图片无效，请重新传送或选择手机照片。");
            }
        } else if (MODE_GALLERY.equals(mode)) pickPhoto();
        else if (MODE_LIVE.equals(mode)) openLive(false);
        else if (MODE_TIME.equals(mode)) openLive(true);
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putString("kind", kind);
        state.putString("id", id);
        state.putParcelable("photo", photo);
        state.putInt("position", position);
        state.putInt("destination", destination);
        state.putInt("onlinePage", onlinePage);
        state.putString("provider", provider);
        state.putString("category", category);
        if (!isStatic() && status != null) state.putString("notice", status.getText().toString());
    }

    @Override protected void onDestroy() {
        generation++;
        if (pendingPreview != null) pendingPreview.cancel(true);
        if (pendingGallery != null) pendingGallery.cancel(true);
        worker.shutdown();
        galleryWorker.shutdownNow();
        super.onDestroy();
    }

    private boolean isStatic() {
        return CATALOG.equals(kind) || PHOTO.equals(kind) || LOCAL.equals(kind) || ONLINE.equals(kind);
    }

    static boolean validLocalImportId(String value) {
        return value != null && value.matches("[a-f0-9]{64}\\.img");
    }

    static boolean onlineMatches(String itemProvider, String itemCategory, boolean favorite,
                                 String selectedProvider, String selectedCategory) {
        String wantedProvider = selectedProvider == null ? ALL_PROVIDERS : selectedProvider;
        String wantedCategory = selectedCategory == null ? ALL_CATEGORIES : selectedCategory;
        boolean source = ALL_PROVIDERS.equals(wantedProvider)
                || wantedProvider.equals(itemProvider)
                || (FAVORITES.equals(wantedProvider) && favorite);
        return source && (ALL_CATEGORIES.equals(wantedCategory) || wantedCategory.equals(itemCategory));
    }

    static int pageCount(int total, int pageSize) {
        if (pageSize < 1) throw new IllegalArgumentException("page size must be positive");
        return total <= 0 ? 0 : (total - 1) / pageSize + 1;
    }

    static int clampPage(int page, int total, int pageSize) {
        int pages = pageCount(total, pageSize);
        return pages == 0 ? 0 : Math.max(0, Math.min(pages - 1, page));
    }

    static String listingStatusTitle(boolean cached, String missing) {
        boolean incomplete = missing != null && !missing.isEmpty();
        if (cached && incomplete) return "已保存目录 · 来源暂未更新";
        if (incomplete) return "部分来源暂未更新";
        return cached ? "本机可用目录" : "在线目录已更新";
    }

    static String listingStatusDetail(int photoCount, int providerCount, boolean cached,
                                      String missing, long updated) {
        StringBuilder text = new StringBuilder();
        text.append(photoCount).append(" 张作品 · ").append(providerCount).append(" 个来源");
        if (updated > 0) {
            text.append(" · 更新于 ").append(new java.text.SimpleDateFormat("MM-dd HH:mm", java.util.Locale.getDefault())
                    .format(new java.util.Date(updated)));
        }
        text.append('。');
        if (missing != null && !missing.isEmpty()) {
            text.append(missing).append(" 暂未更新，已保留可用作品。");
        } else if (cached) {
            if (updated <= 0) text.append("正在显示随伴侣内置的授权目录；");
            text.append("点「刷新图库」检查在线更新。");
        } else {
            text.append("作者、来源、许可与格式已通过核验；点击后才会下载原图。");
        }
        return text.toString();
    }

    static String pageSummary(int matches, int total, int page, int pages) {
        String count = matches == total ? matches + " 张作品" : "筛选出 " + matches + " / " + total + " 张";
        return count + " · 第 " + (page + 1) + " / " + pages + " 页";
    }

    static String emptyTitle(boolean catalogEmpty, boolean favorites) {
        if (catalogEmpty) return "图库暂时没有作品";
        return favorites ? "收藏夹还是空的" : "没有符合条件的作品";
    }

    static String emptyDetail(boolean catalogEmpty, boolean favorites) {
        if (catalogEmpty) return "目录中没有可展示作品。请检查网络后重新读取；已缓存图片不受影响。";
        if (favorites) return "长按任意作品即可收藏。若同时设置了题材筛选，收藏中可能没有匹配作品。";
        return "当前来源与题材没有交集。可以清除筛选，或只调整其中一个条件。";
    }

    private void clearPage() {
        generation++;
        if (pendingPreview != null) pendingPreview.cancel(true);
        if (pendingGallery != null) pendingGallery.cancel(true);
        body.removeAllViews();
        scroll.scrollTo(0, 0);
    }

    private void home(String message) {
        clearPage();
        kind = MODE_HOME;
        id = null;
        photo = null;
        preview = null;
        design.back(body, "壁纸库", this::finish);
        label("在线图库、动态效果、精选摄影与个人照片集中管理。", 13, false);
        status = label(message, 15, false);
        status.setVisibility(message.isEmpty() ? View.GONE : View.VISIBLE);

        LinearLayout onlineSection = homeSection("在线壁纸");
        design.row(onlineSection, UiGlyph.IMAGE, "浏览在线图库",
                "开放许可来源 · 筛选、分页与收藏", () -> showOnline(false));
        design.text(onlineSection, "点击作品预览原图；长按可收藏、查看来源与许可。", 12, MUTED, 6);

        LinearLayout liveSection = homeSection("动态壁纸");
        design.row(liveSection, UiGlyph.VIDEO, "极光山峦",
                "实时绘制的极光、星空与山脊", () -> openLive(false));
        design.row(liveSection, UiGlyph.CLOCK, "动态时辰",
                "随一天中的时辰变化天色", () -> openLive(true));

        LinearLayout featuredSection = homeSection("精选壁纸");
        for (String entry : WallpaperCatalog.ids()) {
            design.row(featuredSection, UiGlyph.IMAGE, WallpaperCatalog.title(entry),
                    WallpaperCatalog.author(entry) + " · CC0 摄影", () -> openCatalog(entry));
        }

        LinearLayout photosSection = homeSection("我的照片");
        design.row(photosSection, UiGlyph.IMAGE, "选择手机照片",
                "从系统相册授权一张照片并调整取景", this::pickPhoto);
        design.text(photosSection, "从电脑壁纸库发送的照片会自动进入预览；可在电脑端重新发送。",
                12, MUTED, 6);
    }

    private LinearLayout homeSection(String name) {
        heading(name);
        return design.card(body, 6);
    }

    private void showOnline(boolean refresh) {
        clearPage();
        kind = MODE_GALLERY;
        design.back(body, "在线图库", () -> home(""));
        label("聚合开放许可图源；先核验作者、许可与格式，再展示。", 12, false);
        LinearLayout state = design.card(body, 8);
        boolean loading = refresh || listing == null;
        statusTitle = design.title(state, loading ? "正在读取在线图库…" : "图库状态", 15, 0);
        status = design.text(state, loading ? "正在连接各个来源，通常只需几秒。" : "", 12, MUTED, 4);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        Button refreshButton = design.button(state, loading ? "正在读取…" : "刷新图库", false, () -> showOnline(true));
        refreshButton.setEnabled(!loading);
        refreshButton.setAlpha(loading ? 0.45f : 1f);
        int token = generation;
        if (listing != null && !refresh) {
            renderOnlinePage(token);
            return;
        }
        pendingGallery = galleryWorker.submit(() -> {
            try {
                WallpaperOnline.Listing received = onlineCatalog().listing(refresh);
                runOnUiThread(() -> {
                    if (token != generation) return;
                    listing = received;
                    showOnline(false);
                });
            } catch (Exception failure) {
                runOnUiThread(() -> {
                    if (token != generation) return;
                    onlineLoadFailed(refreshButton);
                });
            }
        });
    }

    private void onlineLoadFailed(Button refreshButton) {
        statusTitle.setText("在线图库读取失败");
        statusTitle.setTextColor(CompanionUi.RED);
        status.setText("图库读取失败。请检查手机网络后重试；已缓存图片不受影响。");
        refreshButton.setText("重试读取");
        refreshButton.setEnabled(true);
        refreshButton.setAlpha(1f);
        if (listing != null) {
            design.button((LinearLayout) refreshButton.getParent(), "继续浏览当前目录", false, () -> showOnline(false));
        }
    }

    private void renderFilters() {
        LinearLayout panel = design.card(body, 10);
        design.title(panel, "筛选图库", 15, 0);
        design.text(panel, "来源与题材可组合；「我的收藏」只保存于本机。", 12, MUTED, 4);
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(getResources().getConfiguration().screenWidthDp >= 520
                ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        LinearLayout.LayoutParams rowParams = new LinearLayout.LayoutParams(-1, -2);
        rowParams.topMargin = dp(8);
        panel.addView(row, rowParams);
        filter(row, "来源", PROVIDERS, true);
        filter(row, "题材", CATEGORIES, false);
        if (!ALL_PROVIDERS.equals(provider) || !ALL_CATEGORIES.equals(category)) {
            design.button(panel, "清除筛选", false, () -> {
                provider = ALL_PROVIDERS;
                category = ALL_CATEGORIES;
                onlinePage = 0;
                showOnline(false);
            });
        }
    }

    private void filter(LinearLayout row, String name, String[] values, boolean byProvider) {
        LinearLayout cell = design.column();
        boolean horizontal = row.getOrientation() == LinearLayout.HORIZONTAL;
        LinearLayout.LayoutParams cellParams = horizontal
                ? new LinearLayout.LayoutParams(0, -2, 1)
                : new LinearLayout.LayoutParams(-1, -2);
        if (row.getChildCount() > 0) {
            if (horizontal) cellParams.leftMargin = dp(10);
            else cellParams.topMargin = dp(8);
        }
        row.addView(cell, cellParams);
        design.text(cell, name, 12, MUTED, 0);
        android.widget.Spinner select = new android.widget.Spinner(this);
        String current = byProvider ? provider : category;
        android.widget.ArrayAdapter<String> choices = new android.widget.ArrayAdapter<>(this,
                android.R.layout.simple_spinner_item, values);
        choices.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        select.setAdapter(choices);
        select.setSelection(Math.max(0, Arrays.asList(values).indexOf(current)));
        select.setContentDescription(name + "，" + current);
        cell.addView(select, new LinearLayout.LayoutParams(-1, dp(48)));
        select.setOnItemSelectedListener(new android.widget.AdapterView.OnItemSelectedListener() {
            public void onNothingSelected(android.widget.AdapterView<?> parent) {}
            public void onItemSelected(android.widget.AdapterView<?> parent, View view, int pos, long itemId) {
                if (!select.isAttachedToWindow() || values[pos].equals(byProvider ? provider : category)) return;
                if (byProvider) provider = values[pos]; else category = values[pos];
                select.setContentDescription(name + "，" + values[pos]);
                onlinePage = 0;
                showOnline(false);
            }
        });
    }

    private boolean favorite(String id) {
        return getSharedPreferences("wallpaper-favorites",MODE_PRIVATE).getBoolean(id,false);
    }

    private void options(View anchor, WallpaperOnline.Photo photo) {
        android.widget.PopupMenu menu = new android.widget.PopupMenu(this,anchor);
        menu.getMenu().add(0,1,0,"预览壁纸");
        menu.getMenu().add(0,2,1,favorite(photo.id) ? "取消收藏" : "收藏壁纸");
        menu.getMenu().add(0,3,2,"查看作品来源");
        menu.getMenu().add(0,4,3,"查看许可信息");
        menu.setOnMenuItemClickListener(item -> {
            if (item.getItemId() == 1) openStatic(ONLINE,photo.id,null);
            else if (item.getItemId() == 2) {
                boolean save = !favorite(photo.id);
                android.content.SharedPreferences.Editor edit = getSharedPreferences("wallpaper-favorites",MODE_PRIVATE).edit();
                if (save) edit.putBoolean(photo.id,true); else edit.remove(photo.id);
                edit.apply();
                updateFavoriteLabel(anchor, photo);
                android.widget.Toast.makeText(this, save ? "已加入我的收藏" : "已取消收藏", android.widget.Toast.LENGTH_SHORT).show();
                if (FAVORITES.equals(provider)) showOnline(false);
            } else {
                String link = item.getItemId() == 4 ? photo.licenseUrl : photo.source;
                try { startActivity(new Intent(Intent.ACTION_VIEW,Uri.parse(link))); }
                catch (ActivityNotFoundException e) { android.widget.Toast.makeText(this,"手机没有可打开链接的浏览器",android.widget.Toast.LENGTH_SHORT).show(); }
            }
            return true;
        });
        menu.show();
    }

    private void updateFavoriteLabel(View anchor, WallpaperOnline.Photo photo) {
        boolean saved = favorite(photo.id);
        String meta = photo.provider + " · " + photo.credit() + (saved ? " · 已收藏" : "");
        if (anchor instanceof LinearLayout) {
            LinearLayout tile = (LinearLayout) anchor;
            if (tile.getChildCount() > 2 && tile.getChildAt(2) instanceof TextView) {
                ((TextView) tile.getChildAt(2)).setText(meta);
            }
        }
        anchor.setContentDescription(photo.title + "，" + photo.provider + "，" + photo.credit()
                + (saved ? "，已收藏" : "") + "。点击预览，长按查看收藏、来源与许可。");
    }

    private int providerCount(List<WallpaperOnline.Photo> photos) {
        List<String> providers = new ArrayList<>();
        for (WallpaperOnline.Photo photo : photos) {
            if (!providers.contains(photo.provider)) providers.add(photo.provider);
        }
        return providers.size();
    }

    private void renderOnlinePage(int token) {
        String missing = listing.missing == null ? "" : listing.missing;
        boolean incomplete = !missing.isEmpty();
        statusTitle.setText(listingStatusTitle(listing.cached, missing));
        statusTitle.setTextColor(incomplete || listing.cached ? CompanionUi.AMBER : CompanionUi.GREEN);
        status.setText(listingStatusDetail(listing.photos.size(), providerCount(listing.photos),
                listing.cached, missing, listing.updated));
        renderFilters();

        List<WallpaperOnline.Photo> filtered = new ArrayList<>();
        for (WallpaperOnline.Photo p : listing.photos) {
            if (onlineMatches(p.provider, p.category, favorite(p.id), provider, category)) filtered.add(p);
        }
        if (filtered.isEmpty()) {
            renderOnlineEmpty(listing.photos.size());
            return;
        }

        int pagesTotal = pageCount(filtered.size(), PAGE_SIZE);
        onlinePage = clampPage(onlinePage, filtered.size(), PAGE_SIZE);
        LinearLayout pager = design.card(body, 10);
        design.text(pager, pageSummary(filtered.size(), listing.photos.size(), onlinePage, pagesTotal), 13, INK, 0);
        LinearLayout pages = new LinearLayout(this);
        pages.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams pagerParams = new LinearLayout.LayoutParams(-1, -2);
        pagerParams.topMargin = dp(8);
        pager.addView(pages, pagerParams);
        Button previous = pageButton(pages, "上一页", onlinePage > 0, () -> {
            onlinePage--;
            showOnline(false);
        });
        ((LinearLayout.LayoutParams) previous.getLayoutParams()).rightMargin = dp(4);
        TextView number = new TextView(this);
        number.setText((onlinePage + 1) + " / " + pagesTotal);
        number.setContentDescription("第 " + (onlinePage + 1) + " 页，共 " + pagesTotal + " 页");
        number.setGravity(Gravity.CENTER);
        number.setTextColor(MUTED);
        number.setTextSize(13);
        pages.addView(number, new LinearLayout.LayoutParams(0, -2, 1));
        Button next = pageButton(pages, "下一页", onlinePage + 1 < pagesTotal, () -> {
            onlinePage++;
            showOnline(false);
        });
        ((LinearLayout.LayoutParams) next.getLayoutParams()).leftMargin = dp(4);

        TextView hint = label("点击预览原图；长按作品可收藏、查看来源与许可。", 12, false);
        hint.setPadding(0, dp(10), 0, 0);
        int start = onlinePage * PAGE_SIZE;
        List<WallpaperOnline.Photo> photos = filtered.subList(start, Math.min(start + PAGE_SIZE, filtered.size()));
        List<ImageView> images = new ArrayList<>();
        LinearLayout row = null;
        for (int i = 0; i < photos.size(); i++) {
            if (i % 2 == 0) {
                row = new LinearLayout(this);
                LinearLayout.LayoutParams band = new LinearLayout.LayoutParams(-1, -2);
                band.topMargin = dp(10);
                body.addView(row, band);
            }
            WallpaperOnline.Photo item = photos.get(i);
            boolean saved = favorite(item.id);
            LinearLayout tile = design.column();
            tile.setPadding(dp(8), dp(8), dp(8), dp(8));
            tile.setBackground(design.touch(Color.WHITE, CompanionUi.LINE, 12));
            LinearLayout.LayoutParams cell = new LinearLayout.LayoutParams(0, -1, 1);
            if (i % 2 != 0) cell.leftMargin = dp(8);
            row.addView(tile, cell);
            ImageView thumbnail = new ImageView(this);
            thumbnail.setBackground(design.shape(PAPER, 0, 8));
            thumbnail.setClipToOutline(true);
            thumbnail.setScaleType(ImageView.ScaleType.CENTER_CROP);
            thumbnail.setImageDrawable(new UiGlyph(UiGlyph.IMAGE, MUTED));
            tile.addView(thumbnail, new LinearLayout.LayoutParams(-1, dp(104)));
            images.add(thumbnail);
            design.text(tile, item.title, 14, INK, 8).setMaxLines(2);
            design.text(tile, item.provider + " · " + item.credit() + (saved ? " · 已收藏" : ""), 12, MUTED, 4).setMaxLines(1);
            tile.setContentDescription(item.title + "，" + item.provider + "，" + item.credit()
                    + (saved ? "，已收藏" : "") + "。点击预览，长按查看收藏、来源与许可。");
            tile.setTooltipText("长按查看收藏、来源与许可");
            tile.setFocusable(true);
            tile.setOnLongClickListener(v -> { options(v,item); return true; });
            tile.setOnClickListener(v -> openStatic(ONLINE, item.id, null));
        }
        pendingGallery = galleryWorker.submit(() -> {
            for (int i = 0; i < photos.size() && !Thread.currentThread().isInterrupted(); i++) {
                ImageView target = images.get(i);
                try {
                    android.graphics.Bitmap bitmap = onlineCatalog().thumbnail(photos.get(i));
                    if (bitmap == null) continue;
                    runOnUiThread(() -> {
                        if (token == generation) target.setImageBitmap(bitmap);
                        else bitmap.recycle();
                    });
                } catch (IOException ignored) {
                    // The tile remains usable and can retry the original on demand.
                }
            }
        });
    }

    private Button pageButton(LinearLayout parent, String text, boolean enabled, Runnable action) {
        Button control = design.button(parent, text, false, action);
        control.setLayoutParams(new LinearLayout.LayoutParams(0, -2, 1));
        control.setEnabled(enabled);
        control.setAlpha(enabled ? 1f : 0.45f);
        return control;
    }

    private void renderOnlineEmpty(int total) {
        boolean favorites = FAVORITES.equals(provider);
        boolean catalogEmpty = total == 0;
        LinearLayout empty = design.card(body, 12);
        design.title(empty, emptyTitle(catalogEmpty, favorites), 16, 0);
        design.text(empty, emptyDetail(catalogEmpty, favorites), 13, MUTED, 6);
        if (!catalogEmpty) design.text(empty, "当前筛选：" + provider + " · " + category, 12, MUTED, 4);
        if (catalogEmpty) {
            design.button(empty, "重新读取图库", true, () -> showOnline(true));
            return;
        }
        design.button(empty, favorites ? "浏览全部作品" : "清除筛选", true, () -> {
            provider = ALL_PROVIDERS;
            category = ALL_CATEGORIES;
            onlinePage = 0;
            showOnline(false);
        });
        if (favorites) design.text(empty, "提示：长按任意作品可收藏或取消收藏。", 12, MUTED, 6);
    }

    private void openCatalog(String requested) {
        if (!Arrays.asList(WallpaperCatalog.ids()).contains(requested)) {
            home("未找到这张精选壁纸，请重新选择。");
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

    private void openLive(boolean timeOfDay) {
        WallpaperManager manager = getSystemService(WallpaperManager.class);
        if (!manager.isWallpaperSupported() || !manager.isSetWallpaperAllowed()) {
            home("当前设备或用户策略限制了壁纸设置。");
            return;
        }
        Intent systemPreview = new Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER)
                .putExtra(WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT,
                        new ComponentName(this, timeOfDay ? StepXLiveWallpaper.class : AmbientWallpaperService.class));
        try {
            startActivityForResult(systemPreview, LIVE);
        } catch (ActivityNotFoundException | SecurityException unavailable) {
            try {
                home(timeOfDay ? "请在系统列表中选择「时辰壁纸」。" : "请在系统列表中选择「极光山峦」。");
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
            home(result == RESULT_OK ? "系统已完成动态壁纸设置。" : "");
        }
    }

    private Size screenSize() {
        Rect bounds = getWindowManager().getMaximumWindowMetrics().getBounds();
        return new Size(bounds.width(), bounds.height());
    }

    private void showPreview() {
        clearPage();
        WallpaperOnline.Photo onlinePhoto = ONLINE.equals(kind) && online != null ? online.photo(id) : null;
        String name = CATALOG.equals(kind) ? WallpaperCatalog.title(id)
                : ONLINE.equals(kind) ? (onlinePhoto == null ? "在线壁纸" : onlinePhoto.title)
                : PHOTO.equals(kind) ? "手机照片" : "电脑传入的图片";
        design.back(body, "预览壁纸", this::leavePreview);
        label(name, 21, true);
        Size screen = screenSize();
        label(screen.getWidth() + " × " + screen.getHeight() + " · 壁纸预览", 14, false);
        preview = new ImageView(this);
        preview.setContentDescription("壁纸裁切预览");
        preview.setScaleType(ImageView.ScaleType.FIT_CENTER);
        int height = Math.min(dp(346), getWindowManager().getCurrentWindowMetrics().getBounds().height() * 4 / 10);
        LinearLayout.LayoutParams frame = new LinearLayout.LayoutParams(-1, height);
        frame.topMargin = dp(10);
        body.addView(preview, frame);
        if (CATALOG.equals(kind)) label(WallpaperCatalog.credit(id), 13, false);
        if (onlinePhoto != null) label(onlinePhoto.credit() + " · " + onlinePhoto.license + " · " + onlinePhoto.provider, 13, false);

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
        apply = design.button(body, "设为壁纸", true, this::applySelected);
        int[][] states = { { android.R.attr.state_enabled }, {} };
        apply.setBackgroundTintList(new ColorStateList(states, new int[] { INK, CompanionUi.LINE }));
        apply.setTextColor(new ColorStateList(states, new int[] { Color.WHITE, MUTED }));
        loadPreview();
    }

    private void leavePreview() {
        if (applying) return;
        if (ONLINE.equals(kind)) showOnline(false);
        else home("");
    }

    @Override public void onBackPressed() {
        if (applying) return;
        if (isStatic()) leavePreview();
        else if (MODE_GALLERY.equals(kind)) home("");
        else super.onBackPressed();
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
        if (CATALOG.equals(sourceKind)) return ImageDecoder.createSource(WallpaperCatalog.load(this, sourceId));
        if (ONLINE.equals(sourceKind)) return ImageDecoder.createSource(onlineCatalog().original(sourceId));
        if (PHOTO.equals(sourceKind)) return ImageDecoder.createSource(getContentResolver(), uri);
        if (LOCAL.equals(sourceKind) && validLocalImportId(sourceId)) {
            File directory = new File(getCacheDir(), "wallpaper-imports").getCanonicalFile();
            File image = new File(directory, sourceId).getCanonicalFile();
            if (directory.equals(image.getParentFile()) && image.isFile()) return ImageDecoder.createSource(image);
            throw new IOException("未找到传入的图片，请从电脑重新发送");
        }
        throw new IOException("图片来源无效");
    }

    private synchronized WallpaperOnline onlineCatalog() throws IOException {
        if (online == null) {
            try {
                online = new WallpaperOnline(this);
            } catch (Exception error) {
                throw new IOException("无法读取内置图库目录", error);
            }
        }
        return online;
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
        if (bold) label.setTypeface(CompanionUi.MEDIUM);
        label.setPadding(0, dp(3), 0, dp(3));
        body.addView(label);
        return label;
    }

    private void heading(String text) {
        label(text, 19, true).setPadding(0, dp(15), 0, dp(3));
    }

    private Button button(String text, Runnable action) {
        return design.button(body, text, false, action);
    }
}
