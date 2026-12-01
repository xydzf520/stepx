package com.stepx.companion.app;

import java.io.IOException;
import java.util.List;

/** Pure JVM tests for catalog parsing, ranking, filtering, install state and URL safety. */
public final class PhoneAppStoreTest {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static String sampleCatalog() {
        return "{\"version\":1,"
                + "\"categories\":["
                + "{\"id\":\"media\",\"name\":\"影音图像\",\"rank\":1},"
                + "{\"id\":\"tools\",\"name\":\"效率工具\",\"rank\":2}],"
                + "\"apps\":["
                + app("notes", "com.example.notes", "笔记", "tools", "高效笔记", "支持 \\u004darkdown 和云同步",
                        "Example Dev", "1.2.0", 12, 1048576, 4.8, 200000, 2, "2026-01-02") + ","
                + app("player", "com.example.player", "播放器", "media", "本地播放器", "硬件解码与字幕",
                        "Video Team", "2.0.1", 21, 2097152, 4.6, 50000, 1, "2026-01-01") + ","
                + app("clock", "com.example.clock", "时钟", "tools", "专注时钟", "番茄钟和提醒",
                        "Time Lab", "0.9.0", 9, 524288, 4.9, 999999, 0, "2025-12-30") + ","
                + "{\"id\":\"evil\",\"packageName\":\"com.example.evil\",\"name\":\"危险\",\"category\":\"tools\","
                + "\"versionName\":\"1.0\",\"versionCode\":1,\"downloadUrl\":\"http://example.com/a.apk\"},"
                + "{\"id\":\"zero\",\"packageName\":\"com.example.zero\",\"name\":\"零版本\",\"category\":\"tools\","
                + "\"versionName\":\"1.0\",\"versionCode\":0,\"downloadUrl\":\"https://cdn.example.com/zero.apk\"},"
                + "{\"id\":\"duplicate\",\"packageName\":\"com.example.notes\",\"name\":\"重复\",\"category\":\"tools\","
                + "\"versionName\":\"9.0\",\"versionCode\":99,\"downloadUrl\":\"https://cdn.example.com/dup.apk\"}"
                + "]}";
    }

    private static String app(String id, String pkg, String name, String category, String summary,
                              String description, String developer, String version, long code,
                              long size, double rating, long downloads, int rank, String updated) {
        return "{\"id\":\"" + id + "\",\"packageName\":\"" + pkg + "\",\"name\":\"" + name + "\","
                + "\"category\":\"" + category + "\",\"summary\":\"" + summary + "\","
                + "\"description\":\"" + description + "\",\"developer\":\"" + developer + "\","
                + "\"versionName\":\"" + version + "\",\"versionCode\":" + code + ",\"minSdk\":23,"
                + "\"sizeBytes\":" + size + ",\"sha256\":\"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\","
                + "\"downloadUrl\":\"https://cdn.example.com/apps/" + id + ".apk\","
                + "\"iconUrl\":\"https://cdn.example.com/icons/" + id + ".png\","
                + "\"rating\":" + rating + ",\"downloads\":" + downloads + ",\"rank\":" + rank + ","
                + "\"updatedAt\":\"" + updated + "\",\"permissions\":[\"网络\",\"存储\"]}";
    }

    public static void main(String[] args) throws Exception {
        PhoneAppStore.Catalog catalog = PhoneAppStore.parseCatalog(sampleCatalog(), "test");

        // Catalog parsing, detail preservation, invalid-row rejection and deduplication.
        check(catalog.apps().size() == 4, "unsafe/duplicate rows must be rejected while zero-version rows remain installable, got " + catalog.apps().size());
        check("test".equals(catalog.source), "catalog source is preserved");
        check(catalog.categories().size() == 2, "explicit categories are retained");
        check("media".equals(catalog.categories().get(0).id), "category rank ordering");
        check("影音图像".equals(catalog.categoryName("media")), "category label lookup");
        PhoneAppStore.App notes = catalog.find("com.example.notes");
        PhoneAppStore.App player = catalog.find("player");
        PhoneAppStore.App clock = catalog.find("clock");
        PhoneAppStore.App zero = catalog.find("zero");
        check(notes != null && player != null && clock != null && zero != null, "find by package or id");
        check(zero.versionCode == 0, "zero versionCode means unknown rather than invalid");
        check("支持 Markdown 和云同步".equals(notes.description), "JSON unicode escape parsing");
        check(notes.permissions.size() == 2 && "网络".equals(notes.permissions.get(0)), "detail permissions parsed");
        check(notes.hasChecksum() && notes.sizeBytes == 1048576 && notes.versionCode == 12, "detail integrity/version metadata");

        // Ranking: explicit rank first, then popularity/rating for unranked rows.
        List<PhoneAppStore.App> ranked = catalog.ranked();
        check("com.example.player".equals(ranked.get(0).packageName), "rank #1 first");
        check("com.example.notes".equals(ranked.get(1).packageName), "rank #2 second");
        check("com.example.clock".equals(ranked.get(2).packageName), "unranked row sorted after explicit ranks");
        check(catalog.top(2).size() == 2 && catalog.top(0).isEmpty(), "top(limit)");
        check(catalog.rankOf(notes) == 2 && catalog.rankOf(player) == 1, "rankOf");

        // Category filtering and case-insensitive multi-token search.
        check(catalog.filter("tools", "").size() == 3, "tools category count");
        check(catalog.filter("media", "").size() == 1, "media category count");
        check("com.example.notes".equals(catalog.filter("tools", "markdown").get(0).packageName), "search description");
        check("com.example.notes".equals(catalog.filter(PhoneAppStore.CATEGORY_ALL, "example markdown").get(0).packageName), "multi-token AND search");
        check(catalog.filter(null, "video 字幕").size() == 1
                && "com.example.player".equals(catalog.filter(null, "video 字幕").get(0).packageName), "search developer/summary/details");
        check(catalog.filter("media", "markdown").isEmpty(), "category and search intersect");
        check(catalog.filter("tools", "com.example.clock").size() == 1, "package search");
        check(PhoneAppStore.matchesQuery(notes, "  高效   笔记  "), "whitespace-normalized search");
        check(!PhoneAppStore.matchesQuery(notes, "不存在的词"), "negative search");

        // Package-name validation.
        check(PhoneAppStore.isValidPackageName("com.example.app"), "normal package");
        check(PhoneAppStore.isValidPackageName("com.eg.android.AlipayGphone"), "uppercase package segments");
        check(!PhoneAppStore.isValidPackageName("android"), "package must contain a dot");
        check(!PhoneAppStore.isValidPackageName("1com.example.app"), "segment must start with a letter");
        check(!PhoneAppStore.isValidPackageName("com.example..app"), "empty package segment");
        check(!PhoneAppStore.isValidPackageName("com.example.app/../x"), "package path traversal characters");
        check(!PhoneAppStore.isValidPackageName("com.example.app\n"), "package control characters");

        // HTTPS and network-facing URL safety.
        check(PhoneAppStore.isSafeHttpsUrl("https://cdn.example.com/apps/a.apk"), "HTTPS URL");
        check(PhoneAppStore.isSafeHttpsUrl("https://cdn.example.com:8443/a.apk?x=1"), "HTTPS custom port/query");
        check(PhoneAppStore.isSafeHttpsUrl("HTTPS://cdn.EXAMPLE.com/a.apk"), "scheme/host case tolerance");
        check(!PhoneAppStore.isSafeHttpsUrl(null), "null URL");
        check(!PhoneAppStore.isSafeHttpsUrl(""), "empty URL");
        check(!PhoneAppStore.isSafeHttpsUrl("http://cdn.example.com/a.apk"), "HTTP rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("file:///data/a.apk"), "file rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("javascript:alert(1)"), "javascript rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https:///a.apk"), "missing host rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://user:pass@cdn.example.com/a.apk"), "credentials rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://cdn.example.com/a.apk#frag"), "fragment rejected");
        check(!PhoneAppStore.isSafeHttpsUrl(" https://cdn.example.com/a.apk"), "leading whitespace rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://localhost/a.apk"), "localhost rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://service.localhost/a.apk"), "subdomain localhost rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://127.0.0.1/a.apk"), "loopback IPv4 rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://10.1.2.3/a.apk"), "private IPv4 rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://172.16.0.2/a.apk"), "RFC1918 IPv4 rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://192.168.1.8/a.apk"), "LAN IPv4 rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://169.254.1.1/a.apk"), "link-local IPv4 rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://[::1]/a.apk"), "IPv6 loopback rejected");
        check(!PhoneAppStore.isSafeHttpsUrl("https://[fd00::1]/a.apk"), "IPv6 ULA rejected");
        StringBuilder longUrl = new StringBuilder("https://cdn.example.com/");
        for (int i = 0; i < 2100; i++) longUrl.append('a');
        check(!PhoneAppStore.isSafeHttpsUrl(longUrl.toString()), "oversized URL rejected");

        // Numeric version comparison and update detection.
        check(PhoneAppStore.compareVersions("1.10.0", "1.9.9") > 0, "1.10 > 1.9");
        check(PhoneAppStore.compareVersions("2.0", "10.0") < 0, "2 < 10 numerically");
        check(PhoneAppStore.compareVersions("1.01", "1.1") == 0, "leading zero numeric equivalence");
        check(PhoneAppStore.compareVersions("1.0", "1.0.0") == 0, "trailing zero formatting equivalence");
        PhoneAppStore.InstalledPackage same = new PhoneAppStore.InstalledPackage(notes.packageName, "1.2.0", 12);
        PhoneAppStore.InstalledPackage older = new PhoneAppStore.InstalledPackage(notes.packageName, "1.1.0", 11);
        PhoneAppStore.InstalledPackage newer = new PhoneAppStore.InstalledPackage(notes.packageName, "1.3.0", 13);
        check(PhoneAppStore.isUpdateAvailable(notes, older), "older versionCode can update");
        check(!PhoneAppStore.isUpdateAvailable(notes, same), "same version is installed");
        check(!PhoneAppStore.isUpdateAvailable(notes, newer), "newer local version is not downgraded");

        // Complete install-state machine.
        check(PhoneAppStore.resolveInstallState(notes, null, false, false) == PhoneAppStore.InstallState.NOT_INSTALLED, "not installed state");
        check(PhoneAppStore.resolveInstallState(notes, same, false, false) == PhoneAppStore.InstallState.INSTALLED, "installed state");
        check(PhoneAppStore.resolveInstallState(notes, older, false, false) == PhoneAppStore.InstallState.UPDATE_AVAILABLE, "update state");
        check(PhoneAppStore.resolveInstallState(notes, null, true, false) == PhoneAppStore.InstallState.INSTALLING, "installing overrides missing package");
        check(PhoneAppStore.resolveInstallState(notes, older, true, false) == PhoneAppStore.InstallState.INSTALLING, "installing overrides update");
        check(PhoneAppStore.resolveInstallState(notes, null, false, true) == PhoneAppStore.InstallState.FAILED, "failed install state");
        check(PhoneAppStore.resolveInstallState(notes, older, false, true) == PhoneAppStore.InstallState.FAILED, "failed update state");
        check(PhoneAppStore.resolveInstallState(notes, same, false, true) == PhoneAppStore.InstallState.INSTALLED, "stale failure does not hide successful current install");

        // Session-install result helpers: cancellation stays a failure, and zero-version
        // catalogs verify success by versionName instead of inventing a versionCode.
        check(PhoneAppStore.installedMatches(notes, same), "successful install matches exact versionCode");
        check(!PhoneAppStore.installedMatches(notes, older), "cancelled update does not match old version");
        check(PhoneAppStore.installedMatches(zero, new PhoneAppStore.InstalledPackage(zero.packageName, "1.0", 77)), "zero-version success falls back to versionName");
        check(!PhoneAppStore.installedMatches(zero, new PhoneAppStore.InstalledPackage(zero.packageName, "0.9", 77)), "zero-version old release is not success");
        check(PhoneAppStore.installFailureText(android.content.pm.PackageInstaller.STATUS_FAILURE_ABORTED, null).contains("已取消"), "cancelled install message");
        check(PhoneAppStore.installFailureText(android.content.pm.PackageInstaller.STATUS_FAILURE_CONFLICT, null).contains("冲突"), "conflicting signature/message");
        check(PhoneAppStore.installFailureText(android.content.pm.PackageInstaller.STATUS_FAILURE_STORAGE, null).contains("存储"), "storage failure message");

        // Button presentation for install/open/update/wait/retry.
        PhoneAppStore.ButtonState install = PhoneAppStore.buttonForState(PhoneAppStore.InstallState.NOT_INSTALLED);
        PhoneAppStore.ButtonState open = PhoneAppStore.buttonForState(PhoneAppStore.InstallState.INSTALLED);
        PhoneAppStore.ButtonState update = PhoneAppStore.buttonForState(PhoneAppStore.InstallState.UPDATE_AVAILABLE);
        PhoneAppStore.ButtonState wait = PhoneAppStore.buttonForState(PhoneAppStore.InstallState.INSTALLING);
        PhoneAppStore.ButtonState retry = PhoneAppStore.buttonForState(PhoneAppStore.InstallState.FAILED);
        check(install.enabled && install.action == PhoneAppStore.ButtonAction.INSTALL && "安装".equals(install.label), "install button");
        check(open.enabled && open.action == PhoneAppStore.ButtonAction.OPEN && "打开".equals(open.label), "open button");
        check(update.enabled && update.action == PhoneAppStore.ButtonAction.UPDATE && "更新".equals(update.label), "update button");
        check(!wait.enabled && wait.action == PhoneAppStore.ButtonAction.WAIT && wait.label.contains("安装中"), "waiting button");
        check(retry.enabled && retry.action == PhoneAppStore.ButtonAction.RETRY && "重试".equals(retry.label), "retry button");
        check("未安装".equals(PhoneAppStore.installStateLabel(PhoneAppStore.InstallState.NOT_INSTALLED)), "state label not installed");
        check("可更新".equals(PhoneAppStore.installStateLabel(PhoneAppStore.InstallState.UPDATE_AVAILABLE)), "state label update");

        // JSON root/malformed input handling and tolerant empty fallback.
        check(PhoneAppStore.fallbackCatalog().isEmpty(), "fallback catalog is safe and empty");
        expectInvalidCatalog("{");
        expectInvalidCatalog("[]x");
        expectInvalidCatalog("42");
        PhoneAppStore.Catalog arrayCatalog = PhoneAppStore.parseCatalog("[" + app("single", "com.example.single", "单应用", "", "简介", "详情",
                "Dev", "1.0", 1, 1, 4.0, 1, 0, "2026-01-01") + "]");
        check(arrayCatalog.apps().size() == 1 && "other".equals(arrayCatalog.apps().get(0).category), "top-level array and default category");
        check("其他".equals(arrayCatalog.categoryName("other")), "default other category label");

        System.out.println("PhoneAppStoreTest passed");
    }

    private static void expectInvalidCatalog(String json) throws Exception {
        boolean rejected = false;
        try {
            PhoneAppStore.parseCatalog(json);
        } catch (IOException expected) {
            rejected = true;
        }
        check(rejected, "malformed catalog must be rejected: " + json);
    }
}
