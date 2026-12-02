//! Google Play inspection and ordinary Android package installation.
use crate::{adb::Adb, device::{Device, GoogleSuiteStatus}};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[path = "google/recovery_public.rs"]
pub mod recovery;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GoogleCompatibilityState {
    #[default]
    Unknown,
    Unsupported,
    Inactive,
    Active,
}


fn query(device: &Device, adb: &Adb, command: &str, folder: Option<&std::path::Path>) -> Result<Value> {
    let transport = device.resolve_active_transport(adb)?;
    let mut python = crate::resources::python_command();
    python.arg(crate::resources::root().join("scripts/play_store.py"))
        .arg(command).arg("--serial").arg(transport).arg("--hardware-serial").arg(&device.serial)
        .arg("--adb").arg(&adb.path);
    if let Some(folder) = folder {
        python.arg("--apk-dir").arg(folder);
    }
    let output = crate::adb::run_process(python, None, std::time::Duration::from_secs(300))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(tool_error(command, &err));
    }
    serde_json::from_slice(&output.stdout).context("商店工具返回的数据不完整")
}

fn tool_error(command: &str, stderr: &str) -> anyhow::Error {
    let detail = stderr.lines().find_map(|line| line.strip_prefix("STEPX_GOOGLE_ERROR "))
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let phase = match command { "verify" => "验证商店启动", "install" => "安装组件", _ => "检测组件" };
    let message = detail.as_ref().and_then(|e| e["message"].as_str())
        .unwrap_or("工具未返回诊断结果，请检查连接后重新检测。");
    let code = detail.as_ref().and_then(|e| e["code"].as_str())
        .filter(|s| !s.is_empty() && s.len() <= 48 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        .unwrap_or("tool_error");
    OrdinaryFailure {
        code: code.into(),
        retryable: detail.as_ref().is_some_and(|e| e["retryable"] == true),
        detail: format!("Google Play · {phase} [{code}]：{message}"),
    }.into()
}

#[derive(Debug)]
struct OrdinaryFailure { code: String, retryable: bool, detail: String }

impl std::fmt::Display for OrdinaryFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.detail) }
}
impl std::error::Error for OrdinaryFailure {}

fn retry_reason(error: &anyhow::Error) -> Option<&'static str> {
    let failure = error.downcast_ref::<OrdinaryFailure>()?;
    if !failure.retryable { return None; }
    match failure.code.as_str() {
        "timeout" => Some("timeout"),
        "inventory_incomplete" => Some("inventory_incomplete"),
        "incomplete_install" => Some("incomplete_install"),
        "package_changed" => Some("package_changed"),
        _ => None,
    }
}

#[path = "google/assisted.rs"]
mod assisted;

fn suite(data: &Value) -> GoogleSuiteStatus {
    let packages = &data["packages"];
    let version = |name: &str| {
        let p = &packages[name];
        if p["installed"] == true { p["version"].as_str().filter(|s| !s.is_empty()).unwrap_or("版本未知").to_owned() }
        else { String::new() }
    };
    let play_version = version("com.android.vending");
    let gms_version = version("com.google.android.gms");
    let gsf_version = version("com.google.android.gsf");
    let installed = !gsf_version.is_empty() && !gms_version.is_empty() && !play_version.is_empty();
    let guidance = data["reason"].as_str().unwrap_or("请在手机上检查应用启用状态。");
    let note = match data["store_state"].as_str() {
        Some("system_permission") => "原生商店启动时缺少系统用户管理权限。请检查厂商系统更新，更新后可重新验证商店启动。",
        Some("foreground") => "已验证原生商店在前台打开。登录和下载请在手机上确认。",
        _ if installed && data["store_launchable"] == true => "已安装三个组件，可验证原生商店启动。",
        _ => guidance,
    };
    GoogleSuiteStatus {
        checked: true, standard_install: true, installed, store_launchable: data["store_launchable"] == true,
        store_permission_blocked: data["store_state"] == "system_permission",
        install_blocked: data["install_blocked"] == true && data["needs_media"] != true,
        install_guidance: guidance.into(), verification_note: note.into(),
        gsf_version, gms_version, play_version, ..Default::default()
    }
}

pub fn inspect(device: &Device, adb: &Adb) -> Result<GoogleSuiteStatus> {
    Ok(suite(&query(device, adb, "inspect", None)?))
}

pub fn verify_store(device: &Device, adb: &Adb) -> Result<()> {
    let answer = query(device, adb, "verify", None)?;
    anyhow::ensure!(answer["state"] == "foreground", "尚未观察到商店稳定停留在前台");
    Ok(())
}

pub struct GoogleInstallResult {
    pub google: GoogleSuiteStatus,
    pub companion: crate::companion_app::CompanionStatus,
    pub message: String,
}

fn install_packages(device: &Device, adb: &Adb, folder: &mut Option<std::path::PathBuf>, progress: &impl Fn(&str)) -> Result<()> {
    let plan = query(device, adb, "inspect", folder.as_deref())?;
    if plan["needs_media"] == true && folder.is_none() {
        progress("请选择已下载的 Google 组件 APK 所在文件夹");
        *folder = Some(crate::file_dialog::FileDialog::new().set_title("选择 Google 组件 APK 所在文件夹")
            .show_open_single_dir()?.context("已取消选择安装包")?);
    }
    progress("正在核验并补齐 Google 组件…");
    query(device, adb, "install", folder.as_deref())?;
    Ok(())
}

pub fn repair_with_amoo(device: &Device, adb: &Adb, progress: impl Fn(&str)) -> Result<String> {
    let mut folder = None;
    assisted::run(adb, device, &progress, || install_packages(device, adb, &mut folder, &progress),
        || verify_store(device, adb))
}

pub fn install(device: &Device, adb: &Adb, progress: impl Fn(&str)) -> Result<GoogleInstallResult> {
    install_packages(device, adb, &mut None, &progress)?;
    let google = inspect(device, adb)?;
    anyhow::ensure!(google.installed, "安装完成后未读到全部组件，请重新检测");
    let companion = crate::companion_app::inspect(adb, device)?;
    Ok(GoogleInstallResult { google, companion, message: "三个组件已安装。可单击「验证商店启动」继续检查。".into() })
}

pub fn change_compatibility(_: &Device, _: &Adb, _: bool, _: impl Fn(&str)) -> Result<(GoogleSuiteStatus,String)> {
    anyhow::bail!("本发行包支持 Android 普通安装和原生商店检测。")
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn store_helper_evidence_reaches_the_export_without_inventing_a_permission() {
        let payload = r#"STEPX_GOOGLE_ERROR {"code":"store_system_permission","message":"原生 Play 商店在启动时缺少系统用户管理权限而退出。SecurityException（MANAGE_USERS）","retryable":false}"#;
        let error = tool_error("verify", payload);
        let entry = crate::diagnostics::Entry::new("操作未完成", &error.to_string());
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("report.txt");
        crate::diagnostics::export::export(None, &[entry], &dest, false).unwrap();
        let report = std::fs::read_to_string(dest).unwrap();
        for hint in ["验证商店启动", "store_system_permission", "SecurityException", "MANAGE_USERS"] {
            assert!(report.contains(hint), "{report}");
        }
        assert!(!report.contains("CREATE_USERS"));
        assert!(!tool_error("verify", "unstructured/private/file").to_string().contains("private"));
    }
}
