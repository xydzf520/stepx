//! Portable, local reports. The default format never copies free-form event text.
use super::{load, retain, sanitize, Entry};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Local, Utc};
use std::{collections::HashSet, fs, io::Write, path::Path};

pub struct Export {
    pub count: usize,
    pub session_only: bool,
}

impl Export {
    pub fn status(&self, path: &Path) -> String {
        let scope = if self.session_only {
            "（历史日志读取失败，仅含可恢复记录）"
        } else {
            ""
        };
        format!("已导出 {} 条日志{} · {}", self.count, scope, path.display())
    }
}

// Emit only fixed labels, including for old journal records and diagnostics imported from disk.
const EVENTS: &[&str] = &[
    "操作未完成",
    "背屏操作未完成",
    "读取失败",
    "未执行",
    "执行反馈",
    "设置已保存",
    "数据维护未完成",
    "应用安装",
    "手机截图",
    "文件操作",
    "文件管理",
    "多通道热备切换",
    "桌面运行异常",
    "桌面启动失败",
];

const SIGNALS: &[(&str, &str)] = &[
    ("StepX伴侣", "StepX伴侣"),
    ("Google Play", "Google Play"),
    ("Play 商店", "Google Play"),
    ("系统用户管理权限", "缺少系统用户管理权限"),
    ("授予", "权限授予"),
    ("授权回读", "授权回读"),
    ("has not requested permission", "应用未声明该权限"),
    ("not a changeable permission type", "系统不允许修改此权限"),
    ("unknown permission", "系统未识别该权限"),
    ("unknown package", "系统未找到应用包"),
    ("系统未返回具体原因", "系统未返回具体原因"),
    ("验证商店启动", "验证商店启动"),
    ("失败", "失败"),
    ("退出", "退出"),
    ("timeout", "超时"),
    ("timed out", "超时"),
    ("超时", "超时"),
    ("offline", "设备离线"),
    ("断开", "连接断开"),
    ("unauthorized", "设备未授权"),
    ("permission denied", "访问被拒绝"),
    ("access is denied", "访问被拒绝"),
    ("connection refused", "连接被拒绝"),
    ("no space left", "存储空间不足"),
    ("not a database", "数据库格式错误"),
    ("expected value", "日志格式错误"),
    ("no such file or directory", "文件或目录不存在"),
    ("database is locked", "数据库被占用"),
    ("database disk image is malformed", "数据库损坏"),
    ("查找设备", "扫描设备"),
    ("找不到设备", "找不到设备"),
    ("请先连接设备", "设备未连接"),
    ("ADB", "ADB"),
    ("panic", "Rust panic"),
];

const CODES: &[&str] = &[
    "java.lang.SecurityException",
    "SecurityException",
    "store_system_permission",
    "launch_unconfirmed",
    "store_unavailable",
    "device_changed",
    "MANAGE_USERS",
    "CREATE_USERS",
    "android.permission.MANAGE_USERS",
    "android.permission.CREATE_USERS",
    "android.permission.CAMERA",
    "android.permission.RECORD_AUDIO",
    "android.permission.POST_NOTIFICATIONS",
    "android.permission.READ_SMS",
    "android.permission.SEND_SMS",
    "android.permission.READ_CONTACTS",
    "android.permission.READ_CALL_LOG",
    "android.permission.READ_PHONE_STATE",
    "android.permission.READ_CALENDAR",
    "android.permission.WRITE_CALENDAR",
    "android.permission.READ_MEDIA_IMAGES",
    "android.permission.READ_MEDIA_VIDEO",
    "android.permission.READ_MEDIA_AUDIO",
    "INSTALL_FAILED_USER_RESTRICTED",
    "INSTALL_FAILED_VERSION_DOWNGRADE",
    "INSTALL_FAILED_UPDATE_INCOMPATIBLE",
    "INSTALL_FAILED_INSUFFICIENT_STORAGE",
    "INSTALL_FAILED_INVALID_APK",
    "INSTALL_FAILED_NO_MATCHING_ABIS",
    "EACCES",
    "ENOSPC",
    "ENOENT",
    "ECONNREFUSED",
    "ETIMEDOUT",
];

fn summary(entry: &Entry) -> String {
    let mut labels = vec![EVENTS
        .iter()
        .copied()
        .find(|&s| s == entry.title)
        .unwrap_or("操作记录")];
    const PAGES: &[&str] = &[
        "搜索",
        "首页",
        "终端",
        "存储扩容",
        "背屏",
        "Amoo",
        "日历",
        "闹钟",
        "图库",
        "账号与用量",
        "设置",
        "文件处理",
        "我的作品",
        "消息",
        "电话",
        "文件",
        "应用商店",
        "壁纸库",
        "应用",
        "小工具",
        "设备与同步",
    ];
    if let Some(&page) = PAGES.iter().find(|&&s| s == entry.page) {
        labels.insert(0, page);
    }
    let text = format!("{} {}", entry.title, entry.detail);
    let lower = text.to_ascii_lowercase();
    for (needle, label) in SIGNALS {
        if lower.contains(&needle.to_ascii_lowercase()) && !labels.contains(label) {
            labels.push(label);
        }
    }
    for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')) {
        let token = token.trim_matches('.');
        if let Some(&code) = CODES.iter().find(|&&code| code == token) {
            if !labels.contains(&code) {
                labels.push(code);
            }
        }
    }
    let mut result = labels.join(" · ");
    if entry.title == "桌面运行异常" {
        if let Some(location) = entry.detail.strip_prefix("Rust panic ") {
            use sha2::{Digest, Sha256};
            let hash = Sha256::digest(location.as_bytes());
            result.push_str(&format!(
                " · 位置标识 {:02x}{:02x}{:02x}{:02x}",
                hash[0], hash[1], hash[2], hash[3]
            ));
        }
    }
    result
}

pub fn export(
    source: Option<&Path>,
    session: &[Entry],
    destination: &Path,
    detailed: bool,
) -> Result<Export> {
    write_report(source, session, destination, detailed, true)
}

/// A command line has no native overwrite confirmation.
pub fn export_new(destination: &Path) -> Result<Export> {
    write_report(Some(&super::path()), &[], destination, false, false)
}

fn write_report(
    source: Option<&Path>,
    session: &[Entry],
    destination: &Path,
    detailed: bool,
    allow_overwrite: bool,
) -> Result<Export> {
    ensure!(
        destination
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("txt")),
        "请选择以 .txt 结尾的日志文件"
    );
    let mut events = session.to_vec();
    let mut history_error = None;
    if let Some(source) = source {
        if let Some(panic) = last_runtime_error(source) {
            events.push(panic);
        }
        match load(source) {
            Ok(saved) => events.extend(saved),
            Err(error) => history_error = Some(Entry::new("读取失败", &format!("{error:#}"))),
        }
    }
    let mut seen = HashSet::new();
    events.retain(|e| seen.insert(e.id.clone()));
    retain(&mut events, Utc::now().timestamp_millis());

    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).context("无法在所选目录创建日志文件")?;
    writeln!(
        file,
        "StepX Companion 排障日志\n导出客户端版本 v{} · 构建 {}\n平台 {} / {}\n导出时间 {}",
        crate::build_info::VERSION,
        crate::build_info::compiled_id(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        Local::now().to_rfc3339()
    )?;
    writeln!(
        file,
        "范围 最近 30 天 · {} 条 · 最新在前\n模式 {}",
        events.len(),
        if detailed {
            "含本地日志原文"
        } else {
            "摘要（仅事件类别和已识别的错误特征）"
        }
    )?;
    if let Some(error) = &history_error {
        writeln!(file, "历史日志不可读，仅含可恢复记录。 {}", summary(error))?;
        if detailed {
            writeln!(file, "{}", error.detail)?;
        }
    }
    if events.is_empty() {
        writeln!(file, "暂无记录。")?;
    }
    for entry in &events {
        let at = DateTime::from_timestamp_millis(entry.at)
            .map(|t| {
                t.with_timezone(&Local)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
            })
            .unwrap_or_else(|| "时间未知".into());
        let version = &entry.version;
        let parts: Vec<_> = version.split('.').collect();
        let valid = parts.len() == 3
            && parts
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()));
        let origin = if valid {
            format!("v{version}")
        } else {
            "发生版本未记录".into()
        };
        writeln!(file, "\n{at}  [{origin}]  {}", summary(entry))?;
        if detailed {
            writeln!(
                file,
                "{}\n{}",
                sanitize(&entry.title),
                sanitize(&entry.detail)
            )?;
        }
    }
    file.as_file().sync_all().context("日志文件写入未完成")?;
    if allow_overwrite {
        file.persist(destination)
            .context("无法保存日志，请重新选择位置")?;
    } else {
        file.persist_noclobber(destination)
            .context("无法新建日志，请选择未占用的文件名")?;
    }
    Ok(Export {
        count: events.len(),
        session_only: history_error.is_some(),
    })
}

// Independent of the journal writer/SQLite so a panic can be diagnosed after relaunch.
const RUNTIME_ERROR_FILE: &str = "last-runtime-error.json";

fn last_runtime_error(source: &Path) -> Option<Entry> {
    use std::io::Read;
    let mut buf = Vec::new();
    fs::File::open(source.with_file_name(RUNTIME_ERROR_FILE))
        .ok()?
        .take(2049)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > 2048 {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

fn save_runtime_error(source: &Path, entry: &Entry) -> Result<()> {
    let parent = source.parent().context("日志目录无效")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut temp, entry)?;
    temp.as_file().sync_all()?;
    temp.persist(parent.join(RUNTIME_ERROR_FILE))?;
    Ok(())
}

pub fn record_startup_failure(error: &anyhow::Error) {
    let entry = Entry::new("桌面启动失败", &format!("{error:#}"));
    let _ = save_runtime_error(&super::path(), &entry);
}

pub fn install_panic_hook() {
    let source = super::path();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| {
                let file = loc.file().rsplit(['/', '\\']).next().unwrap_or("?");
                format!("{file}:{}", loc.line())
            })
            .unwrap_or_default();
        let _ = save_runtime_error(
            &source,
            &Entry::new("桌面运行异常", &format!("Rust panic {location}")),
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn distinguishes_export_version_from_event_version_and_legacy_unknown() {
        let d = tempdir().unwrap();
        let out = d.path().join("version.txt");
        let current = Entry::new("操作未完成", "超时");
        let mut old = current.clone();
        old.id = "older".into();
        old.version = "0.2.187".into();
        let mut legacy = current.clone();
        legacy.id = "legacy".into();
        legacy.version = "private-account".into();
        export(None, &[current, old, legacy], &out, false).unwrap();
        let text = fs::read_to_string(out).unwrap();
        assert!(text.contains(&format!("[v{}]", crate::build_info::VERSION)));
        assert!(text.contains("[v0.2.187]") && text.contains("[发生版本未记录]"));
        assert!(!text.contains("private-account"));
    }

    #[test]
    fn old_journal_plus_pending_events_are_sorted_bounded_and_private() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("operations.json");
        let dest = dir.path().join("report.txt");
        let now = Utc::now().timestamp_millis();
        let rows: Vec<_> = (0..300).map(|i| serde_json::json!({
            "id": format!("id-{i}"), "at": now-i, "title": "文件操作", "detail": "person@example.invalid"
        })).collect();
        fs::write(&source, serde_json::to_vec(&rows).unwrap()).unwrap();
        let mut camera = Entry::new(
            "操作未完成",
            "StepX伴侣已安装，但授予 android.permission.CAMERA 失败\nAuthorization: Bearer SECRET",
        );
        camera.at = now + 2;
        camera.page = "小工具".into();
        let mut store = Entry::new("操作未完成", "Google Play java.lang.SecurityException: MANAGE_USERS or CREATE_USERS permission to query users");
        store.at = now + 1;
        let mut duplicate: Entry = serde_json::from_value(rows[0].clone()).unwrap();
        duplicate.detail = "192.0.2.1:5555 /home/private/My-Secret.pdf 13900000000".into();
        let mut old = Entry::new("读取失败", "stale");
        old.at = now - super::super::RETENTION_MS - 1000;
        let session = vec![old, duplicate, camera, store];
        let report = export(Some(&source), &session, &dest, false).unwrap();
        assert_eq!(report.count, 300);
        let text = fs::read_to_string(&dest).unwrap();
        assert_eq!(text.matches("文件操作").count(), 298);
        assert!(text.find("CAMERA").unwrap() < text.find("java.lang.SecurityException").unwrap());
        for needle in ["小工具", "权限授予", "MANAGE_USERS", "CREATE_USERS"] {
            assert!(text.contains(needle));
        }
        for needle in [
            "person@",
            "192.0.2",
            "My-Secret",
            "1390000",
            "SECRET",
            "stale",
        ] {
            assert!(!text.contains(needle));
        }
        export(Some(&source), &session, &dest, true).unwrap();
        let detailed = fs::read_to_string(&dest).unwrap();
        assert!(detailed.contains("My-Secret.pdf") && detailed.contains("query users"));
        assert!(!detailed.contains("Bearer SECRET") && !detailed.contains("stale"));
        assert!(!detailed.contains("Authorization"));
    }

    #[test]
    fn deduplicates_pending_records_and_reports_incomplete_and_empty_exports() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("operations.json");
        let dest = dir.path().join("offline.txt");
        assert_eq!(export(Some(&source), &[], &dest, false).unwrap().count, 0);
        assert!(fs::read_to_string(&dest).unwrap().contains("暂无记录"));
        fs::write(&source, b"bad journal").unwrap();
        let camera = Entry::new("失败", "android.permission.CAMERA");
        let report = export(Some(&source), &[camera.clone(), camera], &dest, false).unwrap();
        assert_eq!(report.count, 1);
        assert!(report.session_only);
        let report = export(Some(&source), &[], &dest, false).unwrap();
        assert_eq!(report.count, 0);
        assert!(
            report.session_only
                && fs::read_to_string(&dest)
                    .unwrap()
                    .contains("历史日志不可读")
        );
        let before = fs::read(&dest).unwrap();
        assert!(write_report(None, &[], &dest, false, false).is_err());
        assert_eq!(fs::read(&dest).unwrap(), before);
        assert_eq!(fs::read(&source).unwrap(), b"bad journal");
        assert!(export(None, &[], &source, false).is_err());
        assert!(export(None, &[], &dir.path().join("missing/out.txt"), false).is_err());
        let target_dir = dir.path().join("folder.txt");
        fs::create_dir(&target_dir).unwrap();
        assert!(export(None, &[], &target_dir, false).is_err());
        assert!(target_dir.is_dir());
    }

    // The child uses a real panic and the parent exports after its process exits.
    #[test]
    fn recovers_an_actual_panic_in_a_new_process() {
        const CHILD: &str = "STEPX_EXPORT_PANIC_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            install_panic_hook();
            panic!("private panic payload is intentionally omitted");
        }
        let dir = tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "diagnostics::export::tests::recovers_an_actual_panic_in_a_new_process",
            ])
            .env("STEPX_STATE_DIR", dir.path())
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let source = dir.path().join("diagnostics/operations.json");
        let dest = dir.path().join("recovered.txt");
        assert_eq!(export(Some(&source), &[], &dest, true).unwrap().count, 1);
        let text = fs::read_to_string(&dest).unwrap();
        assert!(text.contains("Rust panic export.rs:"));
        assert!(
            !text.contains("private panic payload") && !text.contains(dir.path().to_str().unwrap())
        );
    }
}
