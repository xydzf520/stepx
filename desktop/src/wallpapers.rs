//! Open the wallpaper preview on the selected phone. The Android UI owns every apply action.
use crate::adb::{checked_text, Adb};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const PACKAGE: &str = "com.stepx.companion.app";
const ACTIVITY: &str = "com.stepx.companion.app/.WallpaperActivity";
const IMPORT_URI: &str = "content://com.stepx.companion.app.wallpaper.imports";
const APK: &[u8] = include_bytes!("../assets/stepx-companion.apk");
pub const MAX_PHOTO_BYTES: u64 = 64 * 1024 * 1024;

pub struct Entry {
    pub id: &'static str,
    pub title: &'static str,
    pub author: &'static str,
    pub width: u32,
    pub height: u32,
    pub thumbnail: &'static [u8],
    filename: &'static str,
    bytes: usize,
    digest: &'static str,
}

macro_rules! photo {
    ($id:literal, $title:literal, $author:literal, $file:literal, $w:literal, $h:literal, $size:literal, $sha:literal) => {
        Entry {
            id: $id,
            title: $title,
            author: $author,
            filename: $file,
            width: $w,
            height: $h,
            bytes: $size,
            digest: $sha,
            thumbnail: include_bytes!(concat!("../assets/wallpapers/", $id, ".jpg")),
        }
    };
}

pub const CATALOG: &[Entry] = &[
    photo!(
        "ashim",
        "岩谷天光",
        "Ashim D’Silva",
        "Ashim%20DSilva.jpg",
        3072,
        2048,
        1221365,
        "bf2fdee8ddab837f0d978801d451ebf5e6f9d82461af0ece37a28051d4a406c0"
    ),
    photo!(
        "canazei",
        "卡纳泽伊山脊",
        "Benjamin Voros",
        "Canazei%20Granite%20Ridges.jpg",
        5472,
        3648,
        5239119,
        "0eff9cd7fe92aabb8937644ca154436ba926310808dd99a2902cdde335b0868c"
    ),
    photo!(
        "mr-lee",
        "墨色纸灯",
        "mr.lee 李",
        "Mr.%20Lee.jpg",
        4476,
        2984,
        3569965,
        "6796ce736bcb92e18ede68efaa743412e1208018c1823ba8b6309c34167260df"
    ),
    photo!(
        "spacex",
        "轨道上的飞船",
        "SpaceX",
        "Photo%20by%20SpaceX.jpg",
        3000,
        1688,
        804013,
        "a1396b571f858fbb61c51a1c885a5b89f2b844708581541dd2c7ceeb0750478c"
    ),
    photo!(
        "pier",
        "栈桥落日",
        "Paul Carmona",
        "Sunset%20by%20the%20Pier.jpg",
        5470,
        3646,
        1244157,
        "b13f5a16af1cecb399a1c533b00a4fc935a3e8ce80b2b34ed435eadb3f1b9481"
    ),
];

pub(crate) fn cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return dir.join("stepx-companion/wallpapers");
    }
    if cfg!(windows) {
        return crate::resources::user_state().join("cache/wallpapers");
    }
    let home = crate::resources::user_home()
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else {
        home.join(".cache")
    };
    base.join("stepx-companion/wallpapers")
}

/// Get the original behind a bundled thumbnail. Call on a worker, even for cache hits.
pub fn catalog_original(id: &str) -> Result<PathBuf> {
    let entry = CATALOG
        .iter()
        .find(|entry| entry.id == id)
        .context("未找到精选壁纸")?;
    let dir = cache_root().join("featured");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.jpg", entry.digest));
    if fs::metadata(&path).is_ok_and(|meta| meta.len() == entry.bytes as u64)
        && crate::device::sha256_file(&path).is_ok_and(|digest| digest == entry.digest)
    {
        return Ok(path);
    }
    const REV: &str = "e5d614c1ad9190c2b2568f88ee9614a787c686ed";
    let origins = [
        format!(
            "https://raw.githubusercontent.com/elementary/wallpapers/{REV}/backgrounds/{}",
            entry.filename
        ),
        format!(
            "https://cdn.jsdelivr.net/gh/elementary/wallpapers@{REV}/backgrounds/{}",
            entry.filename
        ),
    ];
    let mut last_error = None;
    for url in origins {
        match crate::resources::fetch_https(&url, entry.bytes).and_then(|bytes| {
            ensure!(
                bytes.len() == entry.bytes
                    && format!("{:x}", Sha256::digest(&bytes)) == entry.digest,
                "精选壁纸原图校验失败"
            );
            Ok(bytes)
        }) {
            Ok(bytes) => {
                let mut file = tempfile::NamedTempFile::new_in(&dir)?;
                file.write_all(&bytes)?;
                file.persist(&path).map_err(|err| err.error)?;
                return Ok(path);
            }
            Err(err) => last_error = Some(err),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("没有可用的图库来源")))
}

pub enum Launch<'a> {
    Catalog(&'a str),
    Local(&'a Path),
    Gallery,
    Live,
    TimeOfDay,
    Home,
}

fn require_companion_wallpapers(adb: &Adb, device: &str, user: &str) -> Result<()> {
    let resolved = adb.shell(
        device,
        &[
            "cmd",
            "package",
            "resolve-activity",
            "--brief",
            "--user",
            user,
            "-n",
            ACTIVITY,
        ],
    )?;
    ensure!(
        resolved.lines().any(|line| line.trim() == ACTIVITY),
        "请在「小工具 → StepX伴侣」安装或更新手机伴侣，再返回壁纸库"
    );
    Ok(())
}

fn verify_photo_recipient(adb: &Adb, device: &str, user: &str) -> Result<()> {
    let paths = adb.shell(device, &["pm", "path", "--user", user, PACKAGE])?;
    let base = paths
        .lines()
        .filter_map(|line| line.strip_prefix("package:"))
        .find(|path| path.starts_with("/data/app/") && path.ends_with("/base.apk"))
        .context("无法核对手机伴侣，未传送原图")?;
    let expected = format!("{:x}", Sha256::digest(APK));
    if adb
        .shell(device, &["sha256sum", base])?
        .split_whitespace()
        .next()
        == Some(&expected)
    {
        return Ok(());
    }
    // A newer or full companion build can differ byte-for-byte. Compare its
    // verified signer with the APK built into the desktop client before upload.
    let received = tempfile::Builder::new().suffix(".apk").tempfile()?;
    let reference = tempfile::Builder::new().suffix(".apk").tempfile()?;
    fs::write(reference.path(), APK)?;
    adb.transfer(device, "pull", Path::new(base), received.path())?;
    let trusted = crate::device::verified_apk(reference.path())?;
    let installed = crate::device::verified_apk(received.path())?;
    ensure!(
        installed["package"] == PACKAGE
            && installed["signers"]
                .as_array()
                .is_some_and(|signers| signers.len() == 1)
            && trusted["signers"] == installed["signers"],
        "手机伴侣签名与本机发行版不一致，未传送原图"
    );
    Ok(())
}

fn import(adb: &Adb, device: &str, user: &str, path: &Path) -> Result<String> {
    let file = fs::File::open(path).context("无法读取所选图片")?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && (1..=MAX_PHOTO_BYTES).contains(&metadata.len()),
        "请选择不超过 64 MiB 的图片文件"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_PHOTO_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_PHOTO_BYTES,
        "图片大小已变化，请重新选择"
    );
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let token = format!("{:032x}", rand::random::<u128>());
    let command = format!("content write --user {user} --uri {IMPORT_URI}/{token}");
    let output = adb.run_output_with_input(
        &["-s", device, "shell", "-T", &command],
        Some(bytes),
        Duration::from_secs(120),
    )?;
    checked_text(output).context("向手机传输图片失败")?;
    let reply = adb.shell_timeout(
        device,
        &[
            "content",
            "call",
            "--user",
            user,
            "--uri",
            IMPORT_URI,
            "--method",
            "finish",
            "--arg",
            &token,
            "--extra",
            &format!("digest:s:{digest}"),
        ],
        Duration::from_secs(45),
    )?;
    ensure!(
        reply.contains("import=verified"),
        "手机未确认收到完整图片，请重试"
    );
    Ok(format!("{digest}.img"))
}

pub fn open(adb: &Adb, device: &str, launch: Launch<'_>) -> Result<()> {
    if let Launch::Catalog(id) = launch {
        ensure!(CATALOG.iter().any(|entry| entry.id == id), "未找到该壁纸");
    }
    let user = adb.shell(device, &["am", "get-current-user"])?;
    let user = user
        .trim()
        .parse::<u32>()
        .context("无法识别手机当前用户")?
        .to_string();
    require_companion_wallpapers(adb, device, &user)?;
    let local;
    let (mode, id) = match launch {
        Launch::Catalog(id) => ("catalog", Some(id)),
        Launch::Local(path) => {
            verify_photo_recipient(adb, device, &user)?;
            local = import(adb, device, &user, path)?;
            ("local", Some(local.as_str()))
        }
        Launch::Gallery => ("gallery", None),
        Launch::Live => ("live", None),
        Launch::TimeOfDay => ("time", None),
        Launch::Home => ("home", None),
    };
    // CLEAR_TOP | SINGLE_TOP delivers the new photo when the picker task already exists.
    let mut args = vec![
        "am",
        "start",
        "--user",
        &user,
        "-W",
        "-f",
        "0x24000000",
        "-n",
        ACTIVITY,
        "--es",
        "mode",
        mode,
    ];
    if let Some(id) = id {
        args.extend(["--es", "id", id]);
    }
    let text = adb.shell(device, &args)?;
    ensure!(
        text.lines()
            .any(|l| l.trim() == "Status: ok" || l.contains("intent has been delivered")),
        "打开手机壁纸预览失败：{text}"
    );
    Ok(())
}
