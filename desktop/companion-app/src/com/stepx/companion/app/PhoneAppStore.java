package com.stepx.companion.app;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;

import javax.net.ssl.HttpsURLConnection;

/**
 * Reusable phone app-store core.
 *
 * <p>The catalog is deliberately JSON driven.  When integration adds
 * res/raw/app_store_catalog.json it is loaded through the resource name
 * "app_store_catalog"; until then every loader falls back to a valid empty
 * catalog instead of crashing.  The expected schema is:
 *
 * <pre>
 * {
 *   "version": 1,
 *   "categories": [{"id":"tools", "name":"效率工具", "rank":1}],
 *   "apps": [{
 *     "id":"stable-id",
 *     "packageName":"com.example.app",
 *     "name":"示例应用",
 *     "category":"tools",
 *     "summary":"一句话介绍",
 *     "description":"详情",
 *     "developer":"开发者",
 *     "versionName":"1.2.3",
 *     "versionCode":123,
 *     "minSdk":23,
 *     "sizeBytes":123456,
 *     "sha256":"64 lower-case hex chars, optional but recommended",
 *     "downloadUrl":"https://cdn.example.com/app.apk",
 *     "iconUrl":"https://cdn.example.com/icon.png",
 *     "rating":4.8,
 *     "downloads":100000,
 *     "rank":1,
 *     "updatedAt":"2026-01-01",
 *     "permissions":["网络"]
 *   }]
 * }
 * </pre>
 *
 * Rows with unsafe URLs, malformed package names, missing versions or oversized
 * packages are rejected while the rest of the catalog remains usable.
 */
public final class PhoneAppStore {
    public static final String CATEGORY_ALL = "all";
    public static final String APK_MIME = "application/vnd.android.package-archive";
    public static final String ACTION_INSTALL_RESULT = "com.stepx.companion.app.STORE_INSTALL_RESULT";
    public static final String EXTRA_INSTALL_PACKAGE = "com.stepx.companion.app.extra.INSTALL_PACKAGE";
    static final String RESULT_COMPONENT = "com.stepx.companion.app.StoreInstallResult";
    public static final String EXTRA_INSTALL_NAME = "com.stepx.companion.app.extra.INSTALL_NAME";
    public static final String EXTRA_INSTALL_SESSION_ID = "com.stepx.companion.app.extra.INSTALL_SESSION_ID";
    public static final int MAX_CATALOG_CHARS = 1024 * 1024;
    public static final int MAX_ICON_BYTES = 2 * 1024 * 1024;
    public static final long MAX_APK_BYTES = 512L * 1024L * 1024L;
    private static final int MAX_URL_CHARS = 2048;
    private static final int MAX_REDIRECTS = 3;
    private static final int CONNECT_TIMEOUT_MS = 10000;
    private static final int READ_TIMEOUT_MS = 15000;
    private static final long TRANSFER_DEADLINE_NS = TimeUnit.SECONDS.toNanos(180);
    private static final long INSTALLING_TIMEOUT_MS = TimeUnit.MINUTES.toMillis(30);
    private static final String FALLBACK_JSON = "{\"version\":1,\"categories\":[],\"apps\":[]}";

    public enum InstallState {
        NOT_INSTALLED,
        INSTALLED,
        UPDATE_AVAILABLE,
        INSTALLING,
        FAILED
    }

    public enum ButtonAction {
        INSTALL,
        OPEN,
        UPDATE,
        RETRY,
        WAIT
    }

    /** Immutable primary-action presentation for both list and detail UI. */
    public static final class ButtonState {
        public final InstallState state;
        public final ButtonAction action;
        public final String label;
        public final boolean enabled;

        private ButtonState(InstallState state, ButtonAction action, String label, boolean enabled) {
            this.state = state;
            this.action = action;
            this.label = label;
            this.enabled = enabled;
        }
    }

    public static final class Category {
        public final String id;
        public final String name;
        public final int rank;

        public Category(String id, String name, int rank) {
            this.id = clean(id, 64).toLowerCase(Locale.ROOT);
            this.name = clean(name, 80);
            this.rank = Math.max(0, rank);
            if (this.id.isEmpty()) throw new IllegalArgumentException("分类编号为空");
            if (this.name.isEmpty()) throw new IllegalArgumentException("分类名称为空");
        }
    }

    /** Immutable validated catalog application row. */
    public static final class App {
        public final String id;
        public final String packageName;
        public final String name;
        public final String category;
        public final String summary;
        public final String description;
        public final String developer;
        public final String versionName;
        public final long versionCode;
        public final int minSdk;
        public final long sizeBytes;
        public final String sha256;
        public final String downloadUrl;
        public final String iconUrl;
        public final double rating;
        public final long downloads;
        public final int rank;
        public final String updatedAt;
        public final List<String> permissions;

        public App(String id, String packageName, String name, String category,
                   String summary, String description, String developer,
                   String versionName, long versionCode, int minSdk, long sizeBytes,
                   String sha256, String downloadUrl, String iconUrl,
                   double rating, long downloads, int rank, String updatedAt,
                   List<String> permissions) {
            packageName = clean(packageName, 256);
            versionName = clean(versionName, 80);
            downloadUrl = clean(downloadUrl, MAX_URL_CHARS);
            iconUrl = clean(iconUrl, MAX_URL_CHARS);
            sha256 = clean(sha256, 64).toLowerCase(Locale.ROOT);
            if (!isValidPackageName(packageName)) throw new IllegalArgumentException("包名无效");
            if (versionName.isEmpty() || versionCode < 0) throw new IllegalArgumentException("版本无效");
            if (!isSafeHttpsUrl(downloadUrl)) throw new IllegalArgumentException("下载地址不安全");
            if (!iconUrl.isEmpty() && !isSafeHttpsUrl(iconUrl)) throw new IllegalArgumentException("图标地址不安全");
            if (!sha256.isEmpty() && !sha256.matches("[0-9a-f]{64}")) throw new IllegalArgumentException("SHA-256 无效");
            if (sizeBytes < 0 || sizeBytes > MAX_APK_BYTES) throw new IllegalArgumentException("应用大小无效");
            if (downloads < 0) throw new IllegalArgumentException("下载量无效");
            this.packageName = packageName;
            this.id = clean(id, 96).isEmpty() ? packageName : clean(id, 96);
            this.name = clean(name, 120);
            if (this.name.isEmpty()) throw new IllegalArgumentException("应用名称为空");
            this.category = clean(category, 64).toLowerCase(Locale.ROOT);
            if (this.category.isEmpty()) throw new IllegalArgumentException("分类为空");
            this.summary = clean(summary, 180);
            this.description = clean(description, 6000);
            this.developer = clean(developer, 120);
            this.versionName = versionName;
            this.versionCode = versionCode;
            this.minSdk = Math.max(1, minSdk);
            this.sizeBytes = sizeBytes;
            this.sha256 = sha256;
            this.downloadUrl = downloadUrl;
            this.iconUrl = iconUrl;
            this.rating = Math.max(0, Math.min(5, rating));
            this.downloads = downloads;
            this.rank = Math.max(0, rank);
            this.updatedAt = clean(updatedAt, 80);
            List<String> copy = new ArrayList<String>();
            if (permissions != null) {
                for (String permission : permissions) {
                    String value = clean(permission, 100);
                    if (!value.isEmpty() && !copy.contains(value) && copy.size() < 40) copy.add(value);
                }
            }
            this.permissions = Collections.unmodifiableList(copy);
        }

        public boolean hasChecksum() {
            return sha256.length() == 64;
        }
    }

    /** Immutable catalog with ranking, category and search helpers. */
    public static final class Catalog {
        private final List<Category> categories;
        private final List<App> apps;
        public final String source;

        public Catalog(List<Category> categoryRows, List<App> appRows, String source) {
            List<App> uniqueApps = new ArrayList<App>();
            Set<String> packages = new HashSet<String>();
            Set<String> ids = new HashSet<String>();
            if (appRows != null) {
                for (App app : appRows) {
                    if (app != null && packages.add(app.packageName) && ids.add(app.id)) uniqueApps.add(app);
                }
            }
            Collections.sort(uniqueApps, new Comparator<App>() {
                @Override public int compare(App left, App right) {
                    return compareRanked(left, right);
                }
            });
            apps = Collections.unmodifiableList(uniqueApps);

            Map<String, Category> ordered = new LinkedHashMap<String, Category>();
            if (categoryRows != null) {
                List<Category> explicit = new ArrayList<Category>();
                for (Category category : categoryRows) {
                    if (category != null && !CATEGORY_ALL.equals(category.id)) explicit.add(category);
                }
                Collections.sort(explicit, new Comparator<Category>() {
                    @Override public int compare(Category left, Category right) {
                        if (left.rank > 0 || right.rank > 0) {
                            if (left.rank <= 0) return 1;
                            if (right.rank <= 0) return -1;
                            if (left.rank != right.rank) return left.rank - right.rank;
                        }
                        return left.name.compareTo(right.name);
                    }
                });
                for (Category category : explicit) ordered.put(category.id, category);
            }
            for (App app : uniqueApps) {
                if (!ordered.containsKey(app.category)) {
                    ordered.put(app.category, new Category(app.category, defaultCategoryName(app.category), 0));
                }
            }
            categories = Collections.unmodifiableList(new ArrayList<Category>(ordered.values()));
            this.source = clean(source, 120);
        }

        public List<Category> categories() {
            return categories;
        }

        public List<App> apps() {
            return apps;
        }

        public boolean isEmpty() {
            return apps.isEmpty();
        }

        public App find(String idOrPackage) {
            String key = clean(idOrPackage, 256);
            if (key.isEmpty()) return null;
            for (App app : apps) {
                if (app.id.equals(key) || app.packageName.equals(key)) return app;
            }
            return null;
        }

        public String categoryName(String id) {
            for (Category category : categories) {
                if (category.id.equals(id)) return category.name;
            }
            return defaultCategoryName(id);
        }

        /** Ranked globally: explicit rank first, then downloads/rating/recency metadata. */
        public List<App> ranked() {
            return apps;
        }

        public List<App> top(int limit) {
            if (limit <= 0 || apps.isEmpty()) return Collections.emptyList();
            return Collections.unmodifiableList(new ArrayList<App>(apps.subList(0, Math.min(limit, apps.size()))));
        }

        /** Case-insensitive multi-token search intersected with an optional category. */
        public List<App> filter(String categoryId, String query) {
            String category = clean(categoryId, 64).toLowerCase(Locale.ROOT);
            List<App> result = new ArrayList<App>();
            for (App app : apps) {
                if (!category.isEmpty() && !CATEGORY_ALL.equals(category) && !app.category.equals(category)) continue;
                if (matchesQuery(app, query)) result.add(app);
            }
            return Collections.unmodifiableList(result);
        }

        public int rankOf(App app) {
            if (app == null) return -1;
            for (int i = 0; i < apps.size(); i++) {
                if (apps.get(i).packageName.equals(app.packageName)) return i + 1;
            }
            return -1;
        }
    }

    /** Version inventory of a package currently present on the phone. */
    public static final class InstalledPackage {
        public final String packageName;
        public final String versionName;
        public final long versionCode;

        public InstalledPackage(String packageName, String versionName, long versionCode) {
            this.packageName = clean(packageName, 256);
            this.versionName = clean(versionName, 80);
            this.versionCode = versionCode;
        }
    }

    public interface InstallListener {
        void onInstallState(App app, InstallState state, String message);
    }

    public interface IconCallback {
        void onIcon(App app, Bitmap bitmap);
        void onIconError(App app, String message);
    }

    public static final class StoreException extends Exception {
        public StoreException(String message) {
            super(message);
        }

        public StoreException(String message, Throwable cause) {
            super(message, cause);
        }
    }

    private static final class Operation {
        volatile boolean active;
        volatile boolean failed;
        volatile String message = "";
        final long startedAt = System.currentTimeMillis();
    }

    private static final class DownloadedApk {
        final File file;
        final String actualVersionName;
        final long actualVersionCode;

        DownloadedApk(File file, String actualVersionName, long actualVersionCode) {
            this.file = file;
            this.actualVersionName = actualVersionName;
            this.actualVersionCode = actualVersionCode;
        }
    }

    private final Context context;
    private final Handler main;
    private final ExecutorService worker;
    private final Map<String, InstalledPackage> installed = new HashMap<String, InstalledPackage>();
    private final ConcurrentHashMap<String, Operation> operations = new ConcurrentHashMap<String, Operation>();
    private final Object iconLock = new Object();
    private final LinkedHashMap<String, Bitmap> memoryIcons =
            new LinkedHashMap<String, Bitmap>(32, 0.75f, true) {
                @Override protected boolean removeEldestEntry(Map.Entry<String, Bitmap> eldest) {
                    return size() > 48;
                }
            };
    private final Set<String> iconTasks = Collections.newSetFromMap(new ConcurrentHashMap<String, Boolean>());
    private volatile Catalog catalog;

    public PhoneAppStore(Context context) {
        this(context, load(context));
    }

    public PhoneAppStore(Context context, Catalog initialCatalog) {
        if (context == null) throw new IllegalArgumentException("Context 为空");
        this.context = context.getApplicationContext() == null ? context : context.getApplicationContext();
        this.main = new Handler(Looper.getMainLooper());
        this.worker = Executors.newFixedThreadPool(2);
        this.catalog = initialCatalog == null ? fallbackCatalog() : initialCatalog;
        refreshInstalledStates();
    }

    public void close() {
        worker.shutdownNow();
    }

    public Catalog catalog() {
        return catalog;
    }

    public void setCatalog(Catalog next) {
        catalog = next == null ? fallbackCatalog() : next;
        refreshInstalledStates();
    }

    /** Re-reads res/raw/app_store_catalog when present, with the same tolerant fallback. */
    public Catalog reloadCatalog() {
        Catalog loaded = load(context);
        setCatalog(loaded);
        return loaded;
    }

    public List<App> filter(String category, String query) {
        return catalog.filter(category, query);
    }

    public synchronized void refreshInstalledStates() {
        Map<String, InstalledPackage> next = new HashMap<String, InstalledPackage>();
        PackageManager manager = context.getPackageManager();
        for (App app : catalog.apps()) {
            try {
                PackageInfo info = manager.getPackageInfo(app.packageName, 0);
                if (info != null) {
                    next.put(app.packageName, new InstalledPackage(
                            info.packageName, info.versionName, info.getLongVersionCode()));
                }
            } catch (Exception missing) {
                // Absence is a normal state, not an error.
            }
        }
        installed.clear();
        installed.putAll(next);
        long now = System.currentTimeMillis();
        for (Map.Entry<String, Operation> row : operations.entrySet()) {
            Operation operation = row.getValue();
            if (operation == null) continue;
            App catalogApp = catalog.find(row.getKey());
            InstalledPackage current = next.get(row.getKey());
            if (catalogApp != null && installedMatches(catalogApp, current)) {
                operations.remove(row.getKey(), operation);
            } else if (operation.active && now - operation.startedAt > INSTALLING_TIMEOUT_MS) {
                operation.active = false;
                operation.failed = true;
                operation.message = "安装未在预期时间内完成";
            }
        }
    }

    public InstalledPackage installedPackage(String packageName) {
        synchronized (this) {
            return installed.get(packageName);
        }
    }

    public InstallState installState(App app) {
        if (app == null) return InstallState.NOT_INSTALLED;
        Operation operation = operations.get(app.packageName);
        InstalledPackage current;
        synchronized (this) {
            current = installed.get(app.packageName);
        }
        return resolveInstallState(app, current,
                operation != null && operation.active,
                operation != null && operation.failed);
    }

    public ButtonState buttonState(App app) {
        return buttonForState(installState(app));
    }

    /** Last user-facing progress or failure text for an install operation, or an empty string. */
    public String installOperationMessage(App app) {
        if (app == null) return "";
        Operation operation = operations.get(app.packageName);
        return operation == null ? "" : operation.message;
    }

    /**
     * Starts a user-visible install/update flow.  This method never installs
     * silently: after validated download bytes are staged, Android's installer
     * intent is opened and the user must confirm in the system UI.
     */
    public void install(final App app, final InstallListener listener) {
        if (app == null) {
            notifyInstall(listener, null, InstallState.FAILED, "应用信息为空");
            return;
        }
        Operation existing = operations.get(app.packageName);
        if (existing != null && existing.active) {
            notifyInstall(listener, app, InstallState.INSTALLING, "安装已在进行");
            return;
        }
        final Operation operation = new Operation();
        operation.active = true;
        operation.failed = false;
        operation.message = "正在准备下载";
        operations.put(app.packageName, operation);
        notifyInstall(listener, app, InstallState.INSTALLING, operation.message);
        worker.execute(new Runnable() {
            @Override public void run() {
                DownloadedApk apk = null;
                try {
                    if (app.minSdk > Build.VERSION.SDK_INT) {
                        throw new StoreException("此应用需要 Android API " + app.minSdk + " 或更高版本");
                    }
                    if (!canRequestPackageInstalls()) {
                        throw new StoreException(installPermissionMessage());
                    }
                    apk = downloadAndVerify(app);
                    operation.message = "正在准备系统安装确认";
                    notifyInstall(listener, app, InstallState.INSTALLING, operation.message);
                    commitSessionInstaller(app, apk.file);
                } catch (final Exception error) {
                    if (apk != null) apk.file.delete();
                    operation.active = false;
                    operation.failed = true;
                    operation.message = error.getMessage() == null ? "安装准备失败" : error.getMessage();
                    main.post(new Runnable() {
                        @Override public void run() {
                            notifyInstall(listener, app, InstallState.FAILED, operation.message);
                        }
                    });
                }
            }
        });
    }

    /**
     * Applies a PackageInstaller status delivered to MainActivity.  Success is
     * accepted only after PackageManager confirms the catalog version is present;
     * merely having an older package installed is never treated as a successful update.
     */
    public boolean handleInstallResult(Intent intent) {
        if (intent == null || !ACTION_INSTALL_RESULT.equals(intent.getAction())) return false;
        String packageName = clean(intent.getStringExtra(EXTRA_INSTALL_PACKAGE), 256);
        if (!isValidPackageName(packageName)) return true;
        App app = catalog.find(packageName);
        if (app == null) return true;
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, Integer.MIN_VALUE);
        Operation operation = operations.get(packageName);
        if (operation == null) {
            operation = new Operation();
            operations.put(packageName, operation);
        }
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            operation.active = true;
            operation.failed = false;
            operation.message = "等待你在系统安装器中确认";
            return true;
        }
        if (status == PackageInstaller.STATUS_SUCCESS) {
            refreshInstalledStates();
            InstalledPackage current = installedPackage(packageName);
            if (installedMatches(app, current)) {
                operations.remove(packageName, operation);
            } else {
                operation.active = false;
                operation.failed = true;
                operation.message = "系统返回成功，但手机中的应用版本未更新到目录版本";
            }
            return true;
        }
        if (status == Integer.MIN_VALUE) return true;
        operation.active = false;
        operation.failed = true;
        operation.message = installFailureText(status, intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE));
        return true;
    }

    static boolean installedMatches(App app, InstalledPackage installed) {
        if (app == null || installed == null || !app.packageName.equals(installed.packageName)) return false;
        if (app.versionCode > 0 && installed.versionCode > 0) return installed.versionCode >= app.versionCode;
        return compareVersions(installed.versionName, app.versionName) >= 0;
    }

    static String installFailureText(int status, String platformMessage) {
        String text;
        if (status == PackageInstaller.STATUS_FAILURE_ABORTED) text = "已取消安装";
        else if (status == PackageInstaller.STATUS_FAILURE_BLOCKED) text = "系统策略阻止了安装";
        else if (status == PackageInstaller.STATUS_FAILURE_CONFLICT) text = "与已安装应用签名或版本冲突";
        else if (status == PackageInstaller.STATUS_FAILURE_INCOMPATIBLE) text = "应用与这台手机不兼容";
        else if (status == PackageInstaller.STATUS_FAILURE_INVALID) text = "安装包无效";
        else if (status == PackageInstaller.STATUS_FAILURE_STORAGE) text = "手机存储空间不足或存储状态异常";
        else if (status == PackageInstaller.STATUS_FAILURE_TIMEOUT) text = "系统安装确认超时";
        else text = "系统安装失败";
        String detail = clean(platformMessage, 180);
        if (!detail.isEmpty() && !detail.equals(text)) text += "：" + detail;
        return text;
    }

    /** Allows an integrator to clear a stale local installing/failure marker; it never cancels a system dialog. */
    public void resetInstallOperation(App app) {
        if (app != null) operations.remove(app.packageName);
    }

    public void open(App app) throws StoreException {
        if (app == null) throw new StoreException("应用信息为空");
        Intent launch = context.getPackageManager().getLaunchIntentForPackage(app.packageName);
        if (launch == null) throw new StoreException("应用尚未安装，或没有可打开的入口");
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            context.startActivity(launch);
        } catch (Exception error) {
            throw new StoreException("无法打开应用", error);
        }
    }

    public boolean installPermissionDeclared() {
        try {
            PackageInfo info = context.getPackageManager().getPackageInfo(
                    context.getPackageName(), PackageManager.GET_PERMISSIONS);
            if (info.requestedPermissions != null) {
                for (String permission : info.requestedPermissions) {
                    if ("android.permission.REQUEST_INSTALL_PACKAGES".equals(permission)) return true;
                }
            }
        } catch (Exception ignored) {
        }
        return false;
    }

    public boolean canRequestPackageInstalls() {
        try {
            return context.getPackageManager().canRequestPackageInstalls();
        } catch (Exception error) {
            return false;
        }
    }

    public String installPermissionMessage() {
        if (!installPermissionDeclared()) {
            return "当前安装包未声明 REQUEST_INSTALL_PACKAGES，无法请求系统安装；请先完成清单集成";
        }
        return "请先在系统设置中允许 StepX伴侣安装应用";
    }

    public Intent installPermissionSettingsIntent() {
        Intent intent = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:" + context.getPackageName()));
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return intent;
    }

    /** Asynchronously resolves a remote or installed application icon; callbacks are posted to the main thread. */
    public void loadIcon(final App app, final IconCallback callback) {
        if (app == null || callback == null) return;
        final String key = iconKey(app);
        Bitmap cached;
        synchronized (iconLock) {
            cached = memoryIcons.get(key);
        }
        if (cached != null && !cached.isRecycled()) {
            final Bitmap ready = cached;
            main.post(new Runnable() {
                @Override public void run() {
                    callback.onIcon(app, ready);
                }
            });
            return;
        }
        if (!iconTasks.add(key)) return;
        worker.execute(new Runnable() {
            @Override public void run() {
                try {
                    final Bitmap bitmap = loadIconBitmap(app);
                    if (bitmap == null) throw new IOException("图标为空或格式不受支持");
                    synchronized (iconLock) {
                        memoryIcons.put(key, bitmap);
                    }
                    main.post(new Runnable() {
                        @Override public void run() {
                            callback.onIcon(app, bitmap);
                        }
                    });
                } catch (final Exception error) {
                    main.post(new Runnable() {
                        @Override public void run() {
                            callback.onIconError(app, error.getMessage() == null ? "图标加载失败" : error.getMessage());
                        }
                    });
                } finally {
                    iconTasks.remove(key);
                }
            }
        });
    }

    // ---------- Pure catalog, state and validation logic (unit tested without Android runtime) ----------

    public static boolean isValidPackageName(String pkg) {
        return pkg != null && pkg.length() <= 256 && pkg.equals(pkg.trim())
                && pkg.matches("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+");
    }

    /**
     * Strict HTTPS validator used before any network transfer.  Besides scheme
     * and credential checks it rejects localhost and common private/link-local
     * literal addresses so catalog mistakes cannot turn the store into a LAN probe.
     */
    public static boolean isSafeHttpsUrl(String value) {
        if (value == null) return false;
        if (value.length() > MAX_URL_CHARS || !value.equals(value.trim())) return false;
        try {
            URI uri = new URI(value);
            if (!"https".equalsIgnoreCase(uri.getScheme())) return false;
            if (uri.getRawUserInfo() != null || uri.getFragment() != null) return false;
            String host = uri.getHost();
            if (host == null || host.isEmpty() || host.length() > 253) return false;
            int port = uri.getPort();
            if (port == 0 || port < -1 || port > 65535) return false;
            return !isForbiddenHost(host);
        } catch (Exception invalid) {
            return false;
        }
    }

    public static int compareVersions(String left, String right) {
        List<String> a = numericParts(left);
        List<String> b = numericParts(right);
        int count = Math.max(a.size(), b.size());
        for (int i = 0; i < count; i++) {
            String x = i < a.size() ? a.get(i) : "0";
            String y = i < b.size() ? b.get(i) : "0";
            x = stripLeadingZeroes(x);
            y = stripLeadingZeroes(y);
            if (x.length() != y.length()) return x.length() < y.length() ? -1 : 1;
            int byDigits = x.compareTo(y);
            if (byDigits != 0) return byDigits;
        }
        // Version codes remain authoritative on Android.  For display names we
        // compare numeric components; formatting differences such as 1.0 and
        // 1.0.0 must not manufacture a phantom update.
        if (containsDigit(left) || containsDigit(right)) return 0;
        return clean(left, 80).compareTo(clean(right, 80));
    }

    public static boolean isUpdateAvailable(App remote, InstalledPackage installed) {
        if (remote == null || installed == null || !remote.packageName.equals(installed.packageName)) return false;
        if (remote.versionCode > 0 && installed.versionCode > 0) {
            return remote.versionCode > installed.versionCode;
        }
        return compareVersions(remote.versionName, installed.versionName) > 0;
    }

    public static InstallState resolveInstallState(App remote, InstalledPackage installed,
                                                   boolean installing, boolean failed) {
        if (installing) return InstallState.INSTALLING;
        boolean present = installed != null && remote != null && remote.packageName.equals(installed.packageName);
        boolean update = present && isUpdateAvailable(remote, installed);
        if (!present) return failed ? InstallState.FAILED : InstallState.NOT_INSTALLED;
        if (update) return failed ? InstallState.FAILED : InstallState.UPDATE_AVAILABLE;
        return InstallState.INSTALLED;
    }

    public static ButtonState buttonForState(InstallState state) {
        if (state == InstallState.INSTALLED) {
            return new ButtonState(state, ButtonAction.OPEN, "打开", true);
        }
        if (state == InstallState.UPDATE_AVAILABLE) {
            return new ButtonState(state, ButtonAction.UPDATE, "更新", true);
        }
        if (state == InstallState.INSTALLING) {
            return new ButtonState(state, ButtonAction.WAIT, "安装中…", false);
        }
        if (state == InstallState.FAILED) {
            return new ButtonState(state, ButtonAction.RETRY, "重试", true);
        }
        return new ButtonState(InstallState.NOT_INSTALLED, ButtonAction.INSTALL, "安装", true);
    }

    public static String installStateLabel(InstallState state) {
        if (state == InstallState.INSTALLED) return "已安装";
        if (state == InstallState.UPDATE_AVAILABLE) return "可更新";
        if (state == InstallState.INSTALLING) return "安装中";
        if (state == InstallState.FAILED) return "安装失败";
        return "未安装";
    }

    public static boolean matchesQuery(App app, String query) {
        if (app == null) return false;
        String normalized = normalize(query);
        if (normalized.isEmpty()) return true;
        String haystack = normalize(app.name + " " + app.packageName + " " + app.developer + " "
                + app.summary + " " + app.description + " " + app.category + " " + app.versionName);
        String[] tokens = normalized.split(" ");
        for (String token : tokens) {
            if (!token.isEmpty() && !haystack.contains(token)) return false;
        }
        return true;
    }

    public static Catalog fallbackCatalog() {
        try {
            return parseCatalog(FALLBACK_JSON, "embedded-empty");
        } catch (IOException impossible) {
            return new Catalog(new ArrayList<Category>(), new ArrayList<App>(), "embedded-empty");
        }
    }

    public static Catalog parseCatalog(String json) throws IOException {
        return parseCatalog(json, "json");
    }

    public static Catalog parseCatalog(String json, String source) throws IOException {
        if (json == null || json.length() == 0) throw new IOException("应用目录为空");
        if (json.length() > MAX_CATALOG_CHARS) throw new IOException("应用目录超过大小限制");
        Object root;
        try {
            root = new JsonParser(json).parse();
        } catch (IllegalArgumentException error) {
            throw new IOException("应用目录 JSON 无效：" + error.getMessage());
        }
        Object rowsValue = null;
        Object categoriesValue = null;
        if (root instanceof List) {
            rowsValue = root;
        } else if (root instanceof Map) {
            Map<?, ?> object = (Map<?, ?>) root;
            rowsValue = firstValue(object, "apps", "items", "applications");
            categoriesValue = firstValue(object, "categories", "categoryList");
        } else {
            throw new IOException("应用目录根节点无效");
        }
        List<Category> categories = parseCategories(categoriesValue);
        List<App> apps = new ArrayList<App>();
        if (rowsValue instanceof List) {
            List<?> rows = (List<?>) rowsValue;
            Set<String> packages = new HashSet<String>();
            Set<String> ids = new HashSet<String>();
            int position = 0;
            for (Object row : rows) {
                position++;
                App app = parseApp(row);
                if (app != null && app.rank == 0 && row instanceof Map) {
                    try {
                        Map<?, ?> original = (Map<?, ?>) row;
                        Map<String, Object> copy = new LinkedHashMap<String, Object>();
                        for (Map.Entry<?, ?> entry : original.entrySet()) {
                            if (entry.getKey() instanceof String) copy.put((String) entry.getKey(), entry.getValue());
                        }
                        copy.put("rank", position);
                        app = parseApp(copy);
                    } catch (Exception ignored) {
                    }
                }
                if (app != null && packages.add(app.packageName) && ids.add(app.id)) apps.add(app);
            }
        }
        return new Catalog(categories, apps, source);
    }

    /** Loads the optional built-in raw resource by name, tolerating its absence or malformed content. */
    public static Catalog load(Context context) {
        if (context == null) return fallbackCatalog();
        InputStream input = null;
        try {
            int resource = context.getResources().getIdentifier(
                    "app_store_catalog", "raw", context.getPackageName());
            if (resource == 0) return fallbackCatalog();
            input = context.getResources().openRawResource(resource);
            byte[] bytes = readFully(input, MAX_CATALOG_CHARS);
            return parseCatalog(new String(bytes, StandardCharsets.UTF_8), "res/raw/app_store_catalog");
        } catch (Exception unusable) {
            return fallbackCatalog();
        } finally {
            if (input != null) {
                try {
                    input.close();
                } catch (Exception ignored) {
                }
            }
        }
    }

    // ---------- Android download, APK validation, icon and system-install implementation ----------

    private Bitmap loadIconBitmap(App app) throws IOException {
        if (!app.iconUrl.isEmpty()) {
            File directory = new File(context.getCacheDir(), "app-store-icons");
            if (!directory.isDirectory() && !directory.mkdirs() && !directory.isDirectory()) {
                throw new IOException("无法创建图标缓存目录");
            }
            File cached = new File(directory, sha256Hex(sha256().digest(app.iconUrl.getBytes(StandardCharsets.UTF_8))).substring(0, 32) + ".img");
            Bitmap bitmap = decodeIcon(cached);
            if (bitmap != null) return bitmap;
            byte[] bytes = transferHttps(app.iconUrl, null, MAX_ICON_BYTES, 0);
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
            if (bounds.outWidth < 1 || bounds.outHeight < 1
                    || (long) bounds.outWidth * bounds.outHeight > 16L * 1024L * 1024L) {
                throw new IOException("图标尺寸不受支持");
            }
            BitmapFactory.Options decode = new BitmapFactory.Options();
            decode.inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, 256);
            bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.length, decode);
            if (bitmap == null) throw new IOException("图标格式不受支持");
            File temporary = File.createTempFile("icon", ".part", directory);
            FileOutputStream output = null;
            try {
                output = new FileOutputStream(temporary);
                output.write(bytes);
                output.close();
                output = null;
                moveAtomic(temporary, cached);
            } finally {
                if (output != null) output.close();
                temporary.delete();
            }
            pruneIconCache(directory);
            return bitmap;
        }
        try {
            Drawable drawable = context.getPackageManager().getApplicationIcon(app.packageName);
            return drawableToBitmap(drawable, 128);
        } catch (Exception missing) {
            throw new IOException("没有可用图标");
        }
    }

    private static Bitmap decodeIcon(File file) {
        if (file == null || !file.isFile() || file.length() <= 0 || file.length() > MAX_ICON_BYTES) return null;
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(file.getAbsolutePath(), bounds);
        if (bounds.outWidth < 1 || bounds.outHeight < 1
                || (long) bounds.outWidth * bounds.outHeight > 16L * 1024L * 1024L) {
            file.delete();
            return null;
        }
        BitmapFactory.Options decode = new BitmapFactory.Options();
        decode.inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, 256);
        Bitmap bitmap = BitmapFactory.decodeFile(file.getAbsolutePath(), decode);
        if (bitmap == null) file.delete();
        return bitmap;
    }

    private static int sampleSize(int width, int height, int target) {
        int sample = 1;
        while (width / (sample * 2) >= target && height / (sample * 2) >= target) sample *= 2;
        return sample;
    }

    private static Bitmap drawableToBitmap(Drawable drawable, int size) {
        Bitmap bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bitmap);
        drawable.setBounds(0, 0, size, size);
        drawable.draw(canvas);
        return bitmap;
    }

    private String iconKey(App app) {
        return app.iconUrl.isEmpty() ? "package:" + app.packageName : "url:" + app.iconUrl;
    }

    private void pruneIconCache(File directory) {
        File[] files = directory.listFiles();
        if (files == null || files.length <= 96) return;
        List<File> icons = new ArrayList<File>();
        for (File file : files) if (file.isFile() && file.getName().endsWith(".img")) icons.add(file);
        Collections.sort(icons, new Comparator<File>() {
            @Override public int compare(File left, File right) {
                return Long.compare(right.lastModified(), left.lastModified());
            }
        });
        for (int i = 96; i < icons.size(); i++) icons.get(i).delete();
    }

    private DownloadedApk downloadAndVerify(App app) throws IOException {
        validateDownloadMetadata(app);
        File directory = new File(context.getCacheDir(), "app-store-apks");
        if (!directory.isDirectory() && !directory.mkdirs() && !directory.isDirectory()) {
            throw new IOException("无法创建应用下载缓存目录");
        }
        pruneApkCache(directory);
        String key = sha256Hex(sha256().digest((app.packageName + "\n" + app.versionCode + "\n" + app.downloadUrl)
                .getBytes(StandardCharsets.UTF_8))).substring(0, 32);
        File destination = new File(directory, key + ".apk");
        if (!validCachedApk(app, destination)) {
            destination.delete();
            File temporary = File.createTempFile("app", ".part", directory);
            try {
                transferHttpsToFile(app.downloadUrl, temporary, MAX_APK_BYTES, app.sizeBytes);
                moveAtomic(temporary, destination);
            } finally {
                temporary.delete();
            }
        }
        if (app.hasChecksum()) {
            String actual = sha256File(destination);
            if (!constantTimeEquals(actual, app.sha256)) {
                destination.delete();
                throw new IOException("APK SHA-256 校验失败");
            }
        }
        PackageInfo info = archiveInfo(destination);
        if (info == null) {
            destination.delete();
            throw new IOException("下载内容不是有效的 APK");
        }
        if (!app.packageName.equals(info.packageName)) {
            destination.delete();
            throw new IOException("APK 包名与目录不符");
        }
        long actualCode = info.getLongVersionCode();
        if (app.versionCode > 0 && actualCode != app.versionCode) {
            destination.delete();
            throw new IOException("APK 版本号与目录不符");
        }
        String actualVersion = info.versionName == null ? "" : info.versionName.trim();
        if (!equivalentVersionName(app.versionName, actualVersion)) {
            destination.delete();
            throw new IOException("APK 版本名称与目录不符");
        }
        ensureArchiveSigned(destination);
        return new DownloadedApk(destination, actualVersion, actualCode);
    }

    private static void validateDownloadMetadata(App app) throws IOException {
        if (!isValidPackageName(app.packageName)) throw new IOException("目录包名无效");
        if (app.versionName.isEmpty() || app.versionCode < 0) throw new IOException("目录版本无效");
        if (!isSafeHttpsUrl(app.downloadUrl)) throw new IOException("下载地址必须是安全的 HTTPS URL");
        if (app.sizeBytes < 0 || app.sizeBytes > MAX_APK_BYTES) throw new IOException("目录声明的 APK 大小超出限制");
    }

    private boolean validCachedApk(App app, File file) throws IOException {
        if (!file.isFile()) return false;
        if (file.length() <= 0 || file.length() > MAX_APK_BYTES) return false;
        if (app.sizeBytes > 0 && file.length() != app.sizeBytes) return false;
        if (app.hasChecksum() && !constantTimeEquals(sha256File(file), app.sha256)) return false;
        PackageInfo info;
        try {
            info = archiveInfo(file);
        } catch (Exception invalid) {
            return false;
        }
        return info != null && app.packageName.equals(info.packageName)
                && (app.versionCode <= 0 || info.getLongVersionCode() == app.versionCode)
                && equivalentVersionName(app.versionName, info.versionName == null ? "" : info.versionName);
    }

    private PackageInfo archiveInfo(File file) {
        try {
            return context.getPackageManager().getPackageArchiveInfo(file.getAbsolutePath(), 0);
        } catch (Exception invalid) {
            return null;
        }
    }

    private void ensureArchiveSigned(File file) throws IOException {
        try {
            PackageInfo signed = context.getPackageManager().getPackageArchiveInfo(
                    file.getAbsolutePath(), PackageManager.GET_SIGNING_CERTIFICATES);
            if (signed == null || signed.signingInfo == null
                    || signed.signingInfo.getApkContentsSigners() == null
                    || signed.signingInfo.getApkContentsSigners().length == 0) {
                throw new IOException("APK 缺少有效签名");
            }
        } catch (IOException error) {
            throw error;
        } catch (Exception error) {
            throw new IOException("无法校验 APK 签名");
        }
    }

    private void pruneApkCache(File directory) {
        File[] files = directory.listFiles();
        if (files == null) return;
        long cutoff = System.currentTimeMillis() - TimeUnit.DAYS.toMillis(7);
        List<File> apks = new ArrayList<File>();
        for (File file : files) {
            if (!file.isFile() || !file.getName().endsWith(".apk")) continue;
            if (file.lastModified() < cutoff) file.delete(); else apks.add(file);
        }
        Collections.sort(apks, new Comparator<File>() {
            @Override public int compare(File left, File right) {
                return Long.compare(right.lastModified(), left.lastModified());
            }
        });
        for (int i = 8; i < apks.size(); i++) apks.get(i).delete();
    }

    /**
     * Commits the verified APK through Android's session package installer.  This
     * intentionally does not resolve or start third-party installer activities:
     * querying every potential handler is both over-broad and, on some multi-user
     * ROMs, triggers cross-user installer code that throws MANAGE_USERS errors.
     */
    private void commitSessionInstaller(App app, File apk) throws Exception {
        if (!canRequestPackageInstalls()) throw new StoreException(installPermissionMessage());
        PackageInstaller installer = context.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(
                PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(app.packageName);
        params.setSize(apk.length());
        int sessionId = installer.createSession(params);
        PackageInstaller.Session session = null;
        try {
            session = installer.openSession(sessionId);
            OutputStream output = null;
            InputStream input = null;
            try {
                output = session.openWrite("base.apk", 0, apk.length());
                input = new FileInputStream(apk);
                byte[] buffer = new byte[65536];
                int count;
                while ((count = input.read(buffer)) != -1) output.write(buffer, 0, count);
                output.flush();
                session.fsync(output);
                output.close();
                output = null;
                input.close();
                input = null;
            } finally {
                if (output != null) {
                    try { output.close(); } catch (Exception ignored) {}
                }
                if (input != null) {
                    try { input.close(); } catch (Exception ignored) {}
                }
            }
            Intent result = new Intent(ACTION_INSTALL_RESULT);
            result.setClassName(context, RESULT_COMPONENT);
            result.putExtra(EXTRA_INSTALL_PACKAGE, app.packageName);
            result.putExtra(EXTRA_INSTALL_NAME, app.name);
            result.putExtra(EXTRA_INSTALL_SESSION_ID, sessionId);
            result.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            int flags = PendingIntent.FLAG_UPDATE_CURRENT;
            if (Build.VERSION.SDK_INT >= 31) flags |= PendingIntent.FLAG_MUTABLE;
            PendingIntent pending = PendingIntent.getActivity(context, sessionId, result, flags);
            session.commit(pending.getIntentSender());
        } catch (Exception error) {
            try {
                installer.abandonSession(sessionId);
            } catch (Exception ignored) {
            }
            if (error instanceof StoreException) throw error;
            throw new StoreException(error.getMessage() == null ? "无法启动系统安装会话" : error.getMessage(), error);
        } finally {
            if (session != null) {
                try { session.close(); } catch (Exception ignored) {}
            }
        }
    }

    private void notifyInstall(final InstallListener listener, final App app,
                               final InstallState state, final String message) {
        if (listener == null) return;
        Runnable notify = new Runnable() {
            @Override public void run() {
                listener.onInstallState(app, state, message);
            }
        };
        if (Looper.myLooper() == main.getLooper()) notify.run(); else main.post(notify);
    }

    private static byte[] transferHttps(String url, OutputStream unused, long maxBytes, long expectedBytes) throws IOException {
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        transferTo(url, output, maxBytes, expectedBytes);
        return output.toByteArray();
    }

    private static long transferHttpsToFile(String url, File destination, long maxBytes, long expectedBytes) throws IOException {
        FileOutputStream output = new FileOutputStream(destination);
        try {
            return transferTo(url, output, maxBytes, expectedBytes);
        } finally {
            output.close();
        }
    }

    /** Bounded HTTPS transfer with explicit redirect validation and no automatic protocol downgrade. */
    private static long transferTo(String initialUrl, OutputStream output, long maxBytes, long expectedBytes) throws IOException {
        String current = initialUrl;
        long deadline = System.nanoTime() + TRANSFER_DEADLINE_NS;
        for (int redirects = 0; redirects <= MAX_REDIRECTS; redirects++) {
            if (!isSafeHttpsUrl(current)) throw new IOException("下载重定向到不安全地址");
            HttpsURLConnection connection;
            try {
                connection = (HttpsURLConnection) new URL(current).openConnection();
            } catch (ClassCastException wrongScheme) {
                throw new IOException("下载地址不是 HTTPS");
            }
            try {
                connection.setInstanceFollowRedirects(false);
                connection.setConnectTimeout(CONNECT_TIMEOUT_MS);
                connection.setReadTimeout(READ_TIMEOUT_MS);
                connection.setRequestProperty("Accept-Encoding", "identity");
                connection.setRequestProperty("User-Agent", "StepX-Companion-AppStore/1.0");
                int status = connection.getResponseCode();
                if (status >= 300 && status < 400) {
                    String location = connection.getHeaderField("Location");
                    if (location == null || redirects == MAX_REDIRECTS) throw new IOException("下载重定向过多");
                    URL next = new URL(new URL(current), location);
                    current = next.toExternalForm();
                    continue;
                }
                if (status != 200) throw new IOException("下载失败（HTTP " + status + "）");
                long declared = parseLongHeader(connection.getHeaderField("Content-Length"));
                if (declared > maxBytes) throw new IOException("文件超过大小限制");
                if (expectedBytes > 0 && declared >= 0 && declared != expectedBytes) {
                    throw new IOException("文件大小与目录不符");
                }
                InputStream input = connection.getInputStream();
                byte[] buffer = new byte[32768];
                long total = 0;
                int count;
                try {
                    while ((count = input.read(buffer)) != -1) {
                        if (Thread.currentThread().isInterrupted()) throw new IOException("下载已取消");
                        if (System.nanoTime() > deadline) throw new IOException("下载超时");
                        total += count;
                        if (total > maxBytes) throw new IOException("文件超过大小限制");
                        output.write(buffer, 0, count);
                    }
                } finally {
                    input.close();
                }
                if (expectedBytes > 0 && total != expectedBytes) throw new IOException("文件下载不完整");
                return total;
            } finally {
                connection.disconnect();
            }
        }
        throw new IOException("下载重定向过多");
    }

    private static long parseLongHeader(String value) {
        if (value == null) return -1;
        try {
            return Long.parseLong(value.trim());
        } catch (Exception invalid) {
            return -1;
        }
    }

    private static byte[] readFully(InputStream input, int maxBytes) throws IOException {
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        byte[] buffer = new byte[8192];
        int count;
        while ((count = input.read(buffer)) != -1) {
            if (output.size() + count > maxBytes) throw new IOException("内容超过大小限制");
            output.write(buffer, 0, count);
        }
        return output.toByteArray();
    }

    private static void moveAtomic(File source, File destination) throws IOException {
        try {
            Files.move(source.toPath(), destination.toPath(),
                    StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } catch (AtomicMoveNotSupportedException unsupported) {
            Files.move(source.toPath(), destination.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
    }

    private static MessageDigest sha256() {
        try {
            return MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException impossible) {
            throw new AssertionError(impossible);
        }
    }

    private static String sha256File(File file) throws IOException {
        MessageDigest digest = sha256();
        InputStream input = new FileInputStream(file);
        try {
            byte[] buffer = new byte[32768];
            int count;
            while ((count = input.read(buffer)) != -1) digest.update(buffer, 0, count);
        } finally {
            input.close();
        }
        return sha256Hex(digest.digest());
    }

    private static String sha256Hex(byte[] hash) {
        StringBuilder out = new StringBuilder(64);
        for (byte value : hash) {
            int digit = value & 255;
            if (digit < 16) out.append('0');
            out.append(Integer.toHexString(digit));
        }
        return out.toString();
    }

    private static boolean constantTimeEquals(String left, String right) {
        if (left == null || right == null || left.length() != right.length()) return false;
        int diff = 0;
        for (int i = 0; i < left.length(); i++) diff |= left.charAt(i) ^ right.charAt(i);
        return diff == 0;
    }

    private static boolean equivalentVersionName(String expected, String actual) {
        return normalizeVersionName(expected).equals(normalizeVersionName(actual));
    }

    private static String normalizeVersionName(String version) {
        String value = clean(version, 80);
        if ((value.startsWith("v") || value.startsWith("V")) && value.length() > 1
                && Character.isDigit(value.charAt(1))) {
            value = value.substring(1).trim();
        }
        return value;
    }

    // ---------- JSON parsing and small value helpers ----------

    private static App parseApp(Object value) {
        if (!(value instanceof Map)) return null;
        Map<?, ?> row = (Map<?, ?>) value;
        try {
            String packageName = firstText(row, "packageName", "package", "package_name", "applicationId");
            String versionName = firstText(row, "versionName", "version", "version_name");
            long versionCode = firstLong(row, -1, "versionCode", "version_code");
            long sizeBytes = firstLong(row, 0, "sizeBytes", "size", "bytes");
            String downloadUrl = firstText(row, "downloadUrl", "apkUrl", "apk", "url");
            String iconUrl = firstText(row, "iconUrl", "icon", "iconURL");
            if (!isSafeHttpsUrl(iconUrl)) iconUrl = "";
            String sha = firstText(row, "sha256", "sha-256", "checksum").toLowerCase(Locale.ROOT);
            List<String> permissions = new ArrayList<String>();
            Object permissionRows = firstValue(row, "permissions", "permissionList");
            if (permissionRows instanceof List) {
                for (Object permission : (List<?>) permissionRows) {
                    if (permission instanceof String) permissions.add((String) permission);
                }
            }
            return new App(
                    firstText(row, "id", "key"),
                    packageName,
                    firstText(row, "name", "title", "label"),
                    firstText(row, "category", "categoryId", "category_id").isEmpty() ? "other" : firstText(row, "category", "categoryId", "category_id"),
                    firstText(row, "summary", "tagline", "shortDescription"),
                    firstText(row, "description", "details", "detail"),
                    firstText(row, "developer", "author", "publisher"),
                    versionName,
                    versionCode,
                    (int) firstLong(row, 1, "minSdk", "min_sdk", "minSdkVersion"),
                    sizeBytes,
                    sha,
                    downloadUrl,
                    iconUrl,
                    firstDouble(row, 0, "rating", "score"),
                    firstLong(row, 0, "downloads", "installs", "downloadCount"),
                    (int) firstLong(row, 0, "rank", "ranking"),
                    firstText(row, "updatedAt", "updated", "updated_at", "releaseDate"),
                    permissions);
        } catch (Exception invalid) {
            return null;
        }
    }

    private static List<Category> parseCategories(Object value) {
        List<Category> categories = new ArrayList<Category>();
        if (!(value instanceof List)) return categories;
        for (Object row : (List<?>) value) {
            try {
                if (row instanceof String) {
                    String id = clean((String) row, 64).toLowerCase(Locale.ROOT);
                    if (!id.isEmpty()) categories.add(new Category(id, defaultCategoryName(id), 0));
                } else if (row instanceof Map) {
                    Map<?, ?> object = (Map<?, ?>) row;
                    String id = firstText(object, "id", "key", "category").toLowerCase(Locale.ROOT);
                    String name = firstText(object, "name", "label", "title");
                    if (name.isEmpty()) name = defaultCategoryName(id);
                    categories.add(new Category(id, name, (int) firstLong(object, 0, "rank", "order")));
                }
            } catch (Exception invalid) {
                // Ignore one malformed category row.
            }
        }
        return categories;
    }

    private static Object firstValue(Map<?, ?> row, String... names) {
        for (String name : names) {
            if (row.containsKey(name)) return row.get(name);
        }
        return null;
    }

    private static String firstText(Map<?, ?> row, String... names) {
        Object value = firstValue(row, names);
        if (value instanceof String) return (String) value;
        if (value instanceof Number || value instanceof Boolean) return String.valueOf(value);
        return "";
    }

    private static long firstLong(Map<?, ?> row, long fallback, String... names) {
        Object value = firstValue(row, names);
        if (value instanceof Number) return ((Number) value).longValue();
        if (value instanceof String) {
            try {
                return Long.parseLong(((String) value).trim());
            } catch (Exception invalid) {
                return fallback;
            }
        }
        return fallback;
    }

    private static double firstDouble(Map<?, ?> row, double fallback, String... names) {
        Object value = firstValue(row, names);
        if (value instanceof Number) return ((Number) value).doubleValue();
        if (value instanceof String) {
            try {
                return Double.parseDouble(((String) value).trim());
            } catch (Exception invalid) {
                return fallback;
            }
        }
        return fallback;
    }

    private static int compareRanked(App left, App right) {
        if (left.rank > 0 || right.rank > 0) {
            if (left.rank <= 0) return 1;
            if (right.rank <= 0) return -1;
            if (left.rank != right.rank) return left.rank - right.rank;
        }
        if (left.downloads != right.downloads) return left.downloads < right.downloads ? 1 : -1;
        int rating = Double.compare(right.rating, left.rating);
        if (rating != 0) return rating;
        int updated = right.updatedAt.compareTo(left.updatedAt);
        if (updated != 0) return updated;
        return left.name.compareTo(right.name);
    }

    private static String defaultCategoryName(String id) {
        String value = clean(id, 64).toLowerCase(Locale.ROOT);
        if ("tools".equals(value) || "utility".equals(value)) return "实用工具";
        if ("productivity".equals(value)) return "办公效率";
        if ("lifestyle".equals(value)) return "生活出行";
        if ("social".equals(value) || "im".equals(value) || "communication".equals(value)) return "社交通讯";
        if ("media".equals(value) || "video".equals(value) || "music".equals(value)) return "影音图像";
        if ("game".equals(value) || "games".equals(value)) return "游戏";
        if ("finance".equals(value) || "banking".equals(value)) return "金融理财";
        if ("development".equals(value) || "dev".equals(value)) return "开发工具";
        if ("system".equals(value)) return "系统工具";
        if ("education".equals(value) || "learning".equals(value)) return "学习教育";
        if ("health".equals(value)) return "健康运动";
        if ("other".equals(value) || value.isEmpty()) return "其他";
        return value;
    }

    private static String normalize(String value) {
        return clean(value, 512).toLowerCase(Locale.ROOT).replaceAll("\\s+", " ").trim();
    }

    static String clean(String value, int max) {
        if (value == null) return "";
        String text = value.trim();
        StringBuilder out = new StringBuilder(Math.min(text.length(), max));
        boolean space = false;
        for (int i = 0; i < text.length() && out.length() < max; i++) {
            char c = text.charAt(i);
            if (Character.isISOControl(c)) {
                if (!space && out.length() > 0) {
                    out.append(' ');
                    space = true;
                }
                continue;
            }
            out.append(c);
            space = false;
        }
        return out.toString().trim();
    }

    private static String safeFileName(String value) {
        String text = clean(value, 60).replaceAll("[\\\\/:*?\"<>|]", " ").trim();
        return text.isEmpty() ? "应用" : text;
    }

    private static List<String> numericParts(String version) {
        List<String> parts = new ArrayList<String>();
        String text = normalizeVersionName(version);
        StringBuilder current = new StringBuilder();
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (Character.isDigit(c)) {
                current.append(c);
            } else if (current.length() > 0) {
                parts.add(current.toString());
                current.setLength(0);
            }
        }
        if (current.length() > 0) parts.add(current.toString());
        if (parts.isEmpty()) parts.add("0");
        return parts;
    }

    private static String stripLeadingZeroes(String digits) {
        int index = 0;
        while (index + 1 < digits.length() && digits.charAt(index) == '0') index++;
        return digits.substring(index);
    }

    private static boolean containsDigit(String value) {
        if (value == null) return false;
        for (int i = 0; i < value.length(); i++) if (Character.isDigit(value.charAt(i))) return true;
        return false;
    }

    private static boolean isForbiddenHost(String host) {
        String value = host.toLowerCase(Locale.ROOT);
        if (value.startsWith("[") && value.endsWith("]")) value = value.substring(1, value.length() - 1);
        while (value.endsWith(".")) value = value.substring(0, value.length() - 1);
        if ("localhost".equals(value) || value.endsWith(".localhost")) return true;
        int[] ipv4 = parseIpv4(value);
        if (ipv4 != null) {
            int a = ipv4[0], b = ipv4[1];
            if (a == 0 || a == 10 || a == 127) return true;
            if (a == 100 && b >= 64 && b <= 127) return true;
            if (a == 169 && b == 254) return true;
            if (a == 172 && b >= 16 && b <= 31) return true;
            if (a == 192 && b == 168) return true;
            if (a == 198 && (b == 18 || b == 19)) return true;
            return a >= 224;
        }
        if (value.indexOf(':') >= 0) {
            if ("::1".equals(value) || "0:0:0:0:0:0:0:1".equals(value)) return true;
            if (value.startsWith("fe80") || value.startsWith("fc") || value.startsWith("fd")) return true;
        }
        return false;
    }

    private static int[] parseIpv4(String host) {
        String[] parts = host.split("\\.", -1);
        if (parts.length != 4) return null;
        int[] values = new int[4];
        try {
            for (int i = 0; i < 4; i++) {
                if (parts[i].length() == 0 || parts[i].length() > 3) return null;
                values[i] = Integer.parseInt(parts[i]);
                if (values[i] < 0 || values[i] > 255) return null;
            }
        } catch (Exception invalid) {
            return null;
        }
        return values;
    }

    /** Small strict JSON parser so the catalog logic remains testable on a plain JVM. */
    private static final class JsonParser {
        private final String text;
        private int position;

        JsonParser(String text) {
            this.text = text;
        }

        Object parse() {
            Object value = value();
            whitespace();
            if (position != text.length()) throw error("存在多余内容");
            return value;
        }

        private Object value() {
            whitespace();
            if (position >= text.length()) throw error("内容不完整");
            char c = text.charAt(position);
            if (c == '{') return object();
            if (c == '[') return array();
            if (c == '"') return string();
            if (c == 't') {
                literal("true");
                return Boolean.TRUE;
            }
            if (c == 'f') {
                literal("false");
                return Boolean.FALSE;
            }
            if (c == 'n') {
                literal("null");
                return null;
            }
            if (c == '-' || (c >= '0' && c <= '9')) return number();
            throw error("无法识别的值");
        }

        private Map<String, Object> object() {
            expect('{');
            Map<String, Object> result = new LinkedHashMap<String, Object>();
            whitespace();
            if (consume('}')) return result;
            while (true) {
                whitespace();
                if (position >= text.length() || text.charAt(position) != '"') throw error("对象键必须是字符串");
                String key = string();
                whitespace();
                expect(':');
                result.put(key, value());
                whitespace();
                if (consume('}')) return result;
                expect(',');
            }
        }

        private List<Object> array() {
            expect('[');
            List<Object> result = new ArrayList<Object>();
            whitespace();
            if (consume(']')) return result;
            while (true) {
                result.add(value());
                whitespace();
                if (consume(']')) return result;
                expect(',');
            }
        }

        private String string() {
            expect('"');
            StringBuilder out = new StringBuilder();
            while (position < text.length()) {
                char c = text.charAt(position++);
                if (c == '"') return out.toString();
                if (c < 0x20) throw error("字符串包含控制字符");
                if (c != '\\') {
                    out.append(c);
                    continue;
                }
                if (position >= text.length()) throw error("转义不完整");
                char escape = text.charAt(position++);
                if (escape == '"' || escape == '\\' || escape == '/') out.append(escape);
                else if (escape == 'b') out.append('\b');
                else if (escape == 'f') out.append('\f');
                else if (escape == 'n') out.append('\n');
                else if (escape == 'r') out.append('\r');
                else if (escape == 't') out.append('\t');
                else if (escape == 'u') appendUnicode(out);
                else throw error("未知转义");
            }
            throw error("字符串未闭合");
        }

        private void appendUnicode(StringBuilder out) {
            int first = hex4();
            if (first >= 0xD800 && first <= 0xDBFF) {
                if (position + 1 >= text.length() || text.charAt(position) != '\\' || text.charAt(position + 1) != 'u') {
                    throw error("Unicode 代理对不完整");
                }
                position += 2;
                int second = hex4();
                if (second < 0xDC00 || second > 0xDFFF) throw error("Unicode 代理对无效");
                out.append((char) first);
                out.append((char) second);
            } else if (first >= 0xDC00 && first <= 0xDFFF) {
                throw error("Unicode 代理对无效");
            } else {
                out.append((char) first);
            }
        }

        private int hex4() {
            if (position + 4 > text.length()) throw error("Unicode 转义不完整");
            int value = 0;
            for (int i = 0; i < 4; i++) {
                char c = text.charAt(position++);
                int digit;
                if (c >= '0' && c <= '9') digit = c - '0';
                else if (c >= 'a' && c <= 'f') digit = c - 'a' + 10;
                else if (c >= 'A' && c <= 'F') digit = c - 'A' + 10;
                else throw error("Unicode 转义无效");
                value = value * 16 + digit;
            }
            return value;
        }

        private Number number() {
            int start = position;
            if (consume('-') && position >= text.length()) throw error("数字无效");
            if (consume('0')) {
                if (position < text.length() && Character.isDigit(text.charAt(position))) throw error("数字前导零无效");
            } else {
                digits();
            }
            boolean decimal = false;
            if (consume('.')) {
                decimal = true;
                digits();
            }
            if (position < text.length() && (text.charAt(position) == 'e' || text.charAt(position) == 'E')) {
                decimal = true;
                position++;
                if (position < text.length() && (text.charAt(position) == '+' || text.charAt(position) == '-')) position++;
                digits();
            }
            String token = text.substring(start, position);
            try {
                if (decimal) return Double.valueOf(token);
                return Long.valueOf(token);
            } catch (NumberFormatException overflow) {
                if (!decimal) {
                    try {
                        return Double.valueOf(token);
                    } catch (NumberFormatException invalid) {
                        // Fall through to the schema error below.
                    }
                }
                throw error("数字无效");
            }
        }

        private void digits() {
            int start = position;
            while (position < text.length() && Character.isDigit(text.charAt(position))) position++;
            if (start == position) throw error("数字无效");
        }

        private void literal(String value) {
            if (!text.startsWith(value, position)) throw error("字面量无效");
            position += value.length();
        }

        private void whitespace() {
            while (position < text.length()) {
                char c = text.charAt(position);
                if (c != ' ' && c != '\t' && c != '\n' && c != '\r') return;
                position++;
            }
        }

        private boolean consume(char expected) {
            if (position < text.length() && text.charAt(position) == expected) {
                position++;
                return true;
            }
            return false;
        }

        private void expect(char expected) {
            if (!consume(expected)) throw error("缺少 '" + expected + "'");
        }

        private IllegalArgumentException error(String message) {
            return new IllegalArgumentException(message + "（位置 " + position + "）");
        }
    }
}
