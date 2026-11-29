//! Phone wallpaper catalog, original time-of-day scenes, and companion apply path.
//!
//! Static images are written through the companion wallpaper provider when that
//! build is installed. Otherwise the phone's crop-and-set screen asks for
//! confirmation. The live scene is an original sky, not a copy of any vendor
//! super-wallpaper artwork. StepOS depth, always-on display, and lock-screen
//! linkage stay on the system wallpaper page: Android does not expose those
//! as third-party live-wallpaper capabilities.

use crate::{adb::Adb, device::Device};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use serde_json::Value;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const INCOMING_PNG: &str = "/sdcard/Pictures/StepX/wallpaper-incoming.png";
pub const INCOMING_JPG: &str = "/sdcard/Pictures/StepX/wallpaper-incoming.jpg";
const PROVIDER: &str = "content://com.stepx.companion.app.wallpaper";
const LIVE_COMPONENT: &str =
    "com.stepx.companion.app/com.stepx.companion.app.StepXLiveWallpaper";
const APPLY_WIDTH: u32 = 1080;
const APPLY_HEIGHT: u32 = 2400;
const PREVIEW_WIDTH: u32 = 270;
const PREVIEW_HEIGHT: u32 = 600;

static PREVIEW_STARTED: AtomicBool = AtomicBool::new(false);
static PREVIEW_REVISION: AtomicU64 = AtomicU64::new(0);
static PREVIEW_ERROR: Mutex<String> = Mutex::new(String::new());
const MAX_REMOTE_BYTES: usize = 8 * 1024 * 1024;

/// Keep these stops identical to `StepXLiveWallpaper` on the phone.
const KEYFRAMES: &[(u16, [u8; 3], [u8; 3])] = &[
    (0, [14, 19, 32], [26, 36, 56]),
    (300, [48, 42, 72], [92, 64, 78]),
    (390, [242, 180, 140], [246, 215, 176]),
    (540, [126, 182, 232], [215, 236, 250]),
    (960, [126, 182, 232], [215, 236, 250]),
    (1080, [224, 122, 76], [243, 195, 160]),
    (1200, [14, 19, 32], [26, 36, 56]),
    (1440, [14, 19, 32], [26, 36, 56]),
];
const SUN: [u8; 3] = [255, 244, 210];
const MOON: [u8; 3] = [231, 225, 209];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePhase {
    Dawn,
    Day,
    Dusk,
    Night,
    Now,
}

impl ScenePhase {
    pub fn minute(self) -> u16 {
        match self {
            Self::Dawn => 390,
            Self::Day => 720,
            Self::Dusk => 1110,
            Self::Night => 1320,
            Self::Now => local_minute(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperKind {
    Procedural(ScenePhase),
    Remote(&'static str),
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallpaperItem {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub license: &'static str,
    pub section: &'static str,
    pub kind: WallpaperKind,
}

pub fn catalog() -> &'static [WallpaperItem] {
    &[
        WallpaperItem {
            id: "dawn",
            title: "晨曦",
            detail: "固定清晨画面，由电脑生成",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Procedural(ScenePhase::Dawn),
        },
        WallpaperItem {
            id: "day",
            title: "白昼",
            detail: "固定正午画面，由电脑生成",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Procedural(ScenePhase::Day),
        },
        WallpaperItem {
            id: "dusk",
            title: "黄昏",
            detail: "固定傍晚画面，由电脑生成",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Procedural(ScenePhase::Dusk),
        },
        WallpaperItem {
            id: "night",
            title: "深夜",
            detail: "固定夜间画面，由电脑生成",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Procedural(ScenePhase::Night),
        },
        WallpaperItem {
            id: "now",
            title: "当前时辰",
            detail: "按这台电脑的本地时间生成一帧",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Procedural(ScenePhase::Now),
        },
        WallpaperItem {
            id: "live",
            title: "动态时辰",
            detail: "手机每分钟重绘天空，确认后用于桌面",
            license: "原创",
            section: "时辰",
            kind: WallpaperKind::Live,
        },
        WallpaperItem {
            id: "cc0-1",
            title: "公共影像 1",
            detail: "Unsplash · nodiscc/cc0-wallpapers",
            license: "CC0",
            section: "公共领域",
            kind: WallpaperKind::Remote(
                "https://raw.githubusercontent.com/nodiscc/cc0-wallpapers/master/unsplash1.jpg",
            ),
        },
        WallpaperItem {
            id: "cc0-7",
            title: "公共影像 7",
            detail: "Unsplash · nodiscc/cc0-wallpapers",
            license: "CC0",
            section: "公共领域",
            kind: WallpaperKind::Remote(
                "https://raw.githubusercontent.com/nodiscc/cc0-wallpapers/master/unsplash7.jpg",
            ),
        },
        WallpaperItem {
            id: "cc0-10",
            title: "公共影像 10",
            detail: "Unsplash · nodiscc/cc0-wallpapers",
            license: "CC0",
            section: "公共领域",
            kind: WallpaperKind::Remote(
                "https://raw.githubusercontent.com/nodiscc/cc0-wallpapers/master/unsplash10.jpg",
            ),
        },
        WallpaperItem {
            id: "cc0-11",
            title: "公共影像 11",
            detail: "Unsplash · nodiscc/cc0-wallpapers",
            license: "CC0",
            section: "公共领域",
            kind: WallpaperKind::Remote(
                "https://raw.githubusercontent.com/nodiscc/cc0-wallpapers/master/unsplash11.jpg",
            ),
        },
    ]
}

pub fn item(id: &str) -> Option<&'static WallpaperItem> {
    catalog().iter().find(|item| item.id == id)
}

pub fn target_name(which: u8) -> Option<&'static str> {
    match which {
        1 => Some("桌面"),
        2 => Some("锁屏"),
        3 => Some("桌面与锁屏"),
        _ => None,
    }
}

pub fn preview_revision() -> u64 {
    PREVIEW_REVISION.load(Ordering::Relaxed)
}

pub fn preview_error() -> String {
    PREVIEW_ERROR.lock().map(|v| v.clone()).unwrap_or_default()
}

/// Phone-shaped preview, 9:16. Procedural scenes are drawn locally; CC0 images download once.
pub fn cached_preview(id: &str) -> Option<PathBuf> {
    let path = preview_path(id)?;
    path.is_file().then_some(path)
}

pub fn start_previews() {
    if cfg!(test) || PREVIEW_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        for entry in catalog() {
            if let Err(error) = write_preview(entry) {
                if let Ok(mut slot) = PREVIEW_ERROR.lock() {
                    *slot = brief_error(&error);
                }
            }
            PREVIEW_REVISION.fetch_add(1, Ordering::Relaxed);
        }
    });
}

pub fn preview_stops(id: &str) -> ([u8; 3], [u8; 3]) {
    match item(id).map(|entry| entry.kind) {
        Some(WallpaperKind::Procedural(phase)) => sky_stops(phase.minute()),
        Some(WallpaperKind::Live) => sky_stops(local_minute()),
        _ => ([120, 120, 128], [232, 232, 236]),
    }
}

pub fn render_scene(phase: ScenePhase, width: u32, height: u32) -> Result<Vec<u8>> {
    ensure!((16..=1440).contains(&width) && (16..=3200).contains(&height), "壁纸尺寸超出范围");
    let minute = phase.minute();
    let (top, bottom) = sky_stops(minute);
    let (orb_x, orb_y, sun) = orb_position(minute, width, height);
    let orb = if sun { SUN } else { MOON };
    let radius = (width.min(height) / 9).max(2);
    let radius2 = (radius as i64) * (radius as i64);
    let mut image = image::RgbImage::new(width, height);
    for y in 0..height {
        let blend = y as f32 / (height.saturating_sub(1).max(1) as f32);
        let row = mix(top, bottom, blend);
        let y_i = y as i64;
        for x in 0..width {
            let dx = x as i64 - orb_x as i64;
            let dy = y_i - orb_y as i64;
            let pixel = if dx * dx + dy * dy <= radius2 { orb } else { row };
            image.put_pixel(x, y, image::Rgb(pixel));
        }
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .context("无法编码壁纸")?;
    ensure!(image_kind(&bytes) == Some("png"), "生成的壁纸不是 PNG");
    Ok(bytes)
}

pub fn image_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some("jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

pub fn apply(adb: &Adb, device: &Device, id: &str, which: u8) -> Result<String> {
    let entry = item(id).context("没有这项壁纸")?;
    let target = target_name(which).context("壁纸目标无效")?;
    match entry.kind {
        WallpaperKind::Live => bail!("动态壁纸需要在手机上确认，请使用启用动态"),
        WallpaperKind::Procedural(phase) => {
            let bytes = render_scene(phase, APPLY_WIDTH, APPLY_HEIGHT)?;
            push_and_set(adb, device, &bytes, which, target, entry.title)
        }
        WallpaperKind::Remote(url) => {
            let bytes = download_remote(url)?;
            push_and_set(adb, device, &bytes, which, target, entry.title)
        }
    }
}

pub fn enable_live(adb: &Adb, device: &Device) -> Result<String> {
    adb.shell(
        &device.transport,
        &[
            "am",
            "start",
            "-a",
            "android.service.wallpaper.CHANGE_LIVE_WALLPAPER",
            "--ecn",
            "android.service.wallpaper.extra.LIVE_WALLPAPER_COMPONENT",
            LIVE_COMPONENT,
        ],
    )
    .context("无法打开动态壁纸确认。请先更新 StepX伴侣，再在手机上确认。")?;
    Ok("已在手机打开动态壁纸确认。确认后桌面随本地时间变化；锁屏景深请在系统壁纸里设置。".into())
}

pub fn open_system_settings(adb: &Adb, device: &Device) -> Result<String> {
    match crate::native_mcp::try_call(
        adb,
        device,
        "settings_open_step_os_settings_activity_step_os_wallpaper_type_settings_activity",
        serde_json::json!({}),
    ) {
        Ok(Some(_)) => return Ok("已打开 StepOS 壁纸设置".into()),
        Ok(None) | Err(_) => {}
    }
    adb.shell(
        &device.transport,
        &["am", "start", "-a", "android.intent.action.SET_WALLPAPER"],
    )
    .context("无法打开壁纸设置")?;
    Ok("当前手机没有返回 StepOS 壁纸入口，已打开系统壁纸选择".into())
}

fn push_and_set(
    adb: &Adb,
    device: &Device,
    bytes: &[u8],
    which: u8,
    target: &str,
    title: &str,
) -> Result<String> {
    let kind = image_kind(bytes).context("壁纸文件不是 PNG、JPEG 或 WebP")?;
    ensure!(bytes.len() <= MAX_REMOTE_BYTES, "壁纸文件超过 8 MB");
    let remote = match kind {
        "jpeg" => INCOMING_JPG,
        _ => INCOMING_PNG,
    };
    let mut file = tempfile::NamedTempFile::new().context("无法准备壁纸文件")?;
    std::io::Write::write_all(&mut file, bytes).context("无法写入壁纸文件")?;
    adb.shell(&device.transport, &["mkdir", "-p", "/sdcard/Pictures/StepX"])
        .context("无法在手机上准备壁纸目录")?;
    adb.transfer(&device.transport, "push", file.path(), Path::new(remote))
        .context("无法把壁纸传到手机")?;
    match provider_set(adb, device, which, remote) {
        Ok(()) => Ok(format!("已将「{title}」设为{target}")),
        Err(error) => {
            open_crop(adb, device, remote)?;
            Ok(format!(
                "伴侣还不能直接写入壁纸（{}）。已在手机打开裁剪确认。",
                brief_error(&error)
            ))
        }
    }
}

fn provider_set(adb: &Adb, device: &Device, which: u8, remote: &str) -> Result<()> {
    let which_extra = format!("which:i:{which}");
    let path_extra = format!("path:s:{remote}");
    let output = adb.shell(
        &device.transport,
        &[
            "content",
            "call",
            "--user",
            "0",
            "--uri",
            PROVIDER,
            "--method",
            "set",
            "--extra",
            &which_extra,
            "--extra",
            &path_extra,
        ],
    )?;
    let value = parse_provider(&output)?;
    ensure!(value["ok"] == true, "{}", value["error"].as_str().unwrap_or("壁纸服务没有完成设置"));
    Ok(())
}

fn open_crop(adb: &Adb, device: &Device, remote: &str) -> Result<()> {
    let uri = format!("file://{remote}");
    let mime = if remote.ends_with(".jpg") { "image/jpeg" } else { "image/png" };
    adb.shell(
        &device.transport,
        &[
            "am",
            "start",
            "-a",
            "android.service.wallpaper.CROP_AND_SET_WALLPAPER",
            "-d",
            &uri,
            "-t",
            mime,
        ],
    )
    .context("无法在手机上打开壁纸裁剪")?;
    Ok(())
}

fn parse_provider(output: &str) -> Result<Value> {
    let raw = output
        .split("result=")
        .nth(1)
        .context("手机没有返回壁纸服务响应，请更新 StepX伴侣")?
        .split(|c: char| !c.is_ascii_alphanumeric() && !"+/=".contains(c))
        .next()
        .unwrap_or("");
    ensure!(!raw.is_empty(), "壁纸服务响应为空");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .context("壁纸服务响应无法解析")?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn download_remote(url: &str) -> Result<Vec<u8>> {
    ensure!(
        catalog().iter().any(|entry| matches!(entry.kind, WallpaperKind::Remote(item) if item == url)),
        "壁纸地址不在目录中"
    );
    let mut command = std::process::Command::new("curl");
    crate::resources::quiet_command(&mut command);
    command.args([
        "-fsSL",
        "--connect-timeout",
        "8",
        "--max-time",
        "25",
        "--max-filesize",
        "8388608",
        url,
    ]);
    let output = crate::adb::run_process(command, None, Duration::from_secs(30))
        .with_context(|| format!("无法下载壁纸：{url}"))?;
    if !output.status.success() {
        bail!("壁纸下载失败");
    }
    ensure!(output.stdout.len() <= MAX_REMOTE_BYTES, "壁纸文件超过 8 MB");
    ensure!(image_kind(&output.stdout).is_some(), "下载内容不是图片");
    Ok(output.stdout)
}

fn sky_stops(minute: u16) -> ([u8; 3], [u8; 3]) {
    let minute = minute.min(1440);
    let index = KEYFRAMES
        .iter()
        .position(|frame| frame.0 >= minute)
        .unwrap_or(KEYFRAMES.len() - 1);
    if index == 0 || KEYFRAMES[index].0 == minute {
        return (KEYFRAMES[index].1, KEYFRAMES[index].2);
    }
    let (start, top_a, bottom_a) = KEYFRAMES[index - 1];
    let (end, top_b, bottom_b) = KEYFRAMES[index];
    let span = (end - start).max(1) as f32;
    let blend = (minute - start) as f32 / span;
    (mix(top_a, top_b, blend), mix(bottom_a, bottom_b, blend))
}

fn orb_position(minute: u16, width: u32, height: u32) -> (i32, i32, bool) {
    let x = (width as f32 * (0.16 + 0.68 * (minute as f32 / 1440.0))) as i32;
    let sun = (360..1080).contains(&minute);
    let y = if sun {
        let progress = ((minute as f32 - 360.0) / 720.0).clamp(0.0, 1.0);
        let arc = (progress * std::f32::consts::PI).sin();
        (height as f32 * (0.72 - arc * 0.46)) as i32
    } else {
        (height as f32 * 0.22) as i32
    };
    (x, y, sun)
}

fn mix(from: [u8; 3], to: [u8; 3], blend: f32) -> [u8; 3] {
    let blend = blend.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * blend).round() as u8;
    [channel(from[0], to[0]), channel(from[1], to[1]), channel(from[2], to[2])]
}

fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join(".cache")
        });
    base.join("stepx-companion").join("wallpapers")
}

fn preview_path(id: &str) -> Option<PathBuf> {
    let entry = item(id)?;
    let name = match entry.kind {
        WallpaperKind::Procedural(ScenePhase::Now) | WallpaperKind::Live => {
            format!("{id}-{}.png", local_minute())
        }
        WallpaperKind::Procedural(_) => format!("{id}.png"),
        WallpaperKind::Remote(_) => format!("{id}.jpg"),
    };
    Some(cache_dir().join(name))
}

fn write_preview(entry: &WallpaperItem) -> Result<PathBuf> {
    let path = preview_path(entry.id).context("没有这项壁纸")?;
    if path.is_file() {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("无法创建壁纸预览目录")?;
    }
    let bytes = match entry.kind {
        WallpaperKind::Procedural(phase) => render_scene(phase, PREVIEW_WIDTH, PREVIEW_HEIGHT)?,
        WallpaperKind::Live => render_scene(ScenePhase::Now, PREVIEW_WIDTH, PREVIEW_HEIGHT)?,
        WallpaperKind::Remote(url) => download_remote(url)?,
    };
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
        .context("无法写入壁纸预览")?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.persist(&path).context("无法保存壁纸预览")?;
    Ok(path)
}

fn local_minute() -> u16 {
    let now = chrono::Local::now();
    now.format("%H").to_string().parse::<u16>().unwrap_or(12) * 60
        + now.format("%M").to_string().parse::<u16>().unwrap_or(0)
}

fn brief_error(error: &anyhow::Error) -> String {
    let text = error.to_string().replace('\n', " ");
    text.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_keeps_licenses_and_known_sources() {
        let items = catalog();
        assert!(items.iter().any(|item| item.id == "now"));
        assert!(items.iter().any(|item| item.kind == WallpaperKind::Live));
        for entry in items {
            match entry.kind {
                WallpaperKind::Remote(url) => {
                    assert_eq!(entry.license, "CC0");
                    assert!(url.starts_with(
                        "https://raw.githubusercontent.com/nodiscc/cc0-wallpapers/master/"
                    ));
                }
                WallpaperKind::Procedural(_) | WallpaperKind::Live => {
                    assert_eq!(entry.license, "原创");
                }
            }
            assert!(item(entry.id).is_some());
        }
        assert!(item("../etc/passwd").is_none());
        assert!(item("").is_none());
    }

    #[test]
    fn targets_are_only_home_lock_or_both() {
        assert_eq!(target_name(1), Some("桌面"));
        assert_eq!(target_name(2), Some("锁屏"));
        assert_eq!(target_name(3), Some("桌面与锁屏"));
        assert_eq!(target_name(0), None);
        assert_eq!(target_name(4), None);
    }

    #[test]
    fn fixed_scenes_do_not_follow_the_clock() {
        assert_eq!(ScenePhase::Dawn.minute(), 390);
        assert_eq!(ScenePhase::Day.minute(), 720);
        assert_eq!(ScenePhase::Dusk.minute(), 1110);
        assert_eq!(ScenePhase::Night.minute(), 1320);
        assert!((0..1440).contains(&ScenePhase::Now.minute()));
    }

    #[test]
    fn day_sky_is_lighter_than_night() {
        let night = render_scene(ScenePhase::Night, 48, 64).unwrap();
        let day = render_scene(ScenePhase::Day, 48, 64).unwrap();
        assert_eq!(image_kind(&night), Some("png"));
        let night_px = image::load_from_memory(&night).unwrap().to_rgb8();
        let day_px = image::load_from_memory(&day).unwrap().to_rgb8();
        let luma = |image: &image::RgbImage| {
            let pixel = image.get_pixel(2, 2);
            pixel[0] as u16 + pixel[1] as u16 + pixel[2] as u16
        };
        assert!(luma(&day_px) > luma(&night_px) + 40);
    }

    #[test]
    fn remote_download_rejects_urls_outside_the_catalog() {
        let error = download_remote("https://example.com/wallpaper.jpg").unwrap_err();
        assert!(error.to_string().contains("不在目录中"));
    }

    #[test]
    fn procedural_preview_is_a_phone_shaped_png() {
        let entry = item("dawn").unwrap();
        let path = write_preview(entry).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let image = image::load_from_memory(&bytes).unwrap();
        assert_eq!(image_kind(&bytes), Some("png"));
        assert_eq!((image.width(), image.height()), (PREVIEW_WIDTH, PREVIEW_HEIGHT));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn image_kind_recognizes_png_and_jpeg() {
        assert_eq!(image_kind(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(image_kind(&[0xFF, 0xD8, 0xFF, 0x00]), Some("jpeg"));
        assert_eq!(image_kind(b"not-an-image"), None);
    }
}
