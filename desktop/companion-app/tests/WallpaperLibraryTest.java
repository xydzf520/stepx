package com.stepx.companion.app;

import java.lang.reflect.Method;
import java.util.LinkedHashSet;
import java.util.Set;

public final class WallpaperLibraryTest {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static String repeatedHex64() {
        StringBuilder value = new StringBuilder(64);
        for (int i = 0; i < 64; i++) value.append('a');
        return value.toString();
    }

    private static void localImportIds() {
        String id = repeatedHex64() + ".img";
        check(WallpaperActivity.validLocalImportId(id), "desktop SHA-256 image name must remain accepted");
        check(!WallpaperActivity.validLocalImportId(null), "null local id rejected");
        check(!WallpaperActivity.validLocalImportId(""), "empty local id rejected");
        check(!WallpaperActivity.validLocalImportId(repeatedHex64()), "missing .img suffix rejected");
        check(!WallpaperActivity.validLocalImportId(repeatedHex64().toUpperCase(java.util.Locale.ROOT) + ".img"),
                "uppercase hexadecimal id rejected");
        check(!WallpaperActivity.validLocalImportId("../" + id), "path traversal rejected");
        check(!WallpaperActivity.validLocalImportId("a".repeat(63) + ".img"), "short digest rejected");
    }

    private static void onlineFiltering() {
        check(WallpaperActivity.onlineMatches("Openverse", "风景", false, "全部来源", "全部题材"),
                "unfiltered photo must match");
        check(WallpaperActivity.onlineMatches("Openverse", "风景", false, "Openverse", "风景"),
                "exact provider and category must match");
        check(!WallpaperActivity.onlineMatches("Openverse", "风景", false, "GNOME", "风景"),
                "wrong provider must not match");
        check(!WallpaperActivity.onlineMatches("Openverse", "风景", false, "Openverse", "星空"),
                "wrong category must not match");
        check(WallpaperActivity.onlineMatches("NASA 图像库", "星空", true, "我的收藏", "星空"),
                "favorite must match favorites across providers");
        check(!WallpaperActivity.onlineMatches("NASA 图像库", "星空", false, "我的收藏", "全部题材"),
                "non-favorite must not match favorites");
        check(WallpaperActivity.onlineMatches("CalyxOS", "风景", false, null, null),
                "null restored filters fall back to all");
    }

    private static void paging() {
        check(WallpaperActivity.pageCount(0, 6) == 0, "empty catalog page count");
        check(WallpaperActivity.pageCount(1, 6) == 1, "single item page count");
        check(WallpaperActivity.pageCount(6, 6) == 1, "full page count");
        check(WallpaperActivity.pageCount(7, 6) == 2, "partial second page count");
        check(WallpaperActivity.clampPage(-1, 13, 6) == 0, "negative page clamps to first");
        check(WallpaperActivity.clampPage(99, 13, 6) == 2, "overflow page clamps to last");
        check(WallpaperActivity.clampPage(4, 0, 6) == 0, "empty catalog clamps to zero");
        check("13 张作品 · 第 2 / 3 页".equals(WallpaperActivity.pageSummary(13, 13, 1, 3)),
                "unfiltered page summary copy");
        check("筛选出 13 / 40 张 · 第 2 / 3 页".equals(WallpaperActivity.pageSummary(13, 40, 1, 3)),
                "filtered page summary copy");
    }

    private static void statusAndEmptyCopy() {
        check("在线目录已更新".equals(WallpaperActivity.listingStatusTitle(false, "")),
                "live status title");
        check("本机可用目录".equals(WallpaperActivity.listingStatusTitle(true, "")),
                "cached status title");
        check("部分来源暂未更新".equals(WallpaperActivity.listingStatusTitle(false, "NASA 图像库")),
                "partial missing status title");
        check("已保存目录 · 来源暂未更新".equals(WallpaperActivity.listingStatusTitle(true, "Openverse")),
                "cached missing status title");
        String detail = WallpaperActivity.listingStatusDetail(12, 3, false, "", 0);
        check(detail.contains("12 张作品") && detail.contains("3 个来源") && detail.contains("许可"),
                "live detail should include count, source count, and validation copy");
        check(WallpaperActivity.listingStatusDetail(12, 3, true, "Openverse", 0).contains("Openverse 暂未更新"),
                "missing source detail");
        check(WallpaperActivity.listingStatusDetail(12, 3, true, "", 0).contains("内置的授权目录"),
                "bundled fallback detail");
        check("图库暂时没有作品".equals(WallpaperActivity.emptyTitle(true, false)), "catalog empty title");
        check("收藏夹还是空的".equals(WallpaperActivity.emptyTitle(false, true)), "favorites empty title");
        check("没有符合条件的作品".equals(WallpaperActivity.emptyTitle(false, false)), "filter empty title");
        check(WallpaperActivity.emptyDetail(false, true).contains("长按任意作品"),
                "favorites empty state explains long press");
    }

    private static void featuredCatalog() {
        String[] ids = WallpaperCatalog.ids();
        check(ids.length == 5, "featured catalog should keep five entries");
        Set<String> unique = new LinkedHashSet<>();
        for (String id : ids) {
            check(unique.add(id), "duplicate featured id: " + id);
            check(!WallpaperCatalog.title(id).isEmpty(), "featured title missing for " + id);
            check(!WallpaperCatalog.author(id).isEmpty(), "featured author missing for " + id);
            check(WallpaperCatalog.credit(id).contains("CC0"), "featured CC0 credit missing for " + id);
        }
        check(WallpaperCatalog.title("missing").isEmpty(), "unknown featured title must be empty");
        check(WallpaperCatalog.author("missing").isEmpty(), "unknown featured author must be empty");
    }

    private static void licenseValidation() throws Exception {
        Method licenseUrl = WallpaperOnline.class.getDeclaredMethod("licenseUrl", String.class);
        licenseUrl.setAccessible(true);
        check("https://creativecommons.org/publicdomain/zero/1.0/".equals(licenseUrl.invoke(null, "CC0 1.0")),
                "CC0 license URL");
        check("https://creativecommons.org/licenses/by-sa/4.0/".equals(licenseUrl.invoke(null, "CC BY-SA 4.0")),
                "CC BY-SA license URL");
        check("https://www.nasa.gov/nasa-brand-center/images-and-media/".equals(licenseUrl.invoke(null, "NASA 媒体使用条款")),
                "NASA media terms URL");
        check("".equals(licenseUrl.invoke(null, "CC BY-NC 4.0")), "non-commercial license remains rejected");

        Method ccLicense = WallpaperOnline.class.getDeclaredMethod("ccLicense", String.class, String.class);
        ccLicense.setAccessible(true);
        check("CC BY 4.0".equals(ccLicense.invoke(null, "by", "4.0")), "Openverse CC BY normalization");
        check("CC0 1.0".equals(ccLicense.invoke(null, "cc0", "1.0")), "Openverse CC0 normalization");
        check(ccLicense.invoke(null, "by-nc", "4.0") == null, "Openverse non-commercial license rejected");
        check(ccLicense.invoke(null, "by", "1.0") == null, "unsupported CC version rejected");

        Method https = WallpaperOnline.class.getDeclaredMethod("https", String.class);
        https.setAccessible(true);
        check((Boolean) https.invoke(null, "https://example.com/image.jpg"), "plain HTTPS URL accepted");
        check(!(Boolean) https.invoke(null, "http://example.com/image.jpg"), "HTTP URL rejected");
        check(!(Boolean) https.invoke(null, "https://user@example.com/image.jpg"), "user-info URL rejected");

        Method host = WallpaperOnline.class.getDeclaredMethod("host", String.class, String.class);
        host.setAccessible(true);
        check((Boolean) host.invoke(null, "https://upload.wikimedia.org/x.jpg", "upload.wikimedia.org"),
                "expected media host accepted");
        check(!(Boolean) host.invoke(null, "https://evil-upload.wikimedia.org/x.jpg", "upload.wikimedia.org"),
                "lookalike media host rejected");
    }

    public static void main(String[] args) throws Exception {
        localImportIds();
        onlineFiltering();
        paging();
        statusAndEmptyCopy();
        featuredCatalog();
        licenseValidation();
        System.out.println("WallpaperLibraryTest: local import compatibility, filters, pagination, status/empty copy, featured metadata, license validation passed");
    }
}
