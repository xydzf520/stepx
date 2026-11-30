package com.stepx.companion.app;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.util.AtomicFile;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

import javax.net.ssl.HttpsURLConnection;

/** Licensed online galleries. Remote rows are validated before metadata or media is used. */
final class WallpaperOnline {
    private static final String BASE = "https://calyxos.gitlab.io/wallpapers/";
    private static final String OPENVERSE = "https://api.openverse.org/v1/images/";
    private static final String WIKIMEDIA = "https://commons.wikimedia.org/w/api.php";
    private static final String NASA = "https://images-api.nasa.gov/search";
    private static final int INDEX_LIMIT = 1024 * 1024;
    private static final int IMAGE_LIMIT = 32 * 1024 * 1024;
    private static final int THUMB_LIMIT = 2 * 1024 * 1024;
    private static final String[] PROVIDERS = {
            "CalyxOS", "KDE Plasma", "GNOME", "Openverse", "Wikimedia Commons", "NASA 图像库"
    };
    private final Map<String, Photo> approved = new LinkedHashMap<>();
    private final File cache;
    private final Context context;
    private final List<Photo> extra = new ArrayList<>();

    static final class Photo {
        final String id, title, author, source, license, licenseUrl, provider, category, original, thumbnail, sha256;

        Photo(JSONObject row) throws Exception {
            id = row.getString("id");
            title = row.getString("title");
            author = row.getString("author");
            source = row.getString("source");
            license = row.getString("license");
            licenseUrl = row.optString("licenseUrl", licenseUrl(license));
            category = row.getString("category");
            provider = row.optString("provider", "CalyxOS");
            String filename = row.optString("filename");
            original = row.optString("original", BASE + "wallpapers/" + filename);
            thumbnail = row.optString("thumbnail", BASE + "thumbnails/" + filename);
            sha256 = row.optString("sha256");
        }

        JSONObject json() throws Exception {
            JSONObject row = new JSONObject();
            row.put("id", id);
            row.put("title", title);
            row.put("author", author);
            row.put("source", source);
            row.put("license", license);
            row.put("licenseUrl", licenseUrl);
            row.put("provider", provider);
            row.put("category", category);
            row.put("original", original);
            row.put("thumbnail", thumbnail);
            row.put("sha256", sha256);
            return row;
        }

        String credit() { return author.isEmpty() ? "上游未署名" : author; }

        boolean matches(JSONObject row) throws Exception {
            JSONObject images = row.getJSONObject("urls");
            return title.equals(row.getString("description"))
                    && author.equals(row.getJSONObject("user").getString("name"))
                    && source.equals(row.getJSONObject("links").getString("webUri"))
                    && original.equals(images.getString("full"))
                    && thumbnail.equals(images.getString("thumb"));
        }

        boolean usable() {
            return !id.isEmpty() && id.length() <= 96 && id.matches("[A-Za-z0-9_-]+")
                    && !title.isEmpty() && title.length() <= 512
                    && https(source) && !licenseUrl.isEmpty()
                    && https(original) && (thumbnail.isEmpty() || https(thumbnail))
                    && !category.isEmpty();
        }
    }

    static final class Listing {
        final List<Photo> photos;
        final boolean cached;
        final String missing;
        final long updated;
        Listing(List<Photo> photos, boolean cached, String missing, long updated) {
            this.photos = photos;
            this.cached = cached;
            this.missing = missing;
            this.updated = updated;
        }
    }

    private static final class FetchResult {
        final List<Photo> photos = new ArrayList<>();
        final List<String> missing = new ArrayList<>();
        boolean live;
    }

    WallpaperOnline(Context context) throws Exception {
        this.context = context.getApplicationContext();
        cache = new File(context.getCacheDir(), "online-wallpapers-v1");
        if (!cache.isDirectory() && !cache.mkdirs() && !cache.isDirectory()) {
            throw new IOException("无法准备在线图库缓存");
        }
        for (int resource : new int[]{R.raw.wallpaper_calyx, R.raw.wallpaper_collections}) {
          try (InputStream input = context.getResources().openRawResource(resource)) {
            JSONArray rows = new JSONArray(new String(read(input, INDEX_LIMIT), StandardCharsets.UTF_8));
            for (int i = 0; i < rows.length(); i++) {
                Photo photo = new Photo(rows.getJSONObject(i));
                approved.put(photo.id, photo);
                if (resource == R.raw.wallpaper_collections) extra.add(photo);
            }
          }
        }
    }

    Photo photo(String id) { return approved.get(id); }

    synchronized Listing listing(boolean refresh) throws Exception {
        AtomicFile index = new AtomicFile(new File(cache, "catalog-v2.json"));
        List<Photo> previous = readCatalog(index);
        if (refresh || !index.getBaseFile().isFile()) {
            try {
                FetchResult result = fetchSources(previous);
                if (result.live) {
                    JSONArray rows = new JSONArray();
                    for (Photo photo : result.photos) rows.put(photo.json());
                    write(index, rows.toString().getBytes(StandardCharsets.UTF_8));
                    return combined(result.photos, false, result.missing, System.currentTimeMillis());
                }
                return combined(result.photos, true, result.missing, index.getBaseFile().lastModified());
            } catch (Exception offline) {
                if (Thread.currentThread().isInterrupted()) throw offline;
            }
        }
        if (!previous.isEmpty()) return combined(previous, true, new ArrayList<>(), index.getBaseFile().lastModified());
        List<Photo> seed = new ArrayList<>();
        for (Photo p : approved.values()) if ("CalyxOS".equals(p.provider)) seed.add(p);
        return combined(seed, true, new ArrayList<>(), 0);
    }

    private List<Photo> readCatalog(AtomicFile index) {
        if (!index.getBaseFile().isFile()) return new ArrayList<>();
        try (InputStream input = index.openRead()) {
            JSONArray rows = new JSONArray(new String(read(input, INDEX_LIMIT), StandardCharsets.UTF_8));
            List<Photo> photos = new ArrayList<>();
            for (int i = 0; i < rows.length(); i++) {
                try {
                    Photo photo = new Photo(rows.getJSONObject(i));
                    if (photo.usable()) {
                        approved.put(photo.id, photo);
                        photos.add(photo);
                    }
                } catch (Exception ignored) {
                    // A single stale or incompatible row must not hide the rest of the catalog.
                }
            }
            return photos;
        } catch (Exception unusableCache) {
            return new ArrayList<>();
        }
    }

    private FetchResult fetchSources(List<Photo> previous) throws Exception {
        FetchResult result = new FetchResult();
        try {
            List<Photo> calyx = fetchCalyx();
            if (calyx.isEmpty()) throw new IOException("CalyxOS 没有可用作品");
            result.live = true;
            result.photos.addAll(calyx);
        } catch (Exception failure) {
            result.missing.add("CalyxOS");
            List<Photo> cached = providerRows(previous, "CalyxOS");
            if (cached.isEmpty()) {
                for (Photo p : approved.values()) if ("CalyxOS".equals(p.provider)) cached.add(p);
            }
            result.photos.addAll(cached);
        }
        try {
            List<Photo> rows = fetchOpenverse();
            result.live = true;
            result.photos.addAll(rows);
        } catch (Exception failure) {
            result.missing.add("Openverse");
            result.photos.addAll(providerRows(previous, "Openverse"));
        }
        try {
            List<Photo> rows = fetchWikimedia();
            result.live = true;
            result.photos.addAll(rows);
        } catch (Exception failure) {
            result.missing.add("Wikimedia Commons");
            result.photos.addAll(providerRows(previous, "Wikimedia Commons"));
        }
        try {
            List<Photo> rows = fetchNasa();
            result.live = true;
            result.photos.addAll(rows);
        } catch (Exception failure) {
            result.missing.add("NASA 图像库");
            result.photos.addAll(providerRows(previous, "NASA 图像库"));
        }
        if (!result.live && previous.isEmpty()) throw new IOException("所有在线壁纸来源暂不可用");
        return result;
    }

    private static List<Photo> providerRows(List<Photo> rows, String provider) {
        List<Photo> selected = new ArrayList<>();
        for (Photo photo : rows) if (provider.equals(photo.provider)) selected.add(photo);
        return selected;
    }

    private List<Photo> fetchCalyx() throws Exception {
        JSONArray rows = new JSONArray(new String(fetch(BASE + "photos/index.json", INDEX_LIMIT), StandardCharsets.UTF_8));
        List<Photo> photos = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        for (int i = 0; i < rows.length(); i++) {
            JSONObject row = rows.optJSONObject(i);
            if (row == null) continue;
            Photo photo = approved.get(row.optString("id"));
            if (photo != null && photo.matches(row) && seen.add(photo.id)) photos.add(photo);
        }
        if (photos.isEmpty()) throw new IOException("在线目录暂未返回可用壁纸");
        return photos;
    }

    private List<Photo> fetchOpenverse() throws Exception {
        String[][] queries = {
                {"mountain landscape nature", "风景"},
                {"flowers plant", "花鸟草木"},
                {"city architecture building", "城市建筑"},
                {"coffee cup", "静物"},
                {"abstract texture", "抽象"},
                {"abstract pattern", "抽象"}
        };
        List<Photo> photos = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        int failures = 0;
        for (String[] query : queries) {
            try {
                String url = OPENVERSE + "?" + params(new String[][]{
                        {"q", query[0]}, {"license", "cc0,by,by-sa"}, {"source", "wordpress"},
                        {"aspect_ratio", "wide"}, {"size", "large"}, {"extension", "jpg"},
                        {"page_size", "8"}, {"filter_dead", "true"}, {"mature", "false"}
                });
                JSONArray rows = new JSONObject(new String(fetch(url, INDEX_LIMIT), StandardCharsets.UTF_8)).getJSONArray("results");
                for (int i = 0; i < rows.length(); i++) {
                    Photo photo = openversePhoto(rows.optJSONObject(i), query[1]);
                    if (photo != null && seen.add(photo.id)) {
                        approved.put(photo.id, photo);
                        photos.add(photo);
                    }
                }
            } catch (Exception failure) {
                failures++;
            }
        }
        if (photos.isEmpty() || failures == queries.length) throw new IOException("Openverse 暂未返回可用壁纸");
        return photos;
    }

    private static Photo openversePhoto(JSONObject row, String category) {
        try {
            if (row == null || row.optBoolean("mature", true)) return null;
            String id = row.getString("id");
            if (!id.matches("[0-9a-f-]{36}")) return null;
            long width = row.optLong("width"), height = row.optLong("height");
            if (width < 1200 || height < 700 || width * height > 32_000_000) return null;
            String license = ccLicense(row.getString("license"), row.getString("license_version"));
            if (license == null) return null;
            String legal = licenseUrl(license);
            if (!trimSlash(row.getString("license_url")).equals(trimSlash(legal))) return null;
            String original = row.getString("url");
            if (!withoutQuery(original).toLowerCase(java.util.Locale.ROOT).endsWith(".jpg")) return null;
            return makePhoto("openverse-" + id, clean(row.getString("title"), 180),
                    clean(row.optString("creator"), 160), row.getString("foreign_landing_url"), license,
                    "Openverse", category, row.getString("thumbnail"), original, "");
        } catch (Exception invalid) {
            return null;
        }
    }

    private List<Photo> fetchWikimedia() throws Exception {
        String[][] queries = {
                {"Featured pictures of landscapes", "风景"},
                {"Featured pictures of plants", "花鸟草木"},
                {"Featured pictures of architecture", "城市建筑"},
                {"Featured still-life photographs", "静物"},
                {"Featured pictures of astronomy", "星空"}
        };
        List<Photo> photos = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        int failures = 0;
        for (String[] query : queries) {
            try {
                String url = WIKIMEDIA + "?" + params(new String[][]{
                        {"action", "query"}, {"generator", "categorymembers"},
                        {"gcmtitle", "Category:" + query[0]}, {"gcmtype", "file"}, {"gcmlimit", "8"},
                        {"prop", "imageinfo"}, {"iiprop", "url|size|mime|extmetadata"},
                        {"iiurlwidth", "1600"}, {"format", "json"}, {"formatversion", "2"}
                });
                JSONArray pages = new JSONObject(new String(fetch(url, INDEX_LIMIT), StandardCharsets.UTF_8))
                        .getJSONObject("query").getJSONArray("pages");
                for (int i = 0; i < pages.length(); i++) {
                    Photo photo = wikimediaPhoto(pages.optJSONObject(i), query[1]);
                    if (photo != null && seen.add(photo.id)) {
                        approved.put(photo.id, photo);
                        photos.add(photo);
                    }
                }
            } catch (Exception failure) {
                failures++;
            }
        }
        if (photos.isEmpty() || failures == queries.length) throw new IOException("Wikimedia Commons 暂未返回可用壁纸");
        return photos;
    }

    private static Photo wikimediaPhoto(JSONObject page, String category) {
        try {
            if (page == null) return null;
            JSONArray infos = page.getJSONArray("imageinfo");
            JSONObject info = infos.getJSONObject(0);
            if (!"image/jpeg".equals(info.getString("mime"))) return null;
            long width = info.getLong("width"), height = info.getLong("height");
            if (width < 1200 || height < 700 || width * height > 160_000_000) return null;
            String license = stripHtml(metadata(info, "LicenseShortName"), 80);
            if ("Public domain".equalsIgnoreCase(license)) license = "Public Domain";
            String legal = licenseUrl(license);
            if (legal.isEmpty()) return null;
            String rowLicense = metadata(info, "LicenseUrl");
            if (!rowLicense.isEmpty() && !trimSlash(rowLicense).equals(trimSlash(legal))) return null;
            String originalUrl = withoutQuery(info.getString("url"));
            String thumb = withoutQuery(info.optString("thumburl", originalUrl));
            long size = info.optLong("size", Long.MAX_VALUE);
            String original = size <= 16 * 1024 * 1024 && width * height <= 32_000_000 ? originalUrl : thumb;
            return makePhoto("wikimedia-" + page.getLong("pageid"), wikimediaTitle(page, info),
                    stripHtml(metadata(info, "Artist"), 160), withoutQuery(info.getString("descriptionurl")), license,
                    "Wikimedia Commons", category, thumb, original, "");
        } catch (Exception invalid) {
            return null;
        }
    }

    private List<Photo> fetchNasa() throws Exception {
        String[][] queries = {
                {"galaxy nebula", "星空"},
                {"hubble nebula", "星空"},
                {"earth observation landscape", "风景"}
        };
        List<Photo> photos = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        int failures = 0;
        for (String[] query : queries) {
            try {
                String url = NASA + "?" + params(new String[][]{
                        {"q", query[0]}, {"media_type", "image"}, {"page_size", "10"}
                });
                JSONArray items = new JSONObject(new String(fetch(url, INDEX_LIMIT), StandardCharsets.UTF_8))
                        .getJSONObject("collection").getJSONArray("items");
                for (int i = 0; i < items.length(); i++) {
                    Photo photo = nasaPhoto(items.optJSONObject(i), query[1]);
                    if (photo != null && seen.add(photo.id)) {
                        approved.put(photo.id, photo);
                        photos.add(photo);
                    }
                }
            } catch (Exception failure) {
                failures++;
            }
        }
        if (photos.isEmpty() || failures == queries.length) throw new IOException("NASA 图像库暂未返回可用壁纸");
        return photos;
    }

    private static Photo nasaPhoto(JSONObject item, String category) {
        try {
            if (item == null) return null;
            JSONObject data = item.getJSONArray("data").getJSONObject(0);
            String nasaId = data.getString("nasa_id");
            if (!nasaId.matches("[A-Za-z0-9_-]{1,64}")) return null;
            String creator = data.optString("secondary_creator", "NASA");
            String description = data.optString("description").toLowerCase(java.util.Locale.ROOT);
            if (!creator.contains("NASA") || description.contains("copyright") || description.contains("©")) return null;
            JSONObject originalLink = nasaLink(item.getJSONArray("links"), true);
            JSONObject thumbLink = nasaLink(item.getJSONArray("links"), false);
            if (originalLink == null || thumbLink == null) return null;
            long width = originalLink.optLong("width"), height = originalLink.optLong("height");
            long size = originalLink.optLong("size", Long.MAX_VALUE);
            if (width < 900 || height < 500 || width * height > 32_000_000 || size > 16 * 1024 * 1024) return null;
            return makePhoto("nasa-" + nasaId, clean(data.getString("title"), 160), clean(creator, 160),
                    "https://images.nasa.gov/details/" + nasaId, "NASA 媒体使用条款",
                    "NASA 图像库", category, thumbLink.getString("href"), originalLink.getString("href"), "");
        } catch (Exception invalid) {
            return null;
        }
    }

    private static JSONObject nasaLink(JSONArray links, boolean canonical) throws Exception {
        for (int i = 0; i < links.length(); i++) {
            JSONObject link = links.optJSONObject(i);
            if (link == null || !"image".equals(link.optString("render"))) continue;
            String rel = link.optString("rel");
            if (!(canonical ? "canonical".equals(rel) : "preview".equals(rel) || "alternate".equals(rel))) continue;
            if (link.optString("href").toLowerCase(java.util.Locale.ROOT).endsWith(".jpg")) return link;
        }
        return null;
    }

    private static Photo makePhoto(String id, String title, String artist, String source, String license,
                                   String provider, String category, String thumbnail, String original, String sha256) {
        try {
            JSONObject row = new JSONObject();
            row.put("id", id);
            row.put("title", title);
            row.put("author", artist);
            row.put("source", source);
            row.put("license", license);
            row.put("licenseUrl", licenseUrl(license));
            row.put("provider", provider);
            row.put("category", category);
            row.put("thumbnail", thumbnail);
            row.put("original", original);
            row.put("sha256", sha256);
            Photo photo = new Photo(row);
            boolean host = true;
            if ("Openverse".equals(provider)) {
                host = photo.thumbnail.startsWith("https://api.openverse.org/v1/images/");
            } else if ("Wikimedia Commons".equals(provider)) {
                host = host(photo.source, "commons.wikimedia.org")
                        && (host(photo.thumbnail, "thumb.wikimedia.org") || host(photo.thumbnail, "upload.wikimedia.org"))
                        && (host(photo.original, "thumb.wikimedia.org") || host(photo.original, "upload.wikimedia.org"));
            } else if ("NASA 图像库".equals(provider)) {
                host = host(photo.source, "images.nasa.gov")
                        && host(photo.thumbnail, "images-assets.nasa.gov")
                        && host(photo.original, "images-assets.nasa.gov");
            }
            return photo.usable() && host ? photo : null;
        } catch (Exception invalid) {
            return null;
        }
    }

    private Listing combined(List<Photo> rows, boolean cached, List<String> missing, long updated) {
        Map<String, List<Photo>> groups = new LinkedHashMap<>();
        for (String provider : PROVIDERS) groups.put(provider, new ArrayList<>());
        Set<String> seen = new HashSet<>();
        for (Photo photo : rows) {
            List<Photo> group = groups.get(photo.provider);
            if (group != null && seen.add(photo.id)) group.add(photo);
        }
        for (Photo photo : extra) {
            List<Photo> group = groups.get(photo.provider);
            if (group != null && seen.add(photo.id)) group.add(photo);
        }
        List<Photo> all = new ArrayList<>();
        boolean more = true;
        while (more) {
            more = false;
            for (String provider : PROVIDERS) {
                List<Photo> group = groups.get(provider);
                if (!group.isEmpty()) {
                    all.add(group.remove(0));
                    more = true;
                }
            }
        }
        return new Listing(all, cached, String.join("、", missing), updated);
    }

    Bitmap thumbnail(Photo photo) throws IOException {
        if (photo.thumbnail.isEmpty()) {
            int resource = context.getResources().getIdentifier(photo.id.replace('-', '_'), "raw", context.getPackageName());
            if (resource == 0) throw new IOException("缺少预览图");
            return BitmapFactory.decodeResource(context.getResources(), resource);
        }
        return BitmapFactory.decodeFile(image(photo, true).getAbsolutePath());
    }

    synchronized File original(String id) throws IOException {
        Photo photo = approved.get(id);
        if (photo == null) throw new IOException("未找到这张在线壁纸");
        return image(photo, false);
    }

    private File image(Photo photo, boolean small) throws IOException {
        boolean shared = photo.thumbnail.equals(photo.original);
        String prefix = small && !shared ? "thumb-" : "original-";
        File file = new File(cache, prefix + photo.id + ".img");
        if (file.isFile() && file.length() > 0) {
            file.setLastModified(System.currentTimeMillis());
            return file;
        }
        int limit = small && !shared ? THUMB_LIMIT : IMAGE_LIMIT;
        byte[] bytes = fetch(small ? photo.thumbnail : photo.original, limit);
        if (!small && !photo.sha256.isEmpty()) {
            try {
                byte[] hash = java.security.MessageDigest.getInstance("SHA-256").digest(bytes);
                StringBuilder hex = new StringBuilder(64);
                for (byte b : hash) hex.append(String.format(java.util.Locale.ROOT,"%02x",b & 255));
                if (!photo.sha256.contentEquals(hex)) throw new IOException("原图校验失败");
            } catch (java.security.NoSuchAlgorithmException e) { throw new IOException(e); }
        }
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, options);
        long pixels = (long) options.outWidth * options.outHeight;
        long maxPixels = small && !shared ? 4_000_000 : 32_000_000;
        if (options.outWidth < 1 || options.outHeight < 1 || pixels > maxPixels) {
            throw new IOException("图片格式或尺寸不受支持");
        }
        write(new AtomicFile(file), bytes);
        File[] files = cache.listFiles((dir, name) -> name.startsWith(prefix) && name.endsWith(".img"));
        if (files != null) {
            java.util.Arrays.sort(files, (left, right) -> Long.compare(right.lastModified(), left.lastModified()));
            for (int i = small ? 80 : 8; i < files.length; i++) {
                if (!file.equals(files[i])) files[i].delete();
            }
        }
        return file;
    }

    private static String params(String[][] values) throws IOException {
        StringBuilder out = new StringBuilder();
        for (String[] value : values) {
            if (out.length() > 0) out.append('&');
            out.append(URLEncoder.encode(value[0], "UTF-8")).append('=')
                    .append(URLEncoder.encode(value[1], "UTF-8"));
        }
        return out.toString();
    }

    private static String licenseUrl(String license) {
        if ("LGPLv3".equals(license)) return "https://www.gnu.org/licenses/lgpl-3.0.html";
        if ("CC BY-SA 4.0".equals(license)) return "https://creativecommons.org/licenses/by-sa/4.0/";
        if ("CC BY-SA 3.0".equals(license)) return "https://creativecommons.org/licenses/by-sa/3.0/";
        if ("CC BY-SA 2.5".equals(license)) return "https://creativecommons.org/licenses/by-sa/2.5/";
        if ("CC BY-SA 2.0".equals(license)) return "https://creativecommons.org/licenses/by-sa/2.0/";
        if ("CC BY 4.0".equals(license)) return "https://creativecommons.org/licenses/by/4.0/";
        if ("CC BY 3.0".equals(license)) return "https://creativecommons.org/licenses/by/3.0/";
        if ("CC BY 2.5".equals(license)) return "https://creativecommons.org/licenses/by/2.5/";
        if ("CC BY 2.0".equals(license)) return "https://creativecommons.org/licenses/by/2.0/";
        if ("CC0 1.0".equals(license)) return "https://creativecommons.org/publicdomain/zero/1.0/";
        if ("Public Domain".equals(license)) return "https://creativecommons.org/publicdomain/mark/1.0/";
        if ("NASA 媒体使用条款".equals(license)) return "https://www.nasa.gov/nasa-brand-center/images-and-media/";
        return "";
    }

    private static String ccLicense(String shortName, String version) {
        if ("cc0".equals(shortName) && "1.0".equals(version)) return "CC0 1.0";
        if (!"2.0".equals(version) && !"2.5".equals(version) && !"3.0".equals(version) && !"4.0".equals(version)) return null;
        if ("by".equals(shortName)) return "CC BY " + version;
        if ("by-sa".equals(shortName)) return "CC BY-SA " + version;
        return null;
    }

    private static String metadata(JSONObject info, String key) {
        try {
            return info.getJSONObject("extmetadata").getJSONObject(key).getString("value");
        } catch (Exception missing) {
            return "";
        }
    }

    private static String wikimediaTitle(JSONObject page, JSONObject info) throws Exception {
        String objectName = stripHtml(metadata(info, "ObjectName"), 160);
        if (!objectName.isEmpty()) return objectName;
        String title = page.getString("title");
        if (title.startsWith("File:")) title = title.substring(5);
        int dot = title.lastIndexOf('.');
        if (dot > 0) title = title.substring(0, dot);
        return clean(title.replace('_', ' '), 160);
    }

    private static String stripHtml(String value, int max) {
        return clean(value.replaceAll("<[^>]*>", "")
                .replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")
                .replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " "), max);
    }

    private static String clean(String value, int max) {
        String text = value.trim().replaceAll("\\s+", " ");
        return text.length() <= max ? text : text.substring(0, max);
    }

    private static String trimSlash(String value) {
        return value.endsWith("/") ? value.substring(0, value.length() - 1) : value;
    }

    private static String withoutQuery(String value) {
        int query = value.indexOf('?');
        int fragment = value.indexOf('#');
        int end = query < 0 ? fragment : fragment < 0 ? query : Math.min(query, fragment);
        return end < 0 ? value : value.substring(0, end);
    }

    private static boolean https(String value) {
        try {
            URL url = new URL(value);
            return "https".equals(url.getProtocol()) && url.getUserInfo() == null && !url.getHost().isEmpty();
        } catch (Exception invalid) {
            return false;
        }
    }

    private static boolean host(String value, String expected) {
        try {
            return expected.equalsIgnoreCase(new URL(value).getHost());
        } catch (Exception invalid) {
            return false;
        }
    }

    private static byte[] fetch(String path, int limit) throws IOException {
        HttpsURLConnection connection = (HttpsURLConnection) new URL(path).openConnection();
        try {
            connection.setInstanceFollowRedirects(false);
            connection.setConnectTimeout(5000);
            connection.setReadTimeout(6000);
            connection.setRequestProperty("Accept-Encoding", "identity");
            connection.setRequestProperty("User-Agent", "StepX-Companion/0.2");
            if (connection.getResponseCode() != 200) throw new IOException("在线图库暂不可用");
            try (InputStream input = connection.getInputStream()) {
                return read(input, limit);
            }
        } finally {
            connection.disconnect();
        }
    }

    private static byte[] read(InputStream input, int limit) throws IOException {
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        byte[] buffer = new byte[16384];
        long deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(25);
        int count;
        while ((count = input.read(buffer)) != -1) {
            if (Thread.currentThread().isInterrupted() || System.nanoTime() > deadline) {
                throw new IOException("图库读取中断，请重试");
            }
            if (output.size() + count > limit) throw new IOException("在线资源超出大小限制");
            output.write(buffer, 0, count);
        }
        return output.toByteArray();
    }

    private static void write(AtomicFile file, byte[] bytes) throws IOException {
        FileOutputStream output = file.startWrite();
        try {
            output.write(bytes);
            file.finishWrite(output);
        } catch (IOException failure) {
            file.failWrite(output);
            throw failure;
        }
    }
}
