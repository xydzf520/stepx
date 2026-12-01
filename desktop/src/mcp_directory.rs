//! Public service declarations. Listing a tool does not grant permission to invoke it.
use crate::{adb::Adb, device::Device};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Debug, Deserialize)]
pub struct Service {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub permission: Option<String>,
    pub tools: Option<BTreeSet<String>>,
    #[serde(skip)]
    pub sampled: bool,
}

impl Service {
    pub fn package(&self) -> &str {
        self.id.split_once('/').map(|(p, _)| p).unwrap_or(&self.id)
    }
    pub fn changes(&self) -> Option<(Vec<&str>, Vec<&str>)> {
        let tools = self.tools.as_ref()?;
        let old = baseline().get(&self.id)?;
        Some((
            tools.difference(old).map(String::as_str).collect(),
            old.difference(tools).map(String::as_str).collect(),
        ))
    }
}

fn baseline() -> &'static BTreeMap<String, BTreeSet<String>> {
    static DATA: OnceLock<BTreeMap<String, BTreeSet<String>>> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/mcp-directory/build-12.json"))
            .expect("valid bundled MCP names")
    })
}

#[derive(Debug, Deserialize)]
pub struct Directory {
    pub build: String,
    pub services: Vec<Service>,
}

impl Directory {
    pub fn has_launcher_tool(&self, name: &str) -> bool {
        self.services.iter().any(|service| {
            service.package() == "com.stepos.ailauncher"
                && service
                    .tools
                    .as_ref()
                    .is_some_and(|tools| tools.contains(name))
        })
    }
}

/// Dispatch a standard Android media button only when the phone reports a media session.
pub fn media_key(adb: &Adb, device: &Device, key: &str) -> Result<String> {
    let label = match key {
        "play" => "播放",
        "pause" => "暂停",
        "next" => "下一首",
        "previous" => "上一首",
        _ => bail!("不支持的播放操作"),
    };
    let transport = device.resolve_active_transport(adb)?;
    let sessions = adb.shell(&transport, &["cmd", "media_session", "list-sessions"])?;
    ensure!(
        sessions.lines().any(|l| l.trim() == "Sessions:"),
        "未读取到手机播放会话，请刷新手机连接"
    );
    if !sessions.lines().any(|l| l.trim_start().starts_with("tag=")) {
        return Ok("没有可控制的播放会话。请先在手机上打开播放器并播放音乐。".into());
    }
    let reply = adb.shell(&transport, &["cmd", "media_session", "dispatch", key])?;
    ensure!(reply.trim().is_empty(), "手机未接受媒体键");
    Ok(format!("已向手机播放器发送「{label}」"))
}

fn component(raw: &str) -> Option<String> {
    let (pkg, name) = raw.trim().split_once('/')?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.$".contains(&b))
    };
    if !pkg.contains('.') || !valid(pkg) || !valid(name) {
        return None;
    }
    let short = name
        .strip_prefix(pkg)
        .filter(|s| s.starts_with('.'))
        .unwrap_or(name);
    Some(format!("{pkg}/{short}"))
}

fn from_provider(raw: &str) -> Result<Directory> {
    let (_, tail) = raw.split_once("catalog=").context("没有工具目录")?;
    let value = tail
        .split(|c: char| !c.is_ascii_alphanumeric() && !"+/=".contains(c))
        .next()
        .unwrap_or("");
    ensure!(value.len() <= 524288, "目录超过读取上限");
    let mut directory: Directory = serde_json::from_slice(&STANDARD.decode(value)?)?;
    for row in &mut directory.services {
        row.id = component(&row.id).context("手机返回了无效的服务名称")?;
    }
    directory.services.sort_by(|a, b| a.id.cmp(&b.id));
    directory.services.dedup_by(|a, b| a.id == b.id);
    Ok(directory)
}

#[derive(Deserialize)]
struct Sample {
    fingerprint: String,
    services: BTreeMap<String, SampleService>,
}
#[derive(Deserialize)]
struct SampleService {
    version: String,
    tools: BTreeSet<String>,
}

fn from_package_manager(raw: &str, fingerprint: &str) -> Result<Directory> {
    static SAMPLE: OnceLock<Sample> = OnceLock::new();
    let sample = SAMPLE.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/mcp-directory/build-26.json"))
            .expect("valid firmware sample")
    });
    let first = raw.lines().next().unwrap_or("").trim();
    let count = if first == "No services found" {
        0
    } else {
        first
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|_| first.ends_with("services found:") || first.ends_with("service found:"))
            .context("手机未返回可识别的 MCP 服务目录")?
    };
    let mut services = BTreeMap::new();
    let mut entries = 0;
    for block in raw.split("  Service #").skip(1) {
        let (info, app) = block
            .split_once("ApplicationInfo:")
            .context("服务目录不完整")?;
        entries += 1;
        if info
            .split_whitespace()
            .any(|v| matches!(v, "exported=false" | "enabled=false"))
        {
            continue;
        }
        let field = |key: &str| info.lines().find_map(|line| line.trim().strip_prefix(key));
        let package = field("packageName=").context("缺少服务包名")?;
        let name = field("name=").context("缺少服务名称")?;
        let id = component(&format!("{package}/{name}")).context("服务名称无效")?;
        let permission = field("permission=").map(|s| {
            if s == "null" {
                String::new()
            } else {
                s.to_owned()
            }
        });
        let version = app
            .split_whitespace()
            .find_map(|s| s.strip_prefix("versionCode="));
        let reference = sample.services.get(&id).filter(|item| {
            fingerprint == sample.fingerprint && Some(item.version.as_str()) == version
        });
        services.insert(
            id.clone(),
            Service {
                id,
                label: String::new(),
                permission,
                tools: reference.map(|s| s.tools.clone()),
                sampled: reference.is_some(),
            },
        );
    }
    ensure!(count == entries, "手机服务目录读取不完整，请刷新");
    let build = fingerprint
        .split('/')
        .nth(4)
        .and_then(|p| p.split(':').next())
        .unwrap_or("")
        .to_owned();
    Ok(Directory {
        build,
        services: services.into_values().collect(),
    })
}

pub fn inspect(adb: &Adb, device: &Device) -> Result<Directory> {
    let transport = device.resolve_active_transport(adb)?;
    // Android's content CLI only accepts a numeric user, even when PackageManager
    // accepts the word "current". Resolve the foreground profile explicitly.
    let active_user = adb
        .shell(&transport, &["am", "get-current-user"])
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok());
    if let Some(user) = active_user {
        let user = user.to_string();
        let reply = adb.shell(
            &transport,
            &[
                "content",
                "call",
                "--user",
                &user,
                "--uri",
                "content://com.stepx.companion.app.mcpdirectory",
                "--method",
                "list",
            ],
        );
        if let Some(directory) = reply.ok().and_then(|raw| from_provider(&raw).ok()) {
            return Ok(directory);
        }
    }
    let rows = adb.shell(
        &transport,
        &[
            "cmd",
            "package",
            "query-services",
            "--user",
            "current",
            "-a",
            "com.stepos.mcp.sdk.TOOLS_SERVICE",
        ],
    )?;
    let build = adb
        .shell(&transport, &["getprop", "ro.build.fingerprint"])
        .unwrap_or_default();
    from_package_manager(&rows, build.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_empty_new_and_partial_resolver_results() {
        assert!(from_package_manager("No services found", "")
            .unwrap()
            .services
            .is_empty());
        let raw = "1 service found:\n  Service #0:\n    ServiceInfo:\n      name=org.example.Test\n      packageName=org.example\n      permission=null\n      ApplicationInfo:\n        versionCode=3";
        let d = from_package_manager(raw, "future").unwrap();
        assert_eq!(d.services[0].id, "org.example/.Test");
        assert!(d.services[0].tools.is_none());
        assert!(from_package_manager(&raw.replace("1 service", "2 services"), "").is_err());
        assert!(from_package_manager("Security exception", "").is_err());
    }

    #[test]
    fn cached_names_require_matching_firmware_component_and_app_version() {
        let sample: Sample =
            serde_json::from_str(include_str!("../assets/mcp-directory/build-26.json")).unwrap();
        let (id, reference) = sample
            .services
            .iter()
            .find(|(id, _)| id.starts_with("com.stepos.ailauncher/"))
            .unwrap();
        let (pkg, class) = id.split_once('/').unwrap();
        let raw = format!("1 service found:\n  Service #0:\n    name={class}\n    packageName={pkg}\n    enabled=true exported=true\n    ApplicationInfo:\n      versionCode={}", reference.version);
        let has_music = |text: &str, fingerprint: &str| {
            from_package_manager(text, fingerprint)
                .unwrap()
                .has_launcher_tool("ailauncher_music_control")
        };
        assert!(has_music(&raw, &sample.fingerprint));
        assert!(!has_music(&raw, "future"));
        assert!(!has_music(
            &raw.replace("versionCode=", "versionCode=9"),
            &sample.fingerprint
        ));
        assert!(!has_music(
            &raw.replace("exported=true", "exported=false"),
            &sample.fingerprint
        ));
        assert!(!has_music(
            &raw.replace(class, ".Other"),
            &sample.fingerprint
        ));
    }

    #[test]
    fn contract_absence_and_empty_contract_are_distinct() {
        let payload = br#"{"build":"26","services":[{"id":"com.android.alarmclock/com.stepos.alarmclock.mcp.AlarmMCPService","tools":[]},{"id":"org.example/.B"}]}"#;
        let d = from_provider(&format!(
            "Result: Bundle[{{catalog={}}}]",
            STANDARD.encode(payload)
        ))
        .unwrap();
        let (added, removed) = d.services[0].changes().unwrap();
        assert!(added.is_empty() && !removed.is_empty());
        assert!(d.services[1].changes().is_none());
    }
}
