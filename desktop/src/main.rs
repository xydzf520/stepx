#![cfg_attr(all(windows, feature = "desktop-ui"), windows_subsystem = "windows")]

#[cfg(feature = "desktop-ui")]
pub use stepx_companion::app_store;
#[cfg(feature = "desktop-ui")]
mod ui;

fn main() -> anyhow::Result<()> {
    use std::io::Write;
    #[cfg(target_os = "windows")]
    if std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--restore-database"
                | "--maintain-database"
                | "--version"
                | "-V"
                | "--help"
                | "-h"
                | "--export-logs"
                | "--doctor"
                | "--check-runtime"
                | "--check-apk"
        )
    }) {
        // Attach only to an existing terminal. Double-click never creates one.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process_id: u32) -> i32;
            fn GetStdHandle(kind: u32) -> *mut std::ffi::c_void;
            fn GetFileType(handle: *mut std::ffi::c_void) -> u32;
        }
        // Preserve inherited pipes when diagnostics are run by a launcher/CI.
        unsafe {
            if GetFileType(GetStdHandle(-11i32 as u32)) == 0 {
                AttachConsole(u32::MAX);
            }
        }
    }
    if let Some(i) = std::env::args_os().position(|arg| arg == "--export-logs") {
        let destination = std::env::args_os().nth(i + 1)
            .map(std::path::PathBuf::from).ok_or_else(|| anyhow::anyhow!("用法：--export-logs <日志.txt>"))?;
        let report = stepx_companion::diagnostics::export::export_new(&destination)?;
        writeln!(std::io::stdout(), "{}", report.status(&destination))?;
        return Ok(());
    }
    if let Some(i)=std::env::args().position(|v|v=="--restore-database") {
        let source=std::env::args().nth(i+1).ok_or_else(||anyhow::anyhow!("请提供数据库备份路径"))?;
        let old=stepx_companion::storage_maintenance::restore(&stepx_companion::data_store::default_path(),std::path::Path::new(&source))?;
        let _ = writeln!(std::io::stdout(), "数据库已恢复；恢复前数据保存在 {}", old.display());
        return Ok(());
    }
    if std::env::args().any(|v|v=="--maintain-database") {
        let _ = writeln!(std::io::stdout(), "{}", stepx_companion::storage_maintenance::run(true)?);
        return Ok(());
    }
    // Cap Rayon's global font-indexing thread pool so 32-core workstations do not
    // keep 32 permanent idle threads and 32 × 64 MiB malloc arenas for a 40ms startup scan.
    if std::env::var_os("RAYON_NUM_THREADS").is_none() {
        unsafe {
            std::env::set_var("RAYON_NUM_THREADS", "4");
        }
    }
    #[cfg(target_os = "linux")]
    if std::env::args().any(|a| a == "--speech-helper") {
        return stepx_companion::speech::helper();
    }
    if std::env::args().any(|arg| arg == "--version" || arg == "-V") {
        let _ = writeln!(
            std::io::stdout(),
            "StepX Companion v{} · {}",
            stepx_companion::build_info::VERSION,
            stepx_companion::build_info::compiled_id()
        );
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--help" || arg == "-h") {
        let _ = writeln!(std::io::stdout(), "StepX Companion · 手机与电脑的桌面伴侣 (macOS / Windows / Linux)\n\n运行：stepx-companion\n诊断连接：stepx-companion --doctor\n离线导出排障日志：--export-logs <日志.txt>\n备份维护：--maintain-database\n离线恢复（先退出客户端）：--restore-database /absolute/backup.sqlite3\n扫码配对：stepx-companion --pair-qr\n简洁模式：--compact（Amoo 对话 / 手机通知统一小窗）；兼容 --mini-ai、--mini-notify\n界面主题：--light | --dark（默认跟随系统主题，或设置 STEPX_THEME=light|dark）\n界面截图（需要 ui-capture feature）：--capture-ui /absolute/path.png\n指定初始页：--page home|terminal|overview|amoo|sms|notifications|files|apps|tools|wallpapers|connect\n工具详情：--page tools --tool updates|storage|google|companion|neo|apk|screen|services|input-method|device|clipboard|mcp-hub|ai-safety|wellbeing|weather|wallpaper");
        return Ok(());
    }
    if !cfg!(feature = "ui-capture") && std::env::args().any(|arg| arg == "--capture-ui") {
        anyhow::bail!("截图构建需要 cargo run --features ui-capture -- --capture-ui <path>");
    }
    if let Some(index) = std::env::args().position(|arg| arg == "--check-apk") {
        let path = std::env::args_os()
            .nth(index + 1)
            .ok_or_else(|| anyhow::anyhow!("用法：--check-apk <APK 文件>；仅校验，不安装"))?;
        let package = stepx_companion::device::verify_apk_identity(std::path::Path::new(&path))?;
        let _ = writeln!(std::io::stdout(), "APK verified: {package}");
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--check-runtime") {
        let adb = stepx_companion::adb::Adb::discover()?;
        let version = adb.run(&["version"])?;
        anyhow::ensure!(version.contains("Android Debug Bridge"), "ADB 运行校验失败");
        let mut python = stepx_companion::resources::python_command();
        python.arg("-c").arg("import hashlib,json,subprocess,sys; print('runtime OK')");
        let output =
            stepx_companion::adb::run_process(python, None, std::time::Duration::from_secs(30))?;
        anyhow::ensure!(
            output.status.success(),
            "安装运行时校验失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        // Exercise the exact command used by store downloads and APK installs,
        // not only the Python module imported directly above.
        let package = stepx_companion::device::verify_apk_identity(
            &stepx_companion::resources::root().join("desktop/assets/stepx-companion.apk"),
        )?;
        anyhow::ensure!(
            package == "com.stepx.companion.app",
            "随包 APK 包名校验失败"
        );
        let _ = writeln!(
            std::io::stdout(),
            "ADB OK; Python OK; APK package and signature verification OK"
        );
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--doctor") {
        let adb = stepx_companion::adb::Adb::discover()?;
        let _ = writeln!(std::io::stdout(), "{}", adb.run(&["version"])?);
        let _ = writeln!(std::io::stdout(), "{}", adb.run(&["devices", "-l"])?);
        let _ = writeln!(std::io::stdout(), "{}", adb.run(&["mdns", "services"])?);
        for service in stepx_companion::discovery::discover_services(&adb)? {
            let _ = writeln!(
                std::io::stdout(),
                "{} {} {}",
                service.name,
                service.kind,
                service.endpoint
            );
        }
        return Ok(());
    }
    #[cfg(feature = "desktop-ui")]
    {
        let demo = cfg!(feature = "ui-capture") && std::env::args().any(|arg| arg == "--demo");
        if !demo {
            stepx_companion::diagnostics::export::install_panic_hook();
        }
        let result = ui::run();
        if let Err(error) = &result {
            if !demo { stepx_companion::diagnostics::export::record_startup_failure(error); }
        }
        return result;
    }
    #[cfg(not(feature = "desktop-ui"))]
    anyhow::bail!("此构建未启用桌面 UI。可以使用 --doctor 检查设备连接。");
}
