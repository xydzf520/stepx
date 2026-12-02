//! An explicit, phone-account Amoo request for ordinary Google Play installation.
use crate::{
    adb::Adb,
    device::{Device, GoogleSuiteStatus},
    home_ai,
    model_source::Source,
};
use anyhow::{anyhow, bail, ensure, Result};
use serde::Deserialize;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Step {
    InstallMissing,
    VerifyStore,
    Stop,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Advice {
    action: Step,
}

fn applicable(suite: &GoogleSuiteStatus) -> Result<Step> {
    ensure!(suite.checked, "尚未读到当前手机的组件状态，请重新检测");
    ensure!(
        !suite.store_permission_blocked,
        "原生 Play 商店上次启动因系统用户管理权限退出。请在系统或商店更新后重新验证启动。"
    );
    ensure!(
        suite.standard_install && !suite.install_blocked,
        "当前普通安装条件未满足。{}",
        suite.install_guidance
    );
    if suite.installed {
        ensure!(suite.store_launchable, "三个组件已安装，手机尚未提供可用的商店入口。请在手机应用设置中检查 Play 商店是否启用。");
        Ok(Step::VerifyStore)
    } else {
        Ok(Step::InstallMissing)
    }
}

fn request_plan(suite: &GoogleSuiteStatus, failure: Option<&str>) -> String {
    let evidence = serde_json::json!({
        "installation_error": failure,
        "gsf_installed": !suite.gsf_version.is_empty(),
        "gms_installed": !suite.gms_version.is_empty(),
        "store_installed": !suite.play_version.is_empty(),
        "store_launchable": suite.store_launchable,
    });
    format!("你是手机安装排障助手。仅依据组件状态和本次错误类别选一步，回答一个 JSON 对象，唯一字段是 action。缺少组件选 install_missing；三项齐全且有商店入口选 verify_store；证据冲突或无法判断选 stop。不要使用任何工具，不要执行操作。组件状态 {evidence}")
}

pub(super) fn run(
    adb: &Adb,
    device: &Device,
    progress: impl Fn(&str),
    install: impl FnMut() -> Result<()>,
    verify: impl FnOnce() -> Result<()>,
) -> Result<String> {
    execute(
        || super::inspect(device, adb),
        |prompt| {
            let answer = home_ai::generate_selected_json(
                adb,
                device,
                Source::PhoneAccount,
                prompt,
                &AtomicBool::new(false),
            )?;
            Ok(answer.brief.markdown)
        },
        install,
        verify,
        super::retry_reason,
        progress,
    )
}

fn review_step(
    inspect: &mut impl FnMut() -> Result<GoogleSuiteStatus>,
    ask: &mut impl FnMut(&str) -> Result<String>,
    failure: Option<&str>,
    progress: &impl Fn(&str),
) -> Result<Step> {
    let suite = inspect()?;
    let permitted = applicable(&suite)?;
    progress(if failure.is_some() {
        "正在请 Amoo 核对本次安装错误和剩余组件…"
    } else {
        "正在请手机 Amoo 判断下一步…"
    });
    let answer = ask(&request_plan(&suite, failure))
        .map_err(|e| anyhow!("Amoo 未能完成判断，可使用页面的普通安装或检测。{e:#}"))?;
    ensure!(answer.len() <= 256, "Amoo 的答复格式无效，请重新检测");
    let advice: Advice = serde_json::from_str(&answer)
        .map_err(|_| anyhow!("Amoo 未返回可识别的处理方式，请重新检测"))?;
    ensure!(
        advice.action != Step::Stop,
        "Amoo 建议暂停，请在 Google Play 页面查看三项组件状态"
    );
    ensure!(
        advice.action == permitted,
        "Amoo 建议与手机实测状态不一致，已停止"
    );
    let current = applicable(&inspect()?)?;
    ensure!(
        permitted != Step::VerifyStore || current != Step::InstallMissing,
        "分析期间组件状态已变化，请重新检测后再补装"
    );
    Ok(current)
}

fn execute(
    mut inspect: impl FnMut() -> Result<GoogleSuiteStatus>,
    mut ask: impl FnMut(&str) -> Result<String>,
    mut install: impl FnMut() -> Result<()>,
    verify: impl FnOnce() -> Result<()>,
    retry_reason: impl Fn(&anyhow::Error) -> Option<&'static str>,
    progress: impl Fn(&str),
) -> Result<String> {
    progress("正在核对这台手机的 Google 组件…");
    let mut retried = false;
    if review_step(&mut inspect, &mut ask, None, &progress)? == Step::InstallMissing {
        progress("正在使用 Android 安装器补齐缺少的组件…");
        if let Err(first) = install() {
            let Some(reason) = retry_reason(&first) else {
                return Err(first);
            };
            progress("安装结果未确认，正在回读并核验组件…");
            let fresh = review_step(&mut inspect, &mut ask, Some(reason), &progress)
                .map_err(|e| anyhow!("首次安装未确认（{first:#}）。复核未完成：{e:#}"))?;
            // Even when Android committed just before a timeout, run the
            // idempotent ordinary installer to check existing signatures. It
            // skips installed packages and verifies the original device/user.
            progress(if fresh == Step::VerifyStore {
                "组件已到位，正在复核已安装包…"
            } else {
                "正在重试一次，只补齐仍缺少的组件…"
            });
            retried = true;
            install()
                .map_err(|e| anyhow!("首次安装未确认（{first:#}）。复核或重试未完成：{e:#}"))?;
        }
        let after = inspect()?;
        if applicable(&after)? != Step::VerifyStore {
            bail!("补装后仍有组件缺失，请查看排障日志");
        }
    }
    progress("正在手机上验证原生 Play 商店启动…");
    verify().map_err(|e| anyhow!("三项组件已回读，商店启动验证未通过。{e:#}"))?;
    let status = if retried {
        "一次重试后已核实三项组件齐全"
    } else {
        "三项组件已安装"
    };
    Ok(format!(
        "{status}，已实测原生 Play 商店在前台打开。账号登录和下载可在手机上确认。"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn inventory(count: usize) -> GoogleSuiteStatus {
        let version = |i| if count >= i { "private-version" } else { "" }.into();
        GoogleSuiteStatus {
            checked: true,
            standard_install: true,
            installed: count == 3,
            store_launchable: count == 3,
            gsf_version: version(1),
            gms_version: version(2),
            play_version: version(3),
            ..Default::default()
        }
    }
    const FILL: &str = r#"{"action":"install_missing"}"#;
    const VERIFY: &str = r#"{"action":"verify_store"}"#;

    #[test]
    fn partial_commit_and_timeout_resume_using_fresh_readback_then_verify() {
        for committed in [false, true] {
            let count = Cell::new(1);
            let calls = Cell::new(0);
            let mut prompts = vec![];
            let done = Cell::new(false);
            let message = execute(
                || Ok(inventory(count.get())),
                |prompt| {
                    assert!(!prompt.contains("private"));
                    prompts.push(prompt.to_string());
                    Ok(if count.get() == 3 { VERIFY } else { FILL }.into())
                },
                || {
                    calls.set(calls.get() + 1);
                    if calls.get() == 1 {
                        count.set(if committed { 3 } else { 2 });
                        bail!("timeout sensitive-filename")
                    }
                    count.set(3);
                    Ok(())
                },
                || {
                    done.set(true);
                    Ok(())
                },
                |_| Some("timeout"),
                |_| {},
            )
            .unwrap();
            assert!(prompts[0].contains(r#""installation_error":null"#));
            assert!(prompts[1].contains(r#""installation_error":"timeout""#));
            assert_eq!(calls.get(), 2);
            assert!(done.get() && message.contains("前台打开"));
        }
    }

    #[test]
    fn hard_blocks_and_stale_or_invalid_instructions_cannot_install() {
        for status in [
            GoogleSuiteStatus {
                store_permission_blocked: true,
                ..inventory(3)
            },
            GoogleSuiteStatus {
                standard_install: false,
                ..inventory(1)
            },
            GoogleSuiteStatus {
                install_blocked: true,
                ..inventory(2)
            },
            GoogleSuiteStatus {
                store_launchable: false,
                ..inventory(3)
            },
        ] {
            assert!(execute(
                || Ok(status.clone()),
                |_| panic!(),
                || panic!(),
                || panic!(),
                |_| None,
                |_| {}
            )
            .is_err());
        }
        for reply in [
            r#"{"action":"stop"}"#,
            r#"{"action":"shell"}"#,
            VERIFY,
            r#"{"action":"install_missing","command":"ignored"}"#,
            "invalid",
        ] {
            assert!(execute(
                || Ok(inventory(1)),
                |_| Ok(reply.into()),
                || panic!(),
                || panic!(),
                |_| None,
                |_| {}
            )
            .is_err());
        }
        let reads = Cell::new(0);
        assert!(execute(
            || {
                reads.set(reads.get() + 1);
                Ok(inventory(if reads.get() == 1 { 3 } else { 1 }))
            },
            |_| Ok(VERIFY.into()),
            || panic!(),
            || panic!(),
            |_| None,
            |_| {}
        )
        .is_err());
        assert!(execute(
            || Ok(inventory(1)),
            |_| bail!("账号不可用"),
            || panic!(),
            || panic!(),
            |_| None,
            |_| {}
        )
        .is_err());
    }

    #[test]
    fn preserves_first_and_final_failure_and_never_retries_twice() {
        let calls = Cell::new(0);
        let result = execute(
            || Ok(inventory(1)),
            |_| Ok(FILL.into()),
            || {
                calls.set(calls.get() + 1);
                bail!(if calls.get() == 1 {
                    "timeout"
                } else {
                    "用户拒绝安装"
                })
            },
            || panic!(),
            |_| Some("timeout"),
            |_| {},
        );
        let message = result.unwrap_err().to_string();
        assert_eq!(calls.get(), 2);
        assert!(message.contains("timeout") && message.contains("用户拒绝安装"));
        let failure = execute(
            || Ok(inventory(2)),
            |_| Ok(FILL.into()),
            || bail!("签名不匹配"),
            || panic!(),
            |_| None,
            |_| {},
        )
        .unwrap_err();
        assert_eq!(failure.to_string(), "签名不匹配");
    }

    #[test]
    fn installed_components_and_verified_launch_are_different_results() {
        let failure = execute(
            || Ok(inventory(3)),
            |_| Ok(VERIFY.into()),
            || panic!(),
            || bail!("store_system_permission MANAGE_USERS"),
            |_| None,
            |_| {},
        )
        .unwrap_err()
        .to_string();
        assert!(failure.contains("三项组件已回读") && failure.contains("MANAGE_USERS"));
        let result = execute(
            || Ok(inventory(2)),
            |_| Ok(FILL.into()),
            || Ok(()),
            || panic!(),
            |_| None,
            |_| {},
        );
        assert!(result.unwrap_err().to_string().contains("仍有组件缺失"));
    }
}
