use super::{theme::*, widgets::*, *};
use stepx_companion::mcp_directory::{self, Directory, Service};

#[derive(Clone, Debug)]
pub(crate) enum Command {
    Refresh,
    Expand(String),
    Shortcuts(bool),
    Media(&'static str),
}

#[derive(Default)]
pub(super) struct DirectoryUi {
    epoch: Option<u64>,
    result: Option<Result<Directory, String>>,
    selected: Option<String>,
    pub(super) shortcuts: bool,
    media_busy: bool,
    media_note: String,
}

fn service_name(s: &Service) -> &str {
    if !s.label.trim().is_empty() {
        return s.label.trim();
    }
    match s.package() {
        "com.android.alarmclock" => "手机闹钟",
        "com.android.calendar" => "手机日历",
        "com.android.dialer" => "电话",
        "com.android.mms" => "短信",
        "com.android.settings" => "系统设置",
        "com.android.systemui" => "系统界面",
        "com.android.soundrecorder" => "录音机",
        "com.android.packageinstaller" => "应用安装",
        "com.android.permissioncontroller" => "权限管理",
        "com.stepos.ailauncher" => "Amoo 桌面助手",
        "com.stepos.media.gallery" => "手机相册",
        "com.stepos.filemanager" => "文件管理",
        "com.stepos.common.ability.proxy" => "通用原子能力",
        "com.stepos.ability" => "原子能力服务",
        "com.stepos.calculator" => "计算器",
        "com.stepos.feedback" => "问题反馈",
        "com.stepos.net.search" => "系统搜索",
        "com.stepos.logreport" => "诊断报告",
        "com.stepos.safebox" => "保险箱",
        "com.stepos.agentsafetycenter" => "智能体安全中心",
        "com.stepos.secureservice" => "安全服务",
        "com.stepos.systemuiex" => "屏幕感知",
        "com.stepos.xmscore" => "XMSCore（定位）",
        "com.stepos.safe" => "手机安全",
        "com.stepx.companion.app" => "StepX 伴侣",
        _ => s.package(),
    }
}

impl Companion {
    pub(super) fn load_mcp_directory(&mut self, ctx: &mut ViewContext<Self>, refresh: bool) {
        if self.demo_mode || self.page != Page::Tools || self.tool_page != Some(ToolPage::McpHub) {
            return;
        }
        let Some(device) = self.selected.clone() else {
            return;
        };
        let epoch = self.device_epoch;
        if self.mcp_directory.epoch == Some(epoch)
            && (!refresh || self.mcp_directory.result.is_none() || self.mcp_directory.media_busy)
        {
            return;
        }
        self.mcp_directory = DirectoryUi {
            epoch: Some(epoch),
            ..Default::default()
        };
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = Adb::discover().and_then(|adb| mcp_directory::inspect(&adb, &device));
            let _ = tx.send_blocking(result.map_err(|err| format!("{err:#}")));
        });
        ctx.spawn(async move { rx.recv().await }, move |me, reply, ctx| {
            if me.device_epoch == epoch && me.mcp_directory.epoch == Some(epoch) {
                me.mcp_directory.result =
                    Some(reply.unwrap_or_else(|_| Err("目录读取中断，请刷新。".into())));
                ctx.notify();
            }
        });
    }

    pub(super) fn mcp_command(&mut self, cmd: &Command, ctx: &mut ViewContext<Self>) {
        match cmd {
            Command::Refresh => self.load_mcp_directory(ctx, true),
            Command::Expand(id) => {
                self.mcp_directory.selected =
                    (self.mcp_directory.selected.as_ref() != Some(id)).then(|| id.clone());
            }
            Command::Shortcuts(show) => self.mcp_directory.shortcuts = *show,
            Command::Media(key) => {
                if self.demo_mode {
                    self.mcp_directory.media_note = "演示模式 · 请连接正在播放音乐的手机".into();
                    ctx.notify();
                    return;
                }
                let Some(device) = self.selected.clone() else {
                    return;
                };
                let epoch = self.device_epoch;
                if self.mcp_directory.epoch != Some(epoch) || self.mcp_directory.media_busy {
                    return;
                }
                if !self
                    .mcp_directory
                    .result
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .is_some_and(|d| d.has_launcher_tool("ailauncher_music_control"))
                {
                    return;
                }
                self.mcp_directory.media_busy = true;
                self.mcp_directory.media_note = "正在读取手机播放会话…".into();
                let key = *key;
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let result = Adb::discover()
                        .and_then(|adb| mcp_directory::media_key(&adb, &device, key));
                    let _ = tx.send_blocking(result.unwrap_or_else(|err| format!("{err:#}")));
                });
                ctx.spawn(async move { rx.recv().await }, move |me, reply, ctx| {
                    if me.device_epoch == epoch {
                        me.mcp_directory.media_busy = false;
                        me.mcp_directory.media_note =
                            reply.unwrap_or_else(|_| "手机连接中断".into());
                        ctx.notify();
                    }
                });
            }
        }
        ctx.notify();
    }

    #[cfg(feature = "ui-capture")]
    pub(super) fn preview_mcp_directory(&mut self, directory: Directory) {
        self.mcp_directory = DirectoryUi {
            epoch: Some(self.device_epoch),
            result: Some(Ok(directory)),
            ..Default::default()
        };
    }

    fn growth_plan_action(&self) -> (&'static str, Action) {
        let phrase = "打开我的 Amoo 成长计划".to_owned();
        if self.fields[F_AMOO].text.is_empty()
            && self.fields[F_AMOO].preedit.is_empty()
            && self.amoo_attachments.is_empty()
        {
            ("在 Amoo 中准备指令", Action::SendToAmoo(phrase))
        } else {
            (
                "复制指令",
                Action::CopyText(phrase, "已复制成长计划指令，现有草稿已保留".into()),
            )
        }
    }

    pub(super) fn phone_mcp_ready(&self) -> bool {
        self.mcp_directory.epoch == Some(self.device_epoch) && self.mcp_directory.result.is_some()
    }

    pub(super) fn phone_mcp_page(&self) -> El {
        let p = self.p();
        let mut panels = vec![self.between(
            self.heading("手机 MCP 能力"),
            self.button(
                "mcp-view-toggle",
                if self.mcp_directory.shortcuts {
                    "返回能力目录"
                } else {
                    "已有场景快捷操作"
                },
                Action::McpDirectory(Command::Shortcuts(!self.mcp_directory.shortcuts)),
                Btn::Ghost,
            ),
        )];
        if self.mcp_directory.shortcuts {
            panels.push(self.mcp_hub_tool_page());
            return self.vstack(S3, panels);
        }
        let result = self
            .mcp_directory
            .epoch
            .filter(|e| *e == self.device_epoch)
            .and(self.mcp_directory.result.as_ref());
        let directory = result.and_then(|r| r.as_ref().ok());
        let status = if self.demo_mode && directory.is_none() {
            "连接真实手机可读取当前系统的能力目录".into()
        } else if self.selected.is_none() {
            "请先连接手机".into()
        } else {
            match (result, directory) {
                (_, Some(d)) => format!(
                    "{}构建 {} · {} 个服务 · {} 项已知工具声明",
                    if self.demo_mode {
                        "演示清单 · "
                    } else {
                        ""
                    },
                    d.build,
                    d.services.len(),
                    d.services
                        .iter()
                        .filter_map(|s| s.tools.as_ref())
                        .map(|t| t.len())
                        .sum::<usize>()
                ),
                (Some(Err(e)), _) => e.clone(),
                _ => "正在读取手机服务目录…".into(),
            }
        };
        panels.push(self.panel(vec![self.text(status, BODY, p.text)]));
        let Some(d) = directory else {
            return self.vstack(S3, panels);
        };
        if d.has_launcher_tool("ailauncher_music_control") {
            let mut row = vec![
                self.heading("手机音乐"),
                self.text("用系统媒体键控制手机当前的播放器。", BODY, p.text2),
            ];
            if self.mcp_directory.media_busy {
                row.push(self.disabled_button("正在发送…"));
            } else {
                row.push(
                    self.wrap(
                        [
                            ("previous", "上一首"),
                            ("play", "播放"),
                            ("pause", "暂停"),
                            ("next", "下一首"),
                        ]
                        .into_iter()
                        .map(|(key, label)| {
                            self.button(
                                format!("phone-music-{key}"),
                                label,
                                Action::McpDirectory(Command::Media(key)),
                                Btn::Secondary,
                            )
                        })
                        .collect(),
                    ),
                );
            }
            if !self.mcp_directory.media_note.is_empty() {
                row.push(self.text(&self.mcp_directory.media_note, CAPTION, p.text2));
            }
            panels.push(self.panel(row));
        }
        if d.has_launcher_tool("ailauncher_launch_grow_plan") {
            let (label, action) = self.growth_plan_action();
            panels.push(self.panel(vec![
                self.between(
                    self.heading("Amoo 成长计划"),
                    self.button("mcp-grow", label, action, Btn::Secondary),
                ),
                self.text(
                    "发送后在手机查看成长进度。手机未登录时，Amoo 会先引导登录。",
                    BODY,
                    p.text2,
                ),
            ]));
        }
        let mut services = vec![
            self.heading("服务目录"),
            self.text(
                "点开服务查看工具名称和与构建 12 的差异。调用权限由手机系统管理。",
                CAPTION,
                p.text2,
            ),
        ];
        for s in &d.services {
            let expanded = self.mcp_directory.selected.as_deref() == Some(&s.id);
            let info = match &s.tools {
                Some(names) => format!(
                    "{} 项 · {}",
                    names.len(),
                    if s.sampled {
                        "同版本清单"
                    } else {
                        "手机声明"
                    }
                ),
                None => "仅发现服务".into(),
            };
            services.push(self.between(
                self.button(
                    format!("mcp-service-{}", s.id),
                    service_name(s),
                    Action::McpDirectory(Command::Expand(s.id.clone())),
                    Btn::Ghost,
                ),
                self.line(info, CAPTION, p.text2),
            ));
            if expanded {
                services.push(self.text(&s.id, CAPTION, p.text2));
                let page = match s.package() {
                    "com.android.calendar" => Some(("查看日历", Page::Calendar)),
                    "com.android.alarmclock" => Some(("管理闹钟", Page::Alarms)),
                    "com.android.dialer" => Some(("查看电话", Page::Phone)),
                    "com.android.mms" => Some(("查看消息", Page::Sms)),
                    "com.stepos.media.gallery" => Some(("浏览图库", Page::Gallery)),
                    "com.stepos.filemanager" => Some(("浏览文件", Page::Files)),
                    _ => None,
                };
                if let Some((label, target)) = page {
                    services.push(self.button(
                        format!("mcp-open-{}", s.id),
                        label,
                        Action::Page(target),
                        Btn::Secondary,
                    ));
                }
                if let Some((added, removed)) = s.changes() {
                    let delta = if added.is_empty() && removed.is_empty() {
                        "工具名称与构建 12 相同".to_owned()
                    } else {
                        [
                            (!added.is_empty()).then(|| format!("新增：{}", added.join("、"))),
                            (!removed.is_empty()).then(|| format!("移除：{}", removed.join("、"))),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ")
                    };
                    services.push(self.text(delta, CAPTION, p.accent));
                }
                if let Some(tools) = &s.tools {
                    services.push(self.text(
                        tools.iter().cloned().collect::<Vec<_>>().join("  ·  "),
                        CAPTION,
                        p.text2,
                    ));
                } else {
                    services.push(self.text("此版本尚无可核对的工具清单。", CAPTION, p.text2));
                }
            }
        }
        panels.push(self.panel(services));
        self.vstack(S3, panels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_directory_normal_entry_preserves_existing_amoo_draft() {
        let mut app = Companion::new_for_test();
        app.page = Page::Tools;
        app.tool_page = ToolPage::from_arg("mcp-hub");
        app.demo_mode = false;
        let _ = app.tools_page();
        app.selected = Some(Default::default());
        app.mcp_directory.epoch = Some(app.device_epoch);
        let report = r#"{"build":"26","services":[{"id":"com.stepos.ailauncher/.Agent","tools":["ailauncher_launch_grow_plan","ailauncher_music_control"]},{"id":"com.example/.NewService"}]}"#;
        app.mcp_directory.result = Some(Ok(serde_json::from_str(report).unwrap()));
        app.mcp_directory.selected = Some("com.example/.NewService".into());
        assert!(app.phone_mcp_ready());
        let _ = app.tools_page();
        app.amoo_attachments.clear();
        assert!(matches!(app.growth_plan_action().1, Action::SendToAmoo(_)));
        app.amoo_attachments.push(AmooAttachment {
            name: "草稿附件.txt".into(),
            size_label: "1K".into(),
            is_image: false,
            local_path: None,
        });
        assert!(matches!(app.growth_plan_action().1, Action::CopyText(_, _)));
        assert_eq!(app.amoo_attachments.len(), 1);
        app.amoo_attachments.clear();
        app.fields[F_AMOO].preedit = "pin".into();
        assert!(matches!(app.growth_plan_action().1, Action::CopyText(_, _)));
        app.fields[F_AMOO].preedit.clear();
        app.fields[F_AMOO].set("已经写好的草稿");
        assert!(matches!(app.growth_plan_action().1, Action::CopyText(_, _)));
        assert_eq!(app.fields[F_AMOO].text, "已经写好的草稿");
        app.device_epoch += 1;
        assert!(!app.phone_mcp_ready());
        let _ = app.tools_page();
    }
}
