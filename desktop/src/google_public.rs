//! Google Play inspection and ordinary Android package installation.
use crate::{adb::Adb, device::{Device, GoogleSuiteStatus}};
use anyhow::{anyhow, Context, Result};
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
        let detail = err.lines().find_map(|line| line.strip_prefix("STEPX_GOOGLE_ERROR "))
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        return Err(anyhow!("{}", detail.as_ref().and_then(|e| e["message"].as_str())
            .unwrap_or("无法读取 Google 组件，请检查手机连接并重新检测。")));
    }
    serde_json::from_slice(&output.stdout).context("商店工具返回的数据不完整")
}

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
        Some("system_permission") => "原生商店启动时因系统权限退出。系统或商店更新后可重新验证。",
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

pub fn install(device: &Device, adb: &Adb, progress: impl Fn(&str)) -> Result<GoogleInstallResult> {
    let plan = query(device, adb, "inspect", None)?;
    let folder = if plan["needs_media"] == true {
        progress("请选择已下载的 Google 组件 APK 所在文件夹");
        Some(crate::file_dialog::FileDialog::new().set_title("选择 Google 组件 APK 所在文件夹")
            .show_open_single_dir()?.context("已取消选择安装包")?)
    } else { None };
    progress("正在核验并补齐 Google 组件…");
    query(device, adb, "install", folder.as_deref())?;
    let google = inspect(device, adb)?;
    anyhow::ensure!(google.installed, "安装完成后未读到全部组件，请重新检测");
    let companion = crate::companion_app::inspect(adb, device)?;
    Ok(GoogleInstallResult { google, companion, message: "三个组件已安装。可单击「验证商店启动」继续检查。".into() })
}

pub fn change_compatibility(_: &Device, _: &Adb, _: bool, _: impl Fn(&str)) -> Result<(GoogleSuiteStatus,String)> {
    anyhow::bail!("本发行包支持 Android 普通安装和原生商店检测。")
}
