package com.stepx.companion.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.util.List;
import java.util.Locale;

/** Native embeddable app-store surface: ranking, categories, install state and explicit install flow. */
final class PhoneAppStoreUi {
    private static final int PAGE_SIZE = 10;
    private final Activity activity;
    private final CompanionUi design;
    private final PhoneAppStore store;
    private LinearLayout chips, list;
    private TextView status, pageLabel;
    private EditText search;
    private String category = PhoneAppStore.CATEGORY_ALL;
    private int page;
    private boolean rendering;

    PhoneAppStoreUi(Activity activity, CompanionUi design) {
        this.activity = activity;
        this.design = design;
        this.store = new PhoneAppStore(activity);
    }

    void attach(LinearLayout parent) {
        search = input(parent);
        HorizontalScrollView scroll = new HorizontalScrollView(activity);
        scroll.setHorizontalScrollBarEnabled(false);
        chips = new LinearLayout(activity);
        chips.setPadding(0, dp(10), 0, 0);
        scroll.addView(chips);
        parent.addView(scroll, new LinearLayout.LayoutParams(-1, dp(54)));
        status = design.text(parent, "", 13, CompanionUi.MUTED, 4);
        list = design.column();
        parent.addView(list);
        LinearLayout pager = new LinearLayout(activity);
        pager.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, dp(50));
        lp.topMargin = dp(4);
        parent.addView(pager, lp);
        button(pager, "上一页", false, () -> { if (page > 0) { page--; render(); } });
        pageLabel = new TextView(activity);
        pageLabel.setGravity(Gravity.CENTER);
        pageLabel.setTextSize(13);
        pageLabel.setTextColor(CompanionUi.MUTED);
        pager.addView(pageLabel, new LinearLayout.LayoutParams(0, -1, 1));
        button(pager, "下一页", false, () -> {
            if ((page + 1) * PAGE_SIZE < filtered().size()) { page++; render(); }
        });
        render();
    }

    void refresh() {
        store.refreshInstalledStates();
        render();
    }

    boolean handleInstallResult(Intent intent) {
        boolean handled = store.handleInstallResult(intent);
        if (handled) {
            store.refreshInstalledStates();
            render();
        }
        return handled;
    }


    void close() {
        store.close();
    }

    private EditText input(LinearLayout parent) {
        EditText input = new EditText(activity);
        input.setHint("搜索应用、开发者或分类");
        input.setSingleLine(true);
        input.setTextSize(15);
        input.setTextColor(CompanionUi.INK);
        input.setHintTextColor(CompanionUi.MUTED);
        input.setPadding(dp(14), 0, dp(14), 0);
        input.setBackground(design.shape(Color.WHITE, CompanionUi.LINE, 10));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, dp(48));
        lp.topMargin = dp(10);
        parent.addView(input, lp);
        input.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) { page = 0; render(); }
            @Override public void afterTextChanged(Editable s) {}
        });
        return input;
    }

    private List<PhoneAppStore.App> filtered() {
        return store.filter(category, search == null ? "" : search.getText().toString());
    }

    private void render() {
        if (rendering || chips == null || list == null) return;
        rendering = true;
        try {
            renderChips();
            List<PhoneAppStore.App> rows = filtered();
            int pages = Math.max(1, (rows.size() + PAGE_SIZE - 1) / PAGE_SIZE);
            if (page >= pages) page = pages - 1;
            int start = page * PAGE_SIZE;
            int end = Math.min(rows.size(), start + PAGE_SIZE);
            list.removeAllViews();
            PhoneAppStore.Catalog catalog = store.catalog();
            if (catalog.isEmpty()) {
                LinearLayout empty = design.card(list, 12);
                design.title(empty, "应用目录暂不可用", 16, 0);
                design.text(empty, "内置目录为空或没有通过安全校验。壁纸、搜索和其他伴侣功能不受影响。", 14, CompanionUi.MUTED, 8);
            } else if (rows.isEmpty()) {
                LinearLayout empty = design.card(list, 12);
                design.title(empty, "没有找到匹配应用", 16, 0);
                design.text(empty, "换个关键词，或切换上方分类。", 14, CompanionUi.MUTED, 8);
            }
            for (int i = start; i < end; i++) appCard(rows.get(i));
            status.setText(catalog.isEmpty() ? "" : "桌面精选目录 · " + catalog.apps().size() + " 个应用 · 安装需系统确认");
            pageLabel.setText((page + 1) + " / " + pages + " 页 · " + rows.size() + " 个应用");
        } finally {
            rendering = false;
        }
    }

    private void renderChips() {
        chips.removeAllViews();
        chip(PhoneAppStore.CATEGORY_ALL, "排行");
        for (PhoneAppStore.Category item : store.catalog().categories()) chip(item.id, item.name);
    }

    private void chip(String id, String label) {
        TextView chip = new TextView(activity);
        chip.setText(label);
        chip.setTextSize(13);
        chip.setGravity(Gravity.CENTER);
        chip.setMinWidth(dp(72));
        chip.setPadding(dp(12), 0, dp(12), 0);
        boolean active = category.equals(id);
        chip.setTextColor(active ? Color.WHITE : CompanionUi.INK);
        chip.setBackground(design.touch(active ? CompanionUi.INK : Color.WHITE, active ? 0 : CompanionUi.LINE, 18));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-2, dp(36));
        lp.rightMargin = dp(8);
        chips.addView(chip, lp);
        chip.setOnClickListener(v -> { category = id; page = 0; render(); });
    }

    private void appCard(PhoneAppStore.App app) {
        LinearLayout card = design.card(list, 12);
        LinearLayout top = new LinearLayout(activity);
        top.setGravity(Gravity.CENTER_VERTICAL);
        card.addView(top);
        TextView rank = new TextView(activity);
        int rankNumber = store.catalog().rankOf(app);
        rank.setText(rankNumber > 0 ? String.valueOf(rankNumber) : "·");
        rank.setTextSize(15);
        rank.setTypeface(CompanionUi.MEDIUM);
        rank.setTextColor(rankNumber <= 10 ? CompanionUi.AMBER : CompanionUi.MUTED);
        rank.setGravity(Gravity.CENTER);
        top.addView(rank, new LinearLayout.LayoutParams(dp(30), dp(50)));
        ImageView icon = new ImageView(activity);
        icon.setScaleType(ImageView.ScaleType.CENTER_CROP);
        icon.setBackground(design.shape(0xfff1f1f4, 0, 12));
        LinearLayout.LayoutParams ip = new LinearLayout.LayoutParams(dp(50), dp(50));
        ip.leftMargin = dp(2);
        top.addView(icon, ip);
        icon.setTag(app.packageName);
        store.loadIcon(app, new PhoneAppStore.IconCallback() {
            @Override public void onIcon(PhoneAppStore.App item, Bitmap bitmap) {
                if (app.packageName.equals(icon.getTag())) icon.setImageBitmap(bitmap);
            }
            @Override public void onIconError(PhoneAppStore.App item, String message) {}
        });
        LinearLayout labels = design.column();
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, -2, 1);
        lp.leftMargin = dp(12);
        top.addView(labels, lp);
        TextView name = design.title(labels, app.name, 16, 0);
        name.setMaxLines(1);
        design.text(labels, app.summary.isEmpty() ? app.developer : app.summary, 12, CompanionUi.MUTED, 3).setMaxLines(2);
        PhoneAppStore.ButtonState state = store.buttonState(app);
        Button action = button(top, state.label, state.action != PhoneAppStore.ButtonAction.OPEN, () -> activate(app));
        action.setEnabled(state.enabled);
        action.setAlpha(state.enabled ? 1f : 0.5f);
        LinearLayout.LayoutParams bp = (LinearLayout.LayoutParams) action.getLayoutParams();
        bp.width = dp(92);
        bp.leftMargin = dp(8);
        action.setLayoutParams(bp);
        String meta = "v" + app.versionName + " · " + size(app.sizeBytes) + " · " + store.catalog().categoryName(app.category);
        if (app.rating > 0) meta += " · " + String.format(Locale.ROOT, "%.1f 分", app.rating);
        design.text(card, meta, 12, CompanionUi.MUTED, 8);
        String operation = store.installOperationMessage(app);
        String stateText = PhoneAppStore.installStateLabel(state.state) + (operation.isEmpty() ? "" : " · " + operation);
        design.text(card, stateText, 12, state.state == PhoneAppStore.InstallState.INSTALLED ? CompanionUi.GREEN : state.state == PhoneAppStore.InstallState.FAILED ? CompanionUi.RED : CompanionUi.MUTED, 4);
        card.setOnClickListener(v -> detail(app));
    }

    private void detail(PhoneAppStore.App app) {
        ScrollView scroll = new ScrollView(activity);
        LinearLayout box = design.column();
        box.setPadding(dp(20), dp(14), dp(20), dp(14));
        scroll.addView(box);
        design.title(box, app.name, 20, 0);
        design.text(box, app.developer + " · " + store.catalog().categoryName(app.category), 13, CompanionUi.MUTED, 6);
        if (!app.summary.isEmpty()) design.text(box, app.summary, 14, CompanionUi.INK, 12);
        if (!app.description.isEmpty()) design.text(box, app.description, 14, CompanionUi.INK, 10);
        design.title(box, "来源与规格", 15, 16);
        design.text(box, "版本 v" + app.versionName + "（" + app.versionCode + "）\n大小 " + size(app.sizeBytes) +
                "\n更新 " + app.updatedAt + "\n完整性 " + (app.hasChecksum() ? "SHA-256 已固定" : "进行包名、版本与 APK 格式校验"), 13, CompanionUi.MUTED, 6);
        AlertDialog dialog = new AlertDialog.Builder(activity).setView(scroll).create();
        PhoneAppStore.ButtonState state = store.buttonState(app);
        Button install = design.button(box, state.label, true, () -> { dialog.dismiss(); activate(app); });
        install.setEnabled(state.enabled);
        design.button(box, "关闭", false, dialog::dismiss);
        dialog.show();
    }

    private void activate(PhoneAppStore.App app) {
        PhoneAppStore.ButtonState state = store.buttonState(app);
        if (state.action == PhoneAppStore.ButtonAction.OPEN) {
            try { store.open(app); } catch (Exception error) { toast(error.getMessage()); }
            return;
        }
        if (!store.canRequestPackageInstalls()) {
            toast(store.installPermissionMessage());
            activity.startActivity(store.installPermissionSettingsIntent());
            return;
        }
        new AlertDialog.Builder(activity)
                .setTitle((state.action == PhoneAppStore.ButtonAction.UPDATE ? "更新" : "安装") + app.name + "？")
                .setMessage("版本 v" + app.versionName + " · " + size(app.sizeBytes) + "\n\nStepX 会先下载并校验 APK；随后由 Android 系统安装器展示最终确认。StepX 不会静默安装，也不会清除现有数据。")
                .setNegativeButton("取消", null)
                .setPositiveButton("继续", (d, w) -> {
                    hideKeyboard();
                    store.install(app, (item, installState, message) -> {
                        store.refreshInstalledStates();
                        render();
                    });
                    render();
                }).show();
    }

    private Button button(LinearLayout parent, String label, boolean primary, Runnable action) {
        Button button = new Button(activity);
        button.setText(label);
        design.styleButton(button, primary);
        button.setMinHeight(dp(42));
        button.setPadding(dp(8), 0, dp(8), 0);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-2, dp(42));
        parent.addView(button, lp);
        button.setOnClickListener(v -> action.run());
        return button;
    }

    private String size(long bytes) {
        if (bytes <= 0) return "大小未知";
        if (bytes >= 1073741824) return String.format(Locale.ROOT, "%.1f GB", bytes / 1073741824.0);
        return String.format(Locale.ROOT, "%.1f MB", bytes / 1048576.0);
    }

    private void hideKeyboard() {
        if (search == null) return;
        InputMethodManager imm = (InputMethodManager) activity.getSystemService(Activity.INPUT_METHOD_SERVICE);
        imm.hideSoftInputFromWindow(search.getWindowToken(), 0);
        search.clearFocus();
    }

    private void toast(String message) {
        if (message != null && !message.isEmpty()) android.widget.Toast.makeText(activity, message, android.widget.Toast.LENGTH_LONG).show();
    }

    private int dp(float value) {
        return Math.round(value * activity.getResources().getDisplayMetrics().density);
    }
}
