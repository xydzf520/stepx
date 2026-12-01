use super::super::wallpaper_state::{LiveWallpaper, Original, Photo, Quick, WallpaperTab};
use super::super::{
    icons::UiIcon, theme::*, widgets::*, Action, Companion, WallpaperAction, WorkspaceAction,
    F_WALLPAPER_PROMPT,
};
use facloud_ui::platform::Cursor;
use facloud_ui::{assets::asset_cache::AssetSource, elements::*};
use std::path::Path;
use stepx_companion::wallpaper_feed::{CATEGORIES, PROVIDERS};
use stepx_companion::wallpapers::CATALOG;

impl Companion {
    pub(super) fn wallpaper_phone_button(
        &self,
        id: &str,
        label: &str,
        action: WallpaperAction,
        kind: Btn,
    ) -> El {
        if self.wallpaper_job.upgrade().is_some() {
            self.disabled_button("等待手机打开")
        } else if self.selected.is_none() {
            self.button_icon(
                id,
                "连接手机",
                UiIcon::Smartphone,
                Action::Page(super::Page::Connect),
                kind,
            )
        } else if self.companion_status.checked && !self.companion_status.installed {
            self.button(
                id,
                "安装 StepX伴侣",
                Action::OpenTool(Some(super::super::ToolPage::Companion)),
                kind,
            )
        } else {
            self.button_icon(
                id,
                label,
                UiIcon::Smartphone,
                Action::Wallpaper(action),
                kind,
            )
        }
    }

    pub(in super::super) fn wallpaper_preview_button(
        &self,
        id: impl Into<String>,
        path: &Path,
    ) -> El {
        self.button_icon(
            id,
            "设为手机壁纸",
            UiIcon::Smartphone,
            Action::Wallpaper(WallpaperAction::Local(path.to_owned())),
            Btn::Secondary,
        )
    }

    pub(super) fn wallpaper_page(&self) -> El {
        let tab = self.wallpapers.tab;
        let tabs = self.sub_nav_bar(&[
            (
                "在线图库",
                tab == WallpaperTab::Online,
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Online)),
            ),
            (
                "精选",
                tab == WallpaperTab::Featured,
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Featured)),
            ),
            (
                "动态壁纸",
                tab == WallpaperTab::Dynamic,
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Dynamic)),
            ),
            (
                "我的壁纸",
                tab == WallpaperTab::Personal,
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Personal)),
            ),
        ]);
        let body = match tab {
            WallpaperTab::Featured => self.wallpaper_catalog_page(),
            WallpaperTab::Online => self.wallpaper_online_page(),
            WallpaperTab::Dynamic => self.wallpaper_live_page(),
            WallpaperTab::Personal => self.personal_wallpapers(),
        };
        self.vstack(
            S4,
            vec![
                self.between(
                    self.section_heading(UiIcon::Image, "壁纸库"),
                    self.wallpaper_phone_button(
                        "wallpaper-open-phone",
                        "手机壁纸库",
                        WallpaperAction::Home,
                        Btn::Secondary,
                    ),
                ),
                tabs,
                body,
            ],
        )
    }

    fn wallpaper_live_page(&self) -> El {
        let p = self.p();
        let selected = self.wallpapers.live;
        let mut choices = Vec::new();
        for (effect, name, summary, icon, asset) in [
            (
                LiveWallpaper::Aurora,
                "极光山峦",
                "流动的极光随桌面滑动产生视差",
                UiIcon::Wave,
                "aurora-preview.svg",
            ),
            (
                LiveWallpaper::TimeOfDay,
                "动态时辰",
                "天空随手机时间在晨曦、白昼和夜色之间变化",
                UiIcon::Sun,
                "time-preview.svg",
            ),
        ] {
            let chosen = selected == effect;
            let id = format!("wallpaper-live-{effect:?}");
            let preview = Image::new(AssetSource::Bundled { path: asset }, CacheOption::BySize)
                .cover()
                .with_corner_radius(CornerRadius::with_all(Radius::Pixels(R_CONTROL)))
                .finish();
            let option = self.vstack(
                S2,
                vec![
                    Clipped::new(ConstrainedBox::new(preview).with_height(124.).finish()).finish(),
                    self.between(
                        self.section_heading(icon, name),
                        if chosen {
                            self.hstack(
                                S1,
                                vec![
                                    self.ui_icon(UiIcon::Check, 14., p.text),
                                    self.line("已选", CAPTION, p.text),
                                ],
                            )
                        } else {
                            self.line("选择", CAPTION, p.text2)
                        },
                    ),
                    self.text(summary, BODY, p.text2),
                ],
            );
            choices.push((
                1.,
                self.hover_panel_interactive(
                    id,
                    option,
                    Some(Action::Wallpaper(WallpaperAction::SelectLive(effect))),
                    None,
                    None,
                ),
            ));
        }
        let preview = self.wallpaper_phone_button(
            "wallpaper-preview-live",
            "在手机预览",
            WallpaperAction::OpenLive,
            Btn::Primary,
        );
        self.vstack(
            S4,
            vec![
                self.responsive_columns(520., S3, S3, CrossAxisAlignment::Stretch, choices),
                self.panel(vec![
                    self.text(
                        "在手机的系统预览中查看效果和可用位置，确认后才会应用。",
                        BODY,
                        p.text2,
                    ),
                    self.bounded_wrap(vec![
                        preview,
                        self.button(
                            "wallpaper-open-time-stills",
                            "时辰静态壁纸",
                            Action::OpenTool(Some(super::super::ToolPage::Wallpaper)),
                            Btn::Secondary,
                        ),
                    ]),
                ]),
            ],
        )
    }

    fn wallpaper_catalog_page(&self) -> El {
        let cards = self.wallpaper_tiles();
        self.vstack(
            S3,
            vec![
                self.between(
                    self.section_heading(UiIcon::Image, "精选壁纸"),
                    self.button(
                        "wallpaper-catalog-source",
                        "elementary · CC0",
                        Action::StudioOpenUrl("https://github.com/elementary/wallpapers".into()),
                        Btn::Ghost,
                    ),
                ),
                self.wallpaper_grid(cards),
            ],
        )
    }

    fn wallpaper_online_page(&self) -> El {
        let p = self.p();
        let state = &self.wallpapers;
        let mut sections = vec![self.between(
            self.section_heading(
                UiIcon::Image,
                &format!("在线图库 · {} 张", state.visible.len()),
            ),
            if state.refreshing {
                self.line("正在更新目录…", CAPTION, p.text2)
            } else {
                self.button(
                    "wallpaper-feed-refresh",
                    "刷新图库",
                    Action::Wallpaper(WallpaperAction::Refresh),
                    Btn::Secondary,
                )
            },
        )];
        for (label, options, selected, category) in [
            ("来源", PROVIDERS, state.provider, false),
            ("题材", CATEGORIES, state.category, true),
        ] {
            let mut buttons = vec![self.line(label, CAPTION, p.text2)];
            for value in std::iter::once(None).chain(options.iter().copied().map(Some)) {
                if value == Some("其他") && !state.has_uncategorized() {
                    continue;
                }
                buttons.push(self.button(
                    format!("wall-filter-{label}-{value:?}"),
                    value.unwrap_or("全部"),
                    Action::Wallpaper(if category {
                        WallpaperAction::Category(value)
                    } else {
                        WallpaperAction::Provider(value)
                    }),
                    if value == selected {
                        Btn::Primary
                    } else {
                        Btn::Ghost
                    },
                ));
            }
            sections.push(self.bounded_wrap(buttons));
        }
        if let Some(message) = &state.error {
            sections.push(self.text(message, CAPTION, p.warning));
        }
        if state.visible.is_empty() {
            sections.push(self.text(
                "这个来源暂无该题材的作品。可切换题材或选择全部来源。",
                BODY,
                p.text2,
            ));
        } else {
            sections.push(self.wallpaper_pager("top"));
            sections.push(self.wallpaper_grid(self.wallpaper_tiles()));
            if state.pages() > 1 {
                sections.push(self.wallpaper_pager("bottom"));
            }
        }
        self.vstack(S3, sections)
    }

    fn wallpaper_pager(&self, id: &str) -> El {
        let state = &self.wallpapers;
        let current = state.page.max(1);
        let total = state.pages();
        let mut items = Vec::new();
        for (label, page, enabled) in [
            ("上一页", current.saturating_sub(1), current > 1),
            ("下一页", current + 1, current < total),
        ] {
            if label == "下一页" {
                items.push(self.line(format!("{current} / {total} 页"), CAPTION, self.p().text2));
            }
            items.push(if enabled {
                self.button_control(
                    format!("wall-{id}-{page}"),
                    label.into(),
                    None,
                    Action::Wallpaper(WallpaperAction::FeedPage(page)),
                    Btn::Secondary,
                )
            } else {
                self.disabled_button(label)
            });
        }
        self.bounded_wrap(items)
    }

    fn wallpaper_tiles(&self) -> Vec<El> {
        self.wallpapers
            .page_items()
            .map(|item| match item {
                Photo::Featured(i) => {
                    let p = &CATALOG[*i];
                    self.wallpaper_card(
                        item,
                        p.title,
                        &format!("elementary · {}", p.author),
                        Some(AssetSource::Bundled { path: p.id }),
                        None,
                    )
                }
                Photo::Online(photo) => {
                    let src = self.wallpapers.thumbnails.get(&photo.id).map(|path| {
                        AssetSource::LocalFile {
                            path: path.to_string_lossy().into_owned(),
                        }
                    });
                    let status = if src.is_some() {
                        None
                    } else if self.wallpapers.thumbnail_errors.contains_key(&photo.id) {
                        Some("预览载入失败 · 右键可重试")
                    } else {
                        Some("正在载入预览…")
                    };
                    self.wallpaper_card(
                        item,
                        &photo.title,
                        &format!("{} · {}", photo.provider(), photo.credit()),
                        src,
                        status,
                    )
                }
            })
            .collect()
    }

    pub(in super::super) fn wallpaper_lightbox(&self) -> Option<El> {
        if self.page != super::Page::Wallpapers {
            return None;
        }
        let viewer = self.wallpapers.viewer.as_ref()?;
        let photo = &viewer.photos[viewer.index];
        let key = photo.key();
        let p = self.p();
        let (title, author, license, source, thumb) = match photo {
            Photo::Featured(i) => {
                let entry = &CATALOG[*i];
                (
                    entry.title,
                    entry.author,
                    "CC0",
                    "https://github.com/elementary/wallpapers",
                    Some(AssetSource::Bundled { path: entry.id }),
                )
            }
            Photo::Online(photo) => (
                photo.title.as_str(),
                photo.credit(),
                photo.license.as_str(),
                photo.source_url.as_str(),
                self.wallpapers
                    .thumbnails
                    .get(&photo.id)
                    .map(|path| AssetSource::LocalFile {
                        path: path.to_string_lossy().into_owned(),
                    }),
            ),
        };
        let original = self.wallpapers.active_original();
        let mut info = vec![author.to_owned()];
        let mut controls = vec![self.button_icon(
            "wall-fav",
            if self.wallpapers.favorites.contains(&key) {
                "已收藏"
            } else {
                "收藏"
            },
            UiIcon::Star,
            Action::Wallpaper(WallpaperAction::Favorite(key.clone())),
            Btn::Secondary,
        )];
        let local = match original {
            Some(Original::Ready(path)) => Some(path),
            _ => None,
        };
        let dimensions = match photo {
            Photo::Featured(i) => Some((CATALOG[*i].width, CATALOG[*i].height)),
            Photo::Online(_) => local.and_then(|path| cached_image_dimensions(path)),
        };
        if let Some((width, height)) = dimensions {
            info.push(format!("{width} × {height} px"));
        }
        let display = local
            .map(|path| AssetSource::LocalFile {
                path: path.to_string_lossy().into_owned(),
            })
            .or(thumb);
        let image = display
            .map(|source| {
                let image = Image::new(source, CacheOption::BySize);
                if viewer.crop {
                    image.cover().finish()
                } else {
                    image.contain().finish()
                }
            })
            .unwrap_or_else(|| Align::new(self.content_icon(UiIcon::Image, 42., p.text3)).finish());
        let image = if viewer.crop {
            let dimensions = self
                .selected
                .as_ref()
                .and_then(|_| {
                    let size = self.cached_device_metrics().screen_size;
                    let (w, h) = size.split_once('×')?;
                    Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?))
                })
                .filter(|(w, h)| *w > 0 && *h > 0);
            let ratio = dimensions
                .map(|(w, h)| w as f32 / h as f32)
                .unwrap_or(9. / 20.);
            let available_height = (self.workspace.viewport.y() - 260.).max(64.);
            let width =
                (available_height * ratio).min((self.workspace.viewport.x() - S6 * 2.).max(32.));
            info.push(
                dimensions
                    .map(|(w, h)| format!("手机裁切 {w} × {h}"))
                    .unwrap_or_else(|| "手机裁切参考 9:20".into()),
            );
            Align::new(
                ConstrainedBox::new(image)
                    .with_width(width)
                    .with_height(width / ratio)
                    .finish(),
            )
            .finish()
        } else {
            image
        };
        let header = self.between(
            self.vstack(
                S1,
                vec![
                    self.heading(title),
                    self.line(info.join(" · "), CAPTION, p.text2),
                ],
            ),
            self.button_icon(
                "wallpaper-preview-close",
                "关闭预览",
                UiIcon::Close,
                Action::Wallpaper(WallpaperAction::Close),
                Btn::Secondary,
            ),
        );
        let navigation = self.bounded_wrap(vec![
            self.button_icon(
                "wallpaper-preview-prev",
                "上一张",
                UiIcon::ArrowLeft,
                Action::Wallpaper(WallpaperAction::Step(-1)),
                Btn::Secondary,
            ),
            self.mono(
                format!("{} / {}", viewer.index + 1, viewer.photos.len()),
                CAPTION,
                p.text2,
            ),
            self.button_icon(
                "wallpaper-preview-next",
                "下一张",
                UiIcon::ArrowRight,
                Action::Wallpaper(WallpaperAction::Step(1)),
                Btn::Secondary,
            ),
            self.segmented(
                "wallpaper-preview-fit",
                vec![
                    (
                        "完整图片".into(),
                        !viewer.crop,
                        Action::Wallpaper(WallpaperAction::Crop(false)),
                    ),
                    (
                        "手机裁切".into(),
                        viewer.crop,
                        Action::Wallpaper(WallpaperAction::Crop(true)),
                    ),
                ],
            ),
        ]);
        let mut credits = vec![self.button(
            "wallpaper-credit",
            "作品来源",
            Action::StudioOpenUrl(source.into()),
            Btn::Ghost,
        )];
        if let Photo::Online(photo) = photo {
            credits.push(self.button(
                "wallpaper-license",
                license,
                Action::StudioOpenUrl(photo.license_url.clone()),
                Btn::Ghost,
            ));
        } else {
            credits.push(self.line(license, CAPTION, p.text2));
        }
        let status = match original {
            Some(Original::Failed(error)) => {
                controls.push(self.button(
                    "wallpaper-load-retry",
                    "重试",
                    Action::Wallpaper(WallpaperAction::Retry),
                    Btn::Secondary,
                ));
                format!("原图载入失败 · {error}")
            }
            Some(Original::Ready(_)) => {
                if self.selected.is_some() {
                    "在手机的 StepX伴侣中调整取景，再选择主屏幕或锁屏。".into()
                } else {
                    "连接手机后可将这张图片设为壁纸。".into()
                }
            }
            _ => "正在载入原图…".into(),
        };
        if self.selected.is_none() {
            controls.push(self.button_icon(
                "wallpaper-preview-connect",
                "连接手机",
                UiIcon::Smartphone,
                Action::Page(super::Page::Connect),
                Btn::Secondary,
            ));
        }
        controls.push(if local.is_some() {
            self.button_icon(
                "wallpaper-save",
                "另存到电脑",
                UiIcon::Download,
                Action::Wallpaper(WallpaperAction::Save),
                Btn::Secondary,
            )
        } else {
            self.disabled_button("另存到电脑")
        });
        if local.is_some() && self.selected.is_some() {
            controls.push(self.wallpaper_phone_button(
                "wallpaper-apply",
                "发到手机预览",
                WallpaperAction::Apply,
                Btn::Primary,
            ));
        }
        let status = if self.wallpaper_job.upgrade().is_some() {
            "正在发送原图…".into()
        } else {
            status
        };
        let status = self
            .wallpapers
            .save_notice
            .as_ref()
            .filter(|(id, _)| id == &key)
            .map(|(_, message)| message.as_str())
            .unwrap_or(&status);
        let content = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(S2)
            .with_child(header)
            .with_child(navigation)
            .with_child(
                Expanded::new(
                    1.,
                    Container::new(image)
                        .with_background_color(p.bg)
                        .with_corner_radius(CornerRadius::with_all(Radius::Pixels(R_PANEL)))
                        .finish(),
                )
                .finish(),
            )
            .with_child(self.bounded_wrap(credits.into_iter().chain(controls).collect()))
            .with_child(self.text(status, CAPTION, p.text2))
            .finish();
        Some(
            Container::new(content)
                .with_uniform_padding(S5)
                .with_background_color(p.surface)
                .finish(),
        )
    }

    fn wallpaper_grid(&self, cards: Vec<El>) -> El {
        let width = self.workspace.viewport.x() - SIDEBAR_W - S6;
        let columns = ((width / 210.) as usize).clamp(1, 5);
        let mut rows = Vec::new();
        let mut cards = cards.into_iter();
        while cards.len() > 0 {
            let mut row: Vec<_> = cards
                .by_ref()
                .take(columns)
                .map(|card| Expanded::new(1., card).finish())
                .collect();
            row.resize_with(columns, || {
                Expanded::new(1., Empty::new().finish()).finish()
            });
            rows.push(self.hstack(S3, row));
        }
        self.vstack(S3, rows)
    }

    fn wallpaper_card(
        &self,
        photo: &Photo,
        title: &str,
        author: &str,
        thumb: Option<AssetSource>,
        thumbnail_state: Option<&str>,
    ) -> El {
        let p = self.p();
        let id = photo.key();
        let target = super::super::context_menu::Target::Wallpaper(photo.clone());
        let menu = target.clone();
        let more = Hoverable::new(
            self.mouse_state(format!("wallpaper-more-{id}")),
            move |mouse| {
                Container::new(self.content_icon(UiIcon::MoreHorizontal, 18., p.text2))
                    .with_uniform_padding(5.)
                    .with_background_color(if mouse.is_mouse_over_element() {
                        p.hover
                    } else {
                        p.bg
                    })
                    .finish()
            },
        )
        .with_cursor(Cursor::PointingHand)
        .on_click(move |ctx, _, at| {
            ctx.dispatch_typed_action(Action::ContextOpen(menu.clone(), at))
        })
        .finish();
        let image = thumb
            .map(|src| {
                Image::new(src, CacheOption::BySize)
                    .cover()
                    .with_corner_radius(CornerRadius::with_all(Radius::Pixels(R_CONTROL)))
                    .finish()
            })
            .unwrap_or_else(|| Align::new(self.content_icon(UiIcon::Image, 30., p.text3)).finish());
        let mut rows = vec![
            Clipped::new(ConstrainedBox::new(image).with_height(128.).finish()).finish(),
            self.between(
                Expanded::new(1., self.line(title, HEADING, p.text)).finish(),
                more,
            ),
            self.line(author, CAPTION, p.text2),
        ];
        if let Some(state) = thumbnail_state {
            rows.push(self.line(state, CAPTION, p.text3));
        }
        let card = self.vstack(S1, rows);
        self.hover_panel_interactive(
            format!("wallpaper-card-{id}"),
            card,
            Some(Action::Wallpaper(WallpaperAction::Open(
                photo.clone(),
                Quick::Preview,
            ))),
            None,
            Some(target),
        )
    }

    fn personal_wallpapers(&self) -> El {
        let p = self.p();
        let photo_actions = self.bounded_wrap(vec![
            self.button_icon(
                "wallpaper-local",
                "选择电脑照片",
                UiIcon::Folder,
                Action::Wallpaper(WallpaperAction::ChoosePhoto),
                Btn::Secondary,
            ),
            self.wallpaper_phone_button(
                "wallpaper-gallery",
                "打开手机相册",
                WallpaperAction::Gallery,
                Btn::Secondary,
            ),
        ]);
        let mut photos = vec![
            self.section_heading(UiIcon::Camera, "自己的照片"),
            photo_actions,
        ];
        if let Some(photo) = &self.wallpaper_photo {
            let path = &photo.path;
            let mut preview = Vec::new();
            if photo.desktop_preview {
                let image = Image::new(
                    AssetSource::LocalFile {
                        path: path.to_string_lossy().into_owned(),
                    },
                    CacheOption::BySize,
                )
                .contain()
                .finish();
                preview.push(
                    ConstrainedBox::new(image)
                        .with_width(92.)
                        .with_height(120.)
                        .finish(),
                );
            }
            let mut details = vec![self.line(
                path.file_name().unwrap_or_default().to_string_lossy(),
                BODY,
                p.text,
            )];
            if !photo.desktop_preview {
                details.push(self.text("此原图可在手机预览。", CAPTION, p.text2));
            }
            details.push(self.bounded_wrap(vec![
                self.wallpaper_preview_button("wallpaper-use-local", path),
            ]));
            preview.push(Expanded::new(1., self.vstack(S2, details)).finish());
            photos.push(self.hstack(S3, preview));
        }
        let generate = if self.selected.is_none() {
            self.button(
                "wallpaper-ai-connect",
                "连接手机后生成",
                Action::Page(super::Page::Connect),
                Btn::Secondary,
            )
        } else if self.fields[F_WALLPAPER_PROMPT].text.trim().is_empty() {
            self.disabled_button("生成壁纸")
        } else {
            self.button_icon(
                "wallpaper-generate",
                "生成壁纸",
                UiIcon::Sparkles,
                Action::Workspace(WorkspaceAction::GenerateWallpaper),
                Btn::Primary,
            )
        };
        let mut parts = vec![self.section_heading(
            UiIcon::Star,
            &format!("我的收藏 · {} 张", self.wallpapers.visible.len()),
        )];
        if self.wallpapers.visible.is_empty() {
            parts.push(self.text(
                "在作品的「更多」或大图预览中点收藏，即可在这里找到。",
                BODY,
                p.text2,
            ));
        } else {
            parts.push(self.wallpaper_grid(self.wallpaper_tiles()));
            if self.wallpapers.pages() > 1 {
                parts.push(self.wallpaper_pager("favorites"));
            }
        }
        parts.extend(vec![
            self.panel(photos),
            self.panel(vec![
                self.section_heading(UiIcon::Sparkles, "用 Amoo 生成"),
                self.input(F_WALLPAPER_PROMPT, "描述画面、色彩和风格", None),
                self.bounded_wrap(vec![generate]),
            ]),
        ]);
        self.vstack(S4, parts)
    }
}
