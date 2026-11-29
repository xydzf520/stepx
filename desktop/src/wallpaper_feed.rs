//! CalyxOS publishes its mobile-sized images and authors as JSON, and per-work rights as YAML.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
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
const INDEX_LIMIT: usize = 1024 * 1024;
const PAGE_SIZE: usize = 8;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FeedPhoto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub license: String,
    pub source_url: String,
    pub license_url: String,
    filename: String,
}

#[derive(Clone, Debug)]
pub struct FeedPage {
    pub photos: Vec<FeedPhoto>,
    pub has_more: bool,
    /// The listing was read from disk. A manual refresh sets this when both sources could not be updated.
    pub cached: bool,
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
    crate::wallpapers::cache_root().join("calyxos")
}

fn license_url(label: &str) -> Option<&'static str> {
    Some(match label {
        "CC BY-SA 4.0" => "https://creativecommons.org/licenses/by-sa/4.0/",
        "CC BY-SA 3.0" => "https://creativecommons.org/licenses/by-sa/3.0/",
        "CC BY 4.0" => "https://creativecommons.org/licenses/by/4.0/",
        "CC BY 3.0" => "https://creativecommons.org/licenses/by/3.0/",
        "CC0 1.0" => "https://creativecommons.org/publicdomain/zero/1.0/",
        "Public Domain" => "https://creativecommons.org/publicdomain/mark/1.0/",
        _ => return None,
    })
}

fn good_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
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
    fn valid(&self) -> bool {
        good_text(&self.id, 80)
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && good_text(&self.title, 512)
            && good_text(&self.artist, 256)
            && good_text(&self.source_url, 2048)
            && (self.source_url == "https://launchpad.net/ubuntu-wallpapers"
                || self
                    .source_url
                    .starts_with("https://commons.wikimedia.org/wiki/File:"))
            && license_url(&self.license) == Some(self.license_url.as_str())
            && safe_filename(&self.filename)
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
            filename: filename.into(),
        };
        if photo.valid() && seen.insert(photo.id.clone()) {
            photos.push(photo);
        }
    }
    ensure!(!photos.is_empty(), "在线图库中没有可核实授权的壁纸");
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

pub fn cached_page(page: u32, cache: &Path) -> Result<FeedPage> {
    paginate(page, read_catalog(&cache.join("catalog-v1.json"))?, true)
}

pub fn refresh_page(page: u32, cache: &Path) -> Result<FeedPage> {
    refresh_with(page, cache, crate::resources::fetch_https)
}

fn refresh_with(
    page: u32,
    cache: &Path,
    mut fetch: impl FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<FeedPage> {
    ensure!(page > 0, "图库页码应从 1 开始");
    let mut refresh = || -> Result<FeedPage> {
        let index = fetch(INDEX, INDEX_LIMIT)?;
        let mut join = |url: &str| join_catalog(&index, &fetch(url, INDEX_LIMIT)?);
        let photos = join(RIGHTS).or_else(|_| join(RIGHTS_GITLAB))?;
        write_atomic(
            &cache.join("catalog-v1.json"),
            &serde_json::to_vec(&photos)?,
        )?;
        paginate(page, photos, false)
    };
    refresh().or_else(|error| {
        cached_page(page, cache).map_err(|_| error.context("无法更新在线壁纸图库"))
    })
}

fn paginate(page: u32, photos: Vec<FeedPhoto>, cached: bool) -> Result<FeedPage> {
    ensure!(page > 0, "图库页码应从 1 开始");
    let start = (page as usize - 1).saturating_mul(PAGE_SIZE);
    let has_more = start.saturating_add(PAGE_SIZE) < photos.len();
    Ok(FeedPage {
        photos: photos.into_iter().skip(start).take(PAGE_SIZE).collect(),
        has_more,
        cached,
    })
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
    let kind = if thumbnail {
        "thumbnails"
    } else {
        "wallpapers"
    };
    let limit = if thumbnail {
        1024 * 1024
    } else {
        16 * 1024 * 1024
    };
    let url = format!("{BASE}{kind}/{}", entry.filename);
    let stem = format!("{:x}", Sha256::digest(url.as_bytes()));
    let ext = if entry.filename.ends_with(".png") {
        "png"
    } else {
        "jpg"
    };
    let pointer = cache.join(format!("{stem}.sha256"));
    if let Some(hash) = fs::metadata(&pointer)
        .ok()
        .filter(|m| m.len() == 64)
        .and_then(|_| fs::read_to_string(&pointer).ok())
    {
        if hash.bytes().all(|c| c.is_ascii_hexdigit()) {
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
    let bytes = fetch(&url, limit)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= limit,
        "在线壁纸文件大小无效"
    );
    let format = image::guess_format(&bytes).context("壁纸图片格式无效")?;
    if !matches!(
        (ext, format),
        ("jpg", image::ImageFormat::Jpeg) | ("png", image::ImageFormat::Png)
    ) {
        bail!("在线壁纸格式与来源记录不符");
    }
    let reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
    let (w, h) = reader.into_dimensions()?;
    let max_pixels = if thumbnail { 2_000_000 } else { 20_000_000 };
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= max_pixels,
        "在线壁纸尺寸异常"
    );
    image::load_from_memory_with_format(&bytes, format).context("在线壁纸图像不完整")?;
    // The upstream provides no content digest. Pin the bytes after their first HTTPS fetch
    // and validate offline reads, independently of the phone's later transfer checksum.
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
    #[ignore = "contacts the public CalyxOS catalogue, rights manifest and image CDN"]
    fn live_calyxos_catalogue_and_images() {
        let dir = tempfile::tempdir().unwrap();
        let first = refresh_page(1, dir.path()).unwrap();
        assert!(!first.cached);
        let photo = first.photos.first().unwrap();
        let preview = thumbnail(photo, dir.path()).unwrap();
        let full = original(photo, dir.path()).unwrap();
        let dimensions = image::image_dimensions(full).unwrap();
        assert!(dimensions.0 >= image::image_dimensions(preview).unwrap().0);
        let count = read_catalog(&dir.path().join("catalog-v1.json"))
            .unwrap()
            .len();
        println!(
            "{count} licensed works; {} by {}: {}×{}",
            photo.title, photo.artist, dimensions.0, dimensions.1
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
    fn refreshes_any_page_preserves_snapshot_on_failure_and_pages_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let listing: Vec<_> = (1..=9).map(listing).collect();
        let legal: Vec<_> = (1..=9).map(|i| rights(i, "CC BY-SA 3.0")).collect();
        let first = refresh_with(1, dir.path(), |url, _| {
            if url == INDEX {
                Ok(serde_json::to_vec(&listing)?)
            } else {
                Ok(serde_yaml::to_string(&legal)?.into_bytes())
            }
        })
        .unwrap();
        assert_eq!(first.photos.len(), PAGE_SIZE);
        assert!(first.has_more && !first.cached);
        let second = cached_page(2, dir.path()).unwrap();
        assert_eq!(second.photos[0].title, "Lake 9");
        assert!(!second.has_more);
        let fallback = refresh_with(1, dir.path(), |_, _| Ok(b"[]".to_vec())).unwrap();
        assert!(fallback.cached && fallback.has_more);
        let fresh = refresh_with(2, dir.path(), |url, _| {
            if url == INDEX {
                Ok(serde_json::to_vec(&listing[8..])?)
            } else if url == RIGHTS {
                bail!("GitHub unavailable")
            } else {
                assert_eq!(url, RIGHTS_GITLAB);
                Ok(serde_yaml::to_string(&legal)?.into_bytes())
            }
        })
        .unwrap();
        assert!(!fresh.cached && !fresh.has_more);
        assert!(fresh.photos.is_empty());
        assert_eq!(cached_page(1, dir.path()).unwrap().photos[0].id, "image-9");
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
