//! Licensed online wallpaper catalogs, their immutable local cache, and media validation.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

const BASE: &str = "https://calyxos.gitlab.io/wallpapers/";
const INDEX: &str = "https://calyxos.gitlab.io/wallpapers/photos/index.json";
const RIGHTS: &str = "https://raw.githubusercontent.com/CalyxOS/wallpapers/main/sources.yml";
const RIGHTS_GITLAB: &str = "https://gitlab.com/CalyxOS/wallpapers/-/raw/main/sources.yml";
const OPENVERSE: &str = "https://api.openverse.org/v1/images/";
const WIKIMEDIA: &str = "https://commons.wikimedia.org/w/api.php";
const NASA: &str = "https://images-api.nasa.gov/search";
const INDEX_LIMIT: usize = 1024 * 1024;
pub const CATEGORIES: &[&str] = &[
    "风景",
    "花鸟草木",
    "城市建筑",
    "静物",
    "抽象",
    "星空",
    "其他",
];
pub const PROVIDERS: &[&str] = &[
    "CalyxOS",
    "KDE Plasma",
    "GNOME",
    "Openverse",
    "Wikimedia Commons",
    "NASA 图像库",
];
const CALYX_SEED: &str = include_str!("../companion-app/res/raw/wallpaper_calyx.json");
const COLLECTIONS: &str = include_str!("../companion-app/res/raw/wallpaper_collections.json");

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FeedPhoto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub license: String,
    pub source_url: String,
    pub license_url: String,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    thumbnail: String,
    #[serde(default)]
    original: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    filename: String,
}

pub struct CatalogRefresh {
    pub photos: Vec<FeedPhoto>,
    pub errors: Vec<String>,
}

#[derive(Deserialize)]
struct Seed {
    id: String,
    title: String,
    author: String,
    source: String,
    license: String,
    #[serde(default)]
    filename: String,
    category: String,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    thumbnail: String,
    #[serde(default)]
    original: String,
    #[serde(default)]
    sha256: String,
}

impl Seed {
    fn photo(&self) -> FeedPhoto {
        FeedPhoto {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.author.clone(),
            source_url: self.source.clone(),
            license: self.license.clone(),
            license_url: license_url(&self.license).expect("reviewed license").into(),
            provider: self.provider.clone(),
            category: self.category.clone(),
            thumbnail: self.thumbnail.clone(),
            original: self.original.clone(),
            sha256: self.sha256.clone(),
            filename: self.filename.clone(),
        }
    }
}

fn seeds() -> &'static (Vec<Seed>, HashMap<String, usize>) {
    static SEEDS: std::sync::OnceLock<(Vec<Seed>, HashMap<String, usize>)> =
        std::sync::OnceLock::new();
    SEEDS.get_or_init(|| {
        let mut rows: Vec<Seed> = serde_json::from_str(CALYX_SEED).expect("bundled CalyxOS index");
        rows.extend(
            serde_json::from_str::<Vec<Seed>>(COLLECTIONS).expect("bundled wallpaper collections"),
        );
        let lookup = rows
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        (rows, lookup)
    })
}

fn gnome_preview(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "gnome-seasunset" => include_bytes!("../companion-app/res/raw/gnome_seasunset.jpg"),
        "gnome-road" => include_bytes!("../companion-app/res/raw/gnome_road.jpg"),
        "gnome-acrylic" => include_bytes!("../companion-app/res/raw/gnome_acrylic.jpg"),
        "gnome-dark-ivy" => include_bytes!("../companion-app/res/raw/gnome_dark_ivy.jpg"),
        "gnome-coldwarm" => include_bytes!("../companion-app/res/raw/gnome_coldwarm.jpg"),
        "gnome-lightwaves" => include_bytes!("../companion-app/res/raw/gnome_lightwaves.jpg"),
        "gnome-endless-shapes" => {
            include_bytes!("../companion-app/res/raw/gnome_endless_shapes.jpg")
        }
        _ => return None,
    })
}

#[derive(Deserialize)]
struct Listing {
    id: String,
    description: String,
    user: Artist,
    urls: Images,
    links: Links,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
}

#[derive(Deserialize)]
struct Images {
    full: String,
    thumb: String,
}

#[derive(Deserialize)]
struct Links {
    #[serde(rename = "webUri")]
    source: String,
}

#[derive(Deserialize)]
struct Rights {
    name: String,
    author: String,
    #[serde(default)]
    info_url: String,
    #[serde(default)]
    license: String,
}

pub fn cache_dir() -> PathBuf {
    crate::wallpapers::cache_root().join("online")
}

fn license_url(label: &str) -> Option<&'static str> {
    Some(match label {
        "LGPLv3" => "https://www.gnu.org/licenses/lgpl-3.0.html",
        "CC BY-SA 4.0" => "https://creativecommons.org/licenses/by-sa/4.0/",
        "CC BY-SA 3.0" => "https://creativecommons.org/licenses/by-sa/3.0/",
        "CC BY-SA 2.5" => "https://creativecommons.org/licenses/by-sa/2.5/",
        "CC BY-SA 2.0" => "https://creativecommons.org/licenses/by-sa/2.0/",
        "CC BY 4.0" => "https://creativecommons.org/licenses/by/4.0/",
        "CC BY 3.0" => "https://creativecommons.org/licenses/by/3.0/",
        "CC BY 2.5" => "https://creativecommons.org/licenses/by/2.5/",
        "CC BY 2.0" => "https://creativecommons.org/licenses/by/2.0/",
        "CC0 1.0" => "https://creativecommons.org/publicdomain/zero/1.0/",
        "Public Domain" => "https://creativecommons.org/publicdomain/mark/1.0/",
        "NASA 媒体使用条款" => "https://www.nasa.gov/nasa-brand-center/images-and-media/",
        _ => return None,
    })
}

fn good_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

fn clean_text(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

fn strip_html(s: &str, max: usize) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    clean_text(&text, max)
}

fn https_url(value: &str, max: usize) -> bool {
    good_text(value, max)
        && url::Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

fn host_is(value: &str, allowed: &[&str]) -> bool {
    url::Url::parse(value)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| allowed.contains(&host.as_str()))
}

fn without_query(value: &str) -> String {
    let Ok(mut url) = url::Url::parse(value) else {
        return String::new();
    };
    url.set_query(None);
    url.set_fragment(None);
    url.into()
}

fn safe_filename(name: &str) -> bool {
    if name.len() > 240 || !(name.ends_with(".jpg") || name.ends_with(".png")) {
        return false;
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'%'))
    {
        return false;
    }
    // Calyx encodes some artists' names. Check the actual segment too so escaped
    // path separators, double encoding and control characters cannot become URLs.
    let Some((decoded, _)) = url::form_urlencoded::parse(name.as_bytes()).next() else {
        return false;
    };
    !decoded.starts_with('.')
        && !decoded.contains("..")
        && decoded
            .chars()
            .all(|c| c.is_alphanumeric() || ".-_!' ".contains(c))
}

impl FeedPhoto {
    fn seed(&self) -> Option<&'static Seed> {
        let (rows, lookup) = seeds();
        lookup.get(&self.id).map(|i| &rows[*i])
    }

    pub fn credit(&self) -> &str {
        if self.artist.is_empty() {
            "上游未署名"
        } else {
            &self.artist
        }
    }

    pub fn provider(&self) -> &str {
        if !self.provider.is_empty() {
            return &self.provider;
        }
        self.seed()
            .map(|s| s.provider.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("CalyxOS")
    }

    pub fn category(&self) -> &str {
        if !self.category.is_empty() {
            return &self.category;
        }
        self.seed().map(|s| s.category.as_str()).unwrap_or("其他")
    }

    fn common_valid(&self) -> bool {
        good_text(&self.id, 96)
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            && good_text(&self.title, 512)
            && (good_text(&self.artist, 256) || self.artist.is_empty())
            && https_url(&self.source_url, 2048)
            && license_url(&self.license) == Some(self.license_url.as_str())
            && CATEGORIES.contains(&self.category())
            && (self.thumbnail.is_empty() || https_url(&self.thumbnail, 2048))
            && (self.original.is_empty() || https_url(&self.original, 2048))
            && (self.sha256.is_empty()
                || self.sha256.len() == 64 && self.sha256.bytes().all(|c| c.is_ascii_hexdigit()))
    }

    fn valid_calyx(&self) -> bool {
        self.provider() == "CalyxOS"
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && (good_text(&self.artist, 256)
                || self.artist.is_empty()
                    && self.seed().is_some_and(|s| {
                        s.author.is_empty()
                            && s.source == self.source_url
                            && s.title == self.title
                            && s.license == self.license
                            && s.filename == self.filename
                    }))
            && (self.source_url == "https://launchpad.net/ubuntu-wallpapers"
                || self
                    .source_url
                    .starts_with("https://commons.wikimedia.org/wiki/File:"))
            && safe_filename(&self.filename)
    }

    fn valid_collection_seed(&self) -> bool {
        self.seed().is_some_and(|s| {
            s.provider == self.provider()
                && s.title == self.title
                && s.author == self.artist
                && s.source == self.source_url
                && s.license == self.license
                && s.thumbnail == self.thumbnail
                && s.original == self.original
                && s.sha256 == self.sha256
        })
    }

    fn valid_openverse(&self) -> bool {
        self.id.strip_prefix("openverse-").is_some_and(|id| {
            id.len() == 36 && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
        }) && self.thumbnail
            == format!(
                "https://api.openverse.org/v1/images/{}/thumb/",
                &self.id[10..]
            )
    }

    fn valid_wikimedia(&self) -> bool {
        self.id
            .strip_prefix("wikimedia-")
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
            && host_is(&self.source_url, &["commons.wikimedia.org"])
            && host_is(
                &self.thumbnail,
                &["thumb.wikimedia.org", "upload.wikimedia.org"],
            )
            && host_is(
                &self.original,
                &["thumb.wikimedia.org", "upload.wikimedia.org"],
            )
    }

    fn valid_nasa(&self) -> bool {
        self.id.strip_prefix("nasa-").is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        }) && self.license == "NASA 媒体使用条款"
            && host_is(&self.source_url, &["images.nasa.gov"])
            && host_is(&self.thumbnail, &["images-assets.nasa.gov"])
            && host_is(&self.original, &["images-assets.nasa.gov"])
    }

    fn valid(&self) -> bool {
        if !self.common_valid() {
            return false;
        }
        match self.provider() {
            "CalyxOS" => self.valid_calyx(),
            "KDE Plasma" | "GNOME" => self.valid_collection_seed(),
            "Openverse" => self.valid_openverse(),
            "Wikimedia Commons" => self.valid_wikimedia(),
            "NASA 图像库" => self.valid_nasa(),
            _ => false,
        }
    }
}

fn join_catalog(index: &[u8], rights: &[u8]) -> Result<Vec<FeedPhoto>> {
    let rows: Vec<Listing> = serde_json::from_slice(index).context("CalyxOS 图库目录无效")?;
    let rights: Vec<Rights> = serde_yaml::from_slice(rights).context("CalyxOS 授权清单无效")?;
    let mut by_work = HashMap::new();
    for r in &rights {
        // Conflicting records are ambiguous even when one claims an allowed license.
        by_work
            .entry((&r.name, &r.author, &r.info_url))
            .and_modify(|v: &mut Option<&str>| {
                if *v != Some(&r.license) {
                    *v = None;
                }
            })
            .or_insert(Some(&r.license));
    }
    let mut photos = Vec::new();
    let mut seen = HashSet::new();
    for row in rows {
        let key = (&row.description, &row.user.name, &row.links.source);
        let Some(label) = by_work.get(&key).copied().flatten().map(str::to_owned) else {
            continue;
        };
        let Some(legal) = license_url(&label) else {
            continue;
        };
        let Some(filename) = row
            .urls
            .full
            .strip_prefix(BASE)
            .and_then(|s| s.strip_prefix("wallpapers/"))
        else {
            continue;
        };
        if row
            .urls
            .thumb
            .strip_prefix(BASE)
            .and_then(|s| s.strip_prefix("thumbnails/"))
            != Some(filename)
        {
            continue;
        }
        let photo = FeedPhoto {
            id: row.id,
            title: row.description,
            artist: row.user.name,
            license: label,
            source_url: row.links.source,
            license_url: legal.into(),
            provider: String::new(),
            category: String::new(),
            thumbnail: String::new(),
            original: String::new(),
            sha256: String::new(),
            filename: filename.into(),
        };
        if photo.valid() && seen.insert(photo.id.clone()) {
            photos.push(photo);
        }
    }
    ensure!(!photos.is_empty(), "在线图库中没有可核实授权的壁纸");
    Ok(photos)
}

fn query_url(base: &str, params: &[(&str, &str)]) -> String {
    let mut url = url::Url::parse(base).expect("fixed API URL");
    for (key, value) in params {
        url.query_pairs_mut().append_pair(key, value);
    }
    url.into()
}

fn cc_license_name(short: &str, version: &str) -> Option<String> {
    if !matches!(version, "2.0" | "2.5" | "3.0" | "4.0") && short != "cc0" {
        return None;
    }
    Some(match short {
        "cc0" if version == "1.0" => "CC0 1.0".into(),
        "by" => format!("CC BY {version}"),
        "by-sa" => format!("CC BY-SA {version}"),
        _ => return None,
    })
}

fn openverse_row(row: &Value, category: &str) -> Option<FeedPhoto> {
    let id = row.get("id")?.as_str()?;
    if id.len() != 36 || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return None;
    }
    if row.get("mature").and_then(Value::as_bool).unwrap_or(true) {
        return None;
    }
    let width = row.get("width")?.as_u64()?;
    let height = row.get("height")?.as_u64()?;
    if width < 1200 || height < 700 || width.saturating_mul(height) > 32_000_000 {
        return None;
    }
    let license = cc_license_name(
        row.get("license")?.as_str()?,
        row.get("license_version")?.as_str()?,
    )?;
    let legal = license_url(&license)?;
    let row_license = row.get("license_url")?.as_str()?.trim_end_matches('/');
    if row_license != legal.trim_end_matches('/') {
        return None;
    }
    let original = row.get("url")?.as_str()?;
    if !without_query(original)
        .to_ascii_lowercase()
        .ends_with(".jpg")
    {
        return None;
    }
    let photo = FeedPhoto {
        id: format!("openverse-{id}"),
        title: clean_text(row.get("title")?.as_str()?, 180),
        artist: clean_text(
            row.get("creator")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            160,
        ),
        license,
        source_url: row.get("foreign_landing_url")?.as_str()?.into(),
        license_url: legal.into(),
        provider: "Openverse".into(),
        category: category.into(),
        thumbnail: row.get("thumbnail")?.as_str()?.into(),
        original: original.into(),
        sha256: String::new(),
        filename: String::new(),
    };
    photo.valid().then_some(photo)
}

fn parse_openverse(
    bytes: &[u8],
    category: &str,
    photos: &mut Vec<FeedPhoto>,
    seen: &mut HashSet<String>,
) -> Result<()> {
    let rows: Value = serde_json::from_slice(bytes).context("Openverse 目录无效")?;
    let Some(results) = rows.get("results").and_then(Value::as_array) else {
        bail!("Openverse 目录没有结果");
    };
    for row in results {
        if let Some(photo) = openverse_row(row, category) {
            if seen.insert(photo.id.clone()) {
                photos.push(photo);
            }
        }
    }
    Ok(())
}

fn openverse_catalog(
    fetch: &mut dyn FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<Vec<FeedPhoto>> {
    const QUERIES: &[(&str, &str)] = &[
        ("mountain landscape nature", "风景"),
        ("flowers plant", "花鸟草木"),
        ("city architecture building", "城市建筑"),
        ("coffee cup", "静物"),
        ("abstract texture", "抽象"),
        ("abstract pattern", "抽象"),
    ];
    let mut photos = Vec::new();
    let mut seen = HashSet::new();
    let mut errors = 0;
    for (query, category) in QUERIES {
        let url = query_url(
            OPENVERSE,
            &[
                ("q", query),
                ("license", "cc0,by,by-sa"),
                ("source", "wordpress"),
                ("aspect_ratio", "wide"),
                ("size", "large"),
                ("extension", "jpg"),
                ("page_size", "8"),
                ("filter_dead", "true"),
                ("mature", "false"),
            ],
        );
        match fetch(&url, INDEX_LIMIT)
            .and_then(|bytes| parse_openverse(&bytes, category, &mut photos, &mut seen))
        {
            Ok(()) => {}
            Err(_) => errors += 1,
        }
    }
    ensure!(
        !photos.is_empty() && errors < QUERIES.len(),
        "Openverse 暂未返回可用壁纸"
    );
    Ok(photos)
}

fn metadata<'a>(info: &'a Value, key: &str) -> Option<&'a str> {
    info.get("extmetadata")?.get(key)?.get("value")?.as_str()
}

fn wikimedia_title(page: &Value, info: &Value) -> Option<String> {
    if let Some(title) = metadata(info, "ObjectName")
        .map(|v| strip_html(v, 160))
        .filter(|v| !v.is_empty())
    {
        return Some(title);
    }
    let title = page.get("title")?.as_str()?.strip_prefix("File:")?;
    let title = title
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(title)
        .replace('_', " ");
    Some(clean_text(&title, 160)).filter(|v| !v.is_empty())
}

fn wikimedia_row(page: &Value, category: &str) -> Option<FeedPhoto> {
    let pageid = page.get("pageid")?.as_u64()?;
    let info = page.get("imageinfo")?.as_array()?.first()?;
    if info.get("mime")?.as_str()? != "image/jpeg" {
        return None;
    }
    let width = info.get("width")?.as_u64()?;
    let height = info.get("height")?.as_u64()?;
    if width < 1200 || height < 700 || width.saturating_mul(height) > 160_000_000 {
        return None;
    }
    let mut license = metadata(info, "LicenseShortName").map(|v| strip_html(v, 80))?;
    if license.eq_ignore_ascii_case("public domain") {
        license = "Public Domain".into();
    }
    let legal = license_url(&license)?;
    let row_license = metadata(info, "LicenseUrl")
        .unwrap_or(legal)
        .trim_end_matches('/');
    if row_license != legal.trim_end_matches('/') {
        return None;
    }
    let original_url = without_query(info.get("url")?.as_str()?);
    let thumb = without_query(
        info.get("thumburl")
            .and_then(Value::as_str)
            .unwrap_or(&original_url),
    );
    let size = info.get("size").and_then(Value::as_u64).unwrap_or(u64::MAX);
    let original = if size <= 16 * 1024 * 1024 && width.saturating_mul(height) <= 32_000_000 {
        original_url
    } else {
        thumb.clone()
    };
    let photo = FeedPhoto {
        id: format!("wikimedia-{pageid}"),
        title: wikimedia_title(page, info)?,
        artist: metadata(info, "Artist")
            .map(|v| strip_html(v, 160))
            .unwrap_or_default(),
        license,
        source_url: without_query(info.get("descriptionurl")?.as_str()?),
        license_url: legal.into(),
        provider: "Wikimedia Commons".into(),
        category: category.into(),
        thumbnail: thumb,
        original,
        sha256: String::new(),
        filename: String::new(),
    };
    photo.valid().then_some(photo)
}

fn parse_wikimedia(
    bytes: &[u8],
    category: &str,
    photos: &mut Vec<FeedPhoto>,
    seen: &mut HashSet<String>,
) -> Result<()> {
    let value: Value = serde_json::from_slice(bytes).context("Wikimedia 目录无效")?;
    let Some(pages) = value
        .get("query")
        .and_then(|v| v.get("pages"))
        .and_then(Value::as_array)
    else {
        bail!("Wikimedia 目录没有结果");
    };
    for page in pages {
        if let Some(photo) = wikimedia_row(page, category) {
            if seen.insert(photo.id.clone()) {
                photos.push(photo);
            }
        }
    }
    Ok(())
}

fn wikimedia_catalog(
    fetch: &mut dyn FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<Vec<FeedPhoto>> {
    const QUERIES: &[(&str, &str)] = &[
        ("Featured pictures of landscapes", "风景"),
        ("Featured pictures of plants", "花鸟草木"),
        ("Featured pictures of architecture", "城市建筑"),
        ("Featured still-life photographs", "静物"),
        ("Featured pictures of astronomy", "星空"),
    ];
    let mut photos = Vec::new();
    let mut seen = HashSet::new();
    let mut errors = 0;
    for (category, topic) in QUERIES {
        let url = query_url(
            WIKIMEDIA,
            &[
                ("action", "query"),
                ("generator", "categorymembers"),
                ("gcmtitle", &format!("Category:{category}")),
                ("gcmtype", "file"),
                ("gcmlimit", "8"),
                ("prop", "imageinfo"),
                ("iiprop", "url|size|mime|extmetadata"),
                ("iiurlwidth", "1600"),
                ("format", "json"),
                ("formatversion", "2"),
            ],
        );
        match fetch(&url, INDEX_LIMIT)
            .and_then(|bytes| parse_wikimedia(&bytes, topic, &mut photos, &mut seen))
        {
            Ok(()) => {}
            Err(_) => errors += 1,
        }
    }
    ensure!(
        !photos.is_empty() && errors < QUERIES.len(),
        "Wikimedia Commons 暂未返回可用壁纸"
    );
    Ok(photos)
}

fn nasa_link<'a>(links: &'a [Value], canonical: bool) -> Option<&'a Value> {
    links.iter().find(|link| {
        link.get("render").and_then(Value::as_str) == Some("image")
            && link
                .get("href")
                .and_then(Value::as_str)
                .is_some_and(|href| href.to_ascii_lowercase().ends_with(".jpg"))
            && if canonical {
                link.get("rel").and_then(Value::as_str) == Some("canonical")
            } else {
                matches!(
                    link.get("rel").and_then(Value::as_str),
                    Some("preview" | "alternate")
                )
            }
    })
}

fn nasa_row(item: &Value, category: &str) -> Option<FeedPhoto> {
    let data = item.get("data")?.as_array()?.first()?;
    let nasa_id = data.get("nasa_id")?.as_str()?;
    if nasa_id.is_empty()
        || nasa_id.len() > 64
        || !nasa_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return None;
    }
    let creator = data
        .get("secondary_creator")
        .and_then(Value::as_str)
        .unwrap_or("NASA");
    let description = data
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !creator.contains("NASA")
        || description.to_ascii_lowercase().contains("copyright")
        || description.contains('©')
    {
        return None;
    }
    let links = item.get("links")?.as_array()?;
    let original_link = nasa_link(links, true)?;
    let width = original_link.get("width")?.as_u64()?;
    let height = original_link.get("height")?.as_u64()?;
    let size = original_link
        .get("size")
        .and_then(Value::as_u64)
        .unwrap_or(u64::MAX);
    if width < 900
        || height < 500
        || width.saturating_mul(height) > 32_000_000
        || size > 16 * 1024 * 1024
    {
        return None;
    }
    let thumbnail = nasa_link(links, false)
        .and_then(|link| link.get("href"))
        .and_then(Value::as_str)?;
    let license = "NASA 媒体使用条款";
    let photo = FeedPhoto {
        id: format!("nasa-{nasa_id}"),
        title: clean_text(data.get("title")?.as_str()?, 160),
        artist: clean_text(creator, 160),
        license: license.into(),
        source_url: format!("https://images.nasa.gov/details/{nasa_id}"),
        license_url: license_url(license)?.into(),
        provider: "NASA 图像库".into(),
        category: category.into(),
        thumbnail: thumbnail.into(),
        original: original_link.get("href")?.as_str()?.into(),
        sha256: String::new(),
        filename: String::new(),
    };
    photo.valid().then_some(photo)
}

fn parse_nasa(
    bytes: &[u8],
    category: &str,
    photos: &mut Vec<FeedPhoto>,
    seen: &mut HashSet<String>,
) -> Result<()> {
    let value: Value = serde_json::from_slice(bytes).context("NASA 图库目录无效")?;
    let Some(items) = value
        .get("collection")
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
    else {
        bail!("NASA 图库目录没有结果");
    };
    for item in items {
        if let Some(photo) = nasa_row(item, category) {
            if seen.insert(photo.id.clone()) {
                photos.push(photo);
            }
        }
    }
    Ok(())
}

fn nasa_catalog(fetch: &mut dyn FnMut(&str, usize) -> Result<Vec<u8>>) -> Result<Vec<FeedPhoto>> {
    const QUERIES: &[(&str, &str)] = &[
        ("galaxy nebula", "星空"),
        ("hubble nebula", "星空"),
        ("earth observation landscape", "风景"),
    ];
    let mut photos = Vec::new();
    let mut seen = HashSet::new();
    let mut errors = 0;
    for (query, category) in QUERIES {
        let url = query_url(
            NASA,
            &[("q", query), ("media_type", "image"), ("page_size", "10")],
        );
        match fetch(&url, INDEX_LIMIT)
            .and_then(|bytes| parse_nasa(&bytes, category, &mut photos, &mut seen))
        {
            Ok(()) => {}
            Err(_) => errors += 1,
        }
    }
    ensure!(
        !photos.is_empty() && errors < QUERIES.len(),
        "NASA 图像库暂未返回可用壁纸"
    );
    Ok(photos)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("无效的缓存位置")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.persist(path)?;
    Ok(())
}

fn catalog_paths(cache: &Path) -> [PathBuf; 2] {
    [cache.join("catalog-v2.json"), cache.join("catalog-v1.json")]
}

fn read_catalog(path: &Path) -> Result<Vec<FeedPhoto>> {
    ensure!(
        fs::metadata(path)?.len() <= INDEX_LIMIT as u64,
        "本地图库目录过大"
    );
    let rows: Vec<FeedPhoto> = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        !rows.is_empty() && rows.iter().all(FeedPhoto::valid),
        "本地图库目录无效"
    );
    Ok(rows)
}

fn saved_catalog(cache: &Path) -> Result<Vec<FeedPhoto>> {
    let mut last = None;
    for path in catalog_paths(cache) {
        match read_catalog(&path) {
            Ok(rows) => return Ok(rows),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("没有本地图库目录")))
}

/// Mix sources so the first page is representative even on the first offline launch.
fn combined(rows: Vec<FeedPhoto>) -> Vec<FeedPhoto> {
    let mut buckets: Vec<Vec<FeedPhoto>> = PROVIDERS.iter().map(|_| Vec::new()).collect();
    let mut seen = HashSet::new();
    for row in rows {
        if !row.valid() || !seen.insert(row.id.clone()) {
            continue;
        }
        if let Some(bucket) = PROVIDERS
            .iter()
            .position(|provider| *provider == row.provider())
        {
            buckets[bucket].push(row);
        }
    }
    // KDE and GNOME are reviewed fixed collections. Keep them available even when a
    // cached catalog was written before these collections were added.
    for seed in seeds().0.iter().filter(|s| !s.provider.is_empty()) {
        if seen.insert(seed.id.clone()) {
            if let Some(bucket) = PROVIDERS
                .iter()
                .position(|provider| *provider == seed.provider)
            {
                buckets[bucket].push(seed.photo());
            }
        }
    }
    let mut photos = Vec::new();
    loop {
        let before = photos.len();
        for bucket in &mut buckets {
            if !bucket.is_empty() {
                photos.push(bucket.remove(0));
            }
        }
        if before == photos.len() {
            break;
        }
    }
    photos
}

pub fn local_catalog(cache: &Path) -> Vec<FeedPhoto> {
    combined(saved_catalog(cache).unwrap_or_else(|_| seeds().0.iter().map(Seed::photo).collect()))
}

fn refresh_calyx(fetch: &mut dyn FnMut(&str, usize) -> Result<Vec<u8>>) -> Result<Vec<FeedPhoto>> {
    let index = fetch(INDEX, INDEX_LIMIT)?;
    let mut join = |url: &str| join_catalog(&index, &fetch(url, INDEX_LIMIT)?);
    join(RIGHTS).or_else(|_| join(RIGHTS_GITLAB))
}

fn previous_rows(previous: &[FeedPhoto], provider: &str) -> Vec<FeedPhoto> {
    previous
        .iter()
        .filter(|p| p.provider() == provider)
        .cloned()
        .collect()
}

pub fn refresh_catalog(cache: &Path) -> Result<CatalogRefresh> {
    refresh_with(cache, crate::resources::fetch_https)
}

fn refresh_with(
    cache: &Path,
    mut fetch: impl FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<CatalogRefresh> {
    let previous = saved_catalog(cache).unwrap_or_default();
    let mut photos = Vec::new();
    let mut errors = Vec::new();
    let mut live = false;

    match refresh_calyx(&mut fetch) {
        Ok(rows) if !rows.is_empty() => {
            live = true;
            photos.extend(rows);
        }
        _ => {
            errors.push("CalyxOS".into());
            let cached = previous_rows(&previous, "CalyxOS");
            if cached.is_empty() {
                photos.extend(
                    seeds()
                        .0
                        .iter()
                        .filter(|s| s.provider.is_empty())
                        .map(Seed::photo),
                );
            } else {
                photos.extend(cached);
            }
        }
    }

    for (provider, result) in [
        ("Openverse", openverse_catalog(&mut fetch)),
        ("Wikimedia Commons", wikimedia_catalog(&mut fetch)),
        ("NASA 图像库", nasa_catalog(&mut fetch)),
    ] {
        match result {
            Ok(rows) if !rows.is_empty() => {
                live = true;
                photos.extend(rows);
            }
            _ => {
                errors.push(provider.into());
                photos.extend(previous_rows(&previous, provider));
            }
        }
    }

    photos.extend(
        seeds()
            .0
            .iter()
            .filter(|s| !s.provider.is_empty())
            .map(Seed::photo),
    );
    ensure!(live || !previous.is_empty(), "所有在线壁纸来源暂不可用");
    let photos = combined(photos);
    write_atomic(
        &cache.join("catalog-v2.json"),
        &serde_json::to_vec(&photos)?,
    )?;
    Ok(CatalogRefresh { photos, errors })
}

pub fn thumbnail(entry: &FeedPhoto, cache: &Path) -> Result<PathBuf> {
    media_with(entry, cache, true, crate::resources::fetch_https)
}

pub fn original(entry: &FeedPhoto, cache: &Path) -> Result<PathBuf> {
    media_with(entry, cache, false, crate::resources::fetch_https)
}

fn media_with(
    entry: &FeedPhoto,
    cache: &Path,
    thumbnail: bool,
    mut fetch: impl FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<PathBuf> {
    ensure!(entry.valid(), "无效的图库作品");
    let limit = if thumbnail {
        2 * 1024 * 1024
    } else {
        16 * 1024 * 1024
    };
    if thumbnail && entry.provider() == "GNOME" && entry.thumbnail.is_empty() {
        let path = cache.join(format!("{}-preview.jpg", entry.id));
        let data = gnome_preview(&entry.id).context("缺少作品预览")?;
        if fs::read(&path).ok().as_deref() != Some(data) {
            write_atomic(&path, data)?;
        }
        return Ok(path);
    }
    let kind = if thumbnail {
        "thumbnails"
    } else {
        "wallpapers"
    };
    let url = if thumbnail && !entry.thumbnail.is_empty() {
        entry.thumbnail.clone()
    } else if !entry.original.is_empty() {
        entry.original.clone()
    } else if entry.provider() == "CalyxOS" {
        format!("{BASE}{kind}/{}", entry.filename)
    } else {
        bail!("图库作品缺少图片地址")
    };
    let expected = (!thumbnail && !entry.sha256.is_empty()).then_some(entry.sha256.as_str());
    let stem = format!("{:x}", Sha256::digest(url.as_bytes()));
    let pointer = cache.join(format!("{stem}.sha256"));
    if let Some(hash) = fs::metadata(&pointer)
        .ok()
        .filter(|m| m.len() == 64)
        .and_then(|_| fs::read_to_string(&pointer).ok())
    {
        if hash.bytes().all(|c| c.is_ascii_hexdigit()) && expected.is_none_or(|v| v == hash) {
            for ext in ["jpg", "png", "webp"] {
                let path = cache.join(format!("{hash}.{ext}"));
                if fs::metadata(&path).is_ok_and(|m| m.len() <= limit as u64) {
                    if let Ok(bytes) = fs::read(&path) {
                        if format!("{:x}", Sha256::digest(&bytes)) == hash {
                            return Ok(path);
                        }
                    }
                }
            }
        }
    }
    let bytes = fetch(&url, limit)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= limit,
        "在线壁纸文件大小无效"
    );
    ensure!(
        expected.is_none_or(|v| v == format!("{:x}", Sha256::digest(&bytes))),
        "原图校验失败，请重试"
    );
    let format = image::guess_format(&bytes).context("壁纸图片格式无效")?;
    let ext = match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        image::ImageFormat::WebP => "webp",
        _ => bail!("在线壁纸格式不受支持"),
    };
    let reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
    let (w, h) = reader.into_dimensions()?;
    let max_pixels = if thumbnail { 4_000_000 } else { 32_000_000 };
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= max_pixels,
        "在线壁纸尺寸异常"
    );
    image::load_from_memory_with_format(&bytes, format).context("在线壁纸图像不完整")?;
    // Dynamic open catalogs do not publish content digests. Pin the bytes after
    // their first HTTPS fetch and validate offline reads, independently of the
    // phone's later transfer checksum.
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let path = cache.join(format!("{hash}.{ext}"));
    write_atomic(&path, &bytes)?;
    write_atomic(&pointer, hash.as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    #[ignore = "contacts the public catalogues, rights manifests and image CDNs"]
    fn live_catalogues_and_images() {
        let dir = tempfile::tempdir().unwrap();
        let update = refresh_catalog(dir.path()).unwrap();
        assert!(update.photos.iter().any(|p| p.provider() == "Openverse"));
        assert!(update
            .photos
            .iter()
            .any(|p| p.provider() == "Wikimedia Commons"));
        assert!(update.photos.iter().any(|p| p.provider() == "NASA 图像库"));
        let photo = update.photos.first().unwrap();
        let preview = thumbnail(photo, dir.path()).unwrap();
        let full = original(photo, dir.path()).unwrap();
        let dimensions = image::image_dimensions(full).unwrap();
        assert!(dimensions.0 >= image::image_dimensions(preview).unwrap().0);
        println!(
            "{} licensed works; {} by {}: {}×{}",
            update.photos.len(),
            photo.title,
            photo.artist,
            dimensions.0,
            dimensions.1
        );
    }

    const SOURCE: &str = "https://launchpad.net/ubuntu-wallpapers";

    fn listing(i: u8) -> Value {
        json!({"id":format!("image-{i}"), "description":format!("Lake {i}"),
            "user":{"name":"Photographer"}, "links":{"webUri":SOURCE},
            "urls":{"full":format!("{BASE}wallpapers/lake-{i}.jpg"),
                    "thumb":format!("{BASE}thumbnails/lake-{i}.jpg")}})
    }

    fn rights(i: u8, label: &str) -> Value {
        json!({"name":format!("Lake {i}"), "author":"Photographer", "license":label, "info_url":SOURCE})
    }

    fn parse(rows: Vec<Value>, legal: Vec<Value>) -> Result<Vec<FeedPhoto>> {
        join_catalog(
            &serde_json::to_vec(&rows)?,
            serde_yaml::to_string(&legal)?.as_bytes(),
        )
    }

    #[test]
    fn requires_exact_credits_license_version_and_trusted_image_urls() {
        let mut rows: Vec<_> = (1..=6).map(listing).collect();
        rows[2]["user"]["name"] = json!("Someone else");
        rows[3]["urls"]["full"] = json!("https://untrusted.invalid/lake.jpg");
        rows[4]["urls"]["full"] = json!(format!("{BASE}wallpapers/x%2ff.jpg"));
        rows[4]["urls"]["thumb"] = json!(format!("{BASE}thumbnails/x%2ff.jpg"));
        let mut legal: Vec<_> = (1..=6).map(|i| rights(i, "CC BY-SA 3.0")).collect();
        legal[1]["license"] = json!("CC BY-SA");
        legal.push(rights(6, "Unknown"));
        let photos = parse(rows, legal).unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].id, "image-1");
        assert!(safe_filename("ponta-de-s%C3%A3o.jpg"));
        for filename in [
            "x%252f.jpg",
            "x%00.jpg",
            "x/../pic.jpg",
            "x.png?foo",
            "x%5c.jpg",
        ] {
            assert!(!safe_filename(filename));
        }
    }

    #[test]
    fn dynamic_catalog_rows_are_checked_for_license_host_and_shape() {
        let openverse = json!({
            "id":"01234567-89ab-4cde-8f01-23456789abcd",
            "title":"Mountain light", "creator":"A Photographer", "mature":false,
            "width":2048, "height":1365, "license":"cc0", "license_version":"1.0",
            "license_url":"https://creativecommons.org/publicdomain/zero/1.0/",
            "foreign_landing_url":"https://wordpress.org/photos/photo/example/",
            "url":"https://pd.w.org/2024/01/example-2048x1365.jpg",
            "thumbnail":"https://api.openverse.org/v1/images/01234567-89ab-4cde-8f01-23456789abcd/thumb/"
        });
        let photo = openverse_row(&openverse, "风景").unwrap();
        assert_eq!(photo.provider(), "Openverse");
        assert_eq!(photo.license, "CC0 1.0");
        let mut bad = openverse.clone();
        bad["license_url"] = json!("https://example.invalid/not-a-license");
        assert!(openverse_row(&bad, "风景").is_none());
        bad = openverse.clone();
        bad["thumbnail"] = json!("https://evil.invalid/thumb.jpg");
        assert!(openverse_row(&bad, "风景").is_none());

        let wiki = json!({"pageid":42,"title":"File:Example landscape.jpg","imageinfo":[{
        "mime":"image/jpeg","width":4000,"height":2600,"size":4*1024*1024,
        "url":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Example_landscape.jpg?utm_source=x",
        "thumburl":"https://thumb.wikimedia.org/wikipedia/commons/thumb/a/ab/Example_landscape.jpg/1600px-Example_landscape.jpg?utm_source=x",
        "descriptionurl":"https://commons.wikimedia.org/wiki/File:Example_landscape.jpg",
        "extmetadata":{
            "ObjectName":{"value":"Example landscape"},
            "Artist":{"value":"<a href=\"//commons.wikimedia.org/wiki/User:A\">A Photographer</a>"},
            "LicenseShortName":{"value":"CC BY-SA 4.0"},
            "LicenseUrl":{"value":"https://creativecommons.org/licenses/by-sa/4.0"}
        }}]});
        let photo = wikimedia_row(&wiki, "风景").unwrap();
        assert_eq!(photo.artist, "A Photographer");
        assert!(!photo.original.contains("utm_source"));
        let mut bad = wiki.clone();
        bad["imageinfo"][0]["extmetadata"]["LicenseShortName"] = json!({"value":"CC BY-NC 4.0"});
        assert!(wikimedia_row(&bad, "风景").is_none());

        let nasa = json!({"data":[{"nasa_id":"PIA12345","title":"Nebula","secondary_creator":"NASA/JPL","description":"A nebula"}],
        "links":[
            {"href":"https://images-assets.nasa.gov/image/PIA12345/PIA12345~orig.jpg","rel":"canonical","render":"image","width":2000,"height":1200,"size":500000},
            {"href":"https://images-assets.nasa.gov/image/PIA12345/PIA12345~thumb.jpg","rel":"preview","render":"image","width":640,"height":384,"size":50000}
        ]});
        let photo = nasa_row(&nasa, "星空").unwrap();
        assert_eq!(photo.provider(), "NASA 图像库");
        let mut bad = nasa.clone();
        bad["data"][0]["secondary_creator"] = json!("External copyright holder");
        assert!(nasa_row(&bad, "星空").is_none());
    }

    #[test]
    fn offline_catalog_is_complete_and_refresh_errors_preserve_previous_rows() {
        let dir = tempfile::tempdir().unwrap();
        let all = local_catalog(dir.path());
        assert!(all.len() >= 190);
        assert_eq!(
            all.iter()
                .take(3)
                .map(FeedPhoto::provider)
                .collect::<Vec<_>>(),
            PROVIDERS[..3]
        );
        assert_eq!(
            all.iter().map(|p| &p.id).collect::<HashSet<_>>().len(),
            all.len()
        );
        for p in all {
            assert!(CATEGORIES.contains(&p.category()));
            if p.provider() == "GNOME" {
                assert!(thumbnail(&p, dir.path()).unwrap().is_file());
            }
        }
        let refreshed = refresh_with(dir.path(), |url, _| {
            if url == INDEX {
                Ok(serde_json::to_vec(&[listing(1)])?)
            } else if url == RIGHTS {
                bail!("unavailable")
            } else if url == RIGHTS_GITLAB {
                Ok(serde_yaml::to_string(&[rights(1, "CC BY-SA 3.0")])?.into_bytes())
            } else {
                bail!("offline")
            }
        })
        .unwrap();
        assert_eq!(
            refreshed
                .photos
                .iter()
                .filter(|p| p.provider() == "CalyxOS")
                .count(),
            1
        );
        assert!(refreshed.errors.iter().any(|e| e == "Openverse"));
        assert!(refresh_with(dir.path(), |_, _| bail!("offline")).is_ok());
        assert_eq!(local_catalog(dir.path())[0].title, "Lake 1");
    }

    #[test]
    fn cached_media_is_checked_and_a_damaged_copy_can_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let photo = parse(vec![listing(1)], vec![rights(1, "CC BY-SA 3.0")])
            .unwrap()
            .remove(0);
        let mut jpeg = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 3)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let fetch = |_: &str, _: usize| Ok(jpeg.get_ref().clone());
        let path = media_with(&photo, dir.path(), true, fetch).unwrap();
        media_with(&photo, dir.path(), true, |_, _| panic!("offline hit")).unwrap();
        fs::write(&path, b"corrupt").unwrap();
        assert!(media_with(&photo, dir.path(), true, |_, _| Ok(b"html".to_vec())).is_err());
        assert_eq!(media_with(&photo, dir.path(), true, fetch).unwrap(), path);
        assert_eq!(fs::read(path).unwrap(), *jpeg.get_ref());
    }
}
