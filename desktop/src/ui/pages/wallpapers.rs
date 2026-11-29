use super::super::wallpaper_state::{Original, Photo, WallpaperTab};
use super::super::{
    icons::UiIcon, theme::*, widgets::*, Action, Companion, WallpaperAction, WorkspaceAction,
    F_WALLPAPER_PROMPT,
};
use facloud_ui::{assets::asset_cache::AssetSource, elements::*};
use std::path::Path;
use stepx_companion::wallpapers::CATALOG;

impl Companion {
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
                "我的壁纸",
                tab == WallpaperTab::Personal,
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Personal)),
            ),
        ]);
        let body = match tab {
            WallpaperTab::Featured => self.wallpaper_catalog_page(),
            WallpaperTab::Online => self.wallpaper_online_page(),
            WallpaperTab::Personal => self.personal_wallpapers(),
        };
        self.vstack(S4, vec![tabs, body])
    }

    fn wallpaper_catalog_page(&self) -> El {
        let cards = CATALOG
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                self.wallpaper_card(
                    entry.id,
                    entry.title,
                    entry.author,
                    Some(AssetSource::Bundled { path: entry.id }),
                    index,
                )
            })
            .collect();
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
            self.section_heading(UiIcon::Image, "CalyxOS 壁纸图库"),
            if state.loading_page.is_some() {
                self.line("正在载入…", CAPTION, p.text2)
            } else {
                self.button_icon(
                    "wallpaper-feed-refresh",
                    "刷新图库",
                    UiIcon::Refresh,
                    Action::Wallpaper(WallpaperAction::Refresh),
                    Btn::Secondary,
                )
            },
        )];
        if let Some(message) = &state.error {
            sections.push(self.text(format!("图库载入失败 · {message}"), CAPTION, p.text2));
        }
        if let Some(feed) = &state.feed {
            if feed.cached {
                sections.push(self.text("正在浏览上次缓存的图库。", CAPTION, p.text2));
            }
            if feed.photos.is_empty() {
                sections.push(self.text("这一页暂无壁纸。", BODY, p.text2));
            } else {
                let cards =
                    feed.photos
                        .iter()
                        .enumerate()
                        .map(|(i, photo)| {
                            let src = state.thumbnails.get(&photo.id).map(|path| {
                                AssetSource::LocalFile {
                                    path: path.to_string_lossy().into_owned(),
                                }
                            });
                            self.wallpaper_card(&photo.id, &photo.title, &photo.artist, src, i)
                        })
                        .collect();
                sections.push(self.wallpaper_grid(cards));
            }
            let mut pages = vec![];
            if state.page > 1 {
                pages.push(self.button_icon(
                    "wallpaper-feed-prev",
                    "上一页",
                    UiIcon::ArrowLeft,
                    Action::Wallpaper(WallpaperAction::FeedPage(state.page - 1)),
                    Btn::Secondary,
                ));
            }
            pages.push(self.line(format!("第 {} 页", state.page), CAPTION, p.text2));
            if feed.has_more {
                pages.push(self.button_icon(
                    "wallpaper-feed-next",
                    "下一页",
                    UiIcon::ArrowRight,
                    Action::Wallpaper(WallpaperAction::FeedPage(state.page + 1)),
                    Btn::Secondary,
                ));
            }
            sections.push(self.bounded_wrap(pages));
        } else {
            sections.push(self.bounded_wrap(vec![self.button(
                "wallpaper-feed-offline",
                "浏览离线精选",
                Action::Wallpaper(WallpaperAction::Tab(WallpaperTab::Featured)),
                Btn::Secondary,
            )]));
        }
        self.vstack(S3, sections)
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
                photo.artist.as_str(),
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
        let mut controls = Vec::new();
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
                    "首次使用，请在手机确认安装「StepX 壁纸」，再选择桌面或锁屏。".into()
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
        controls.push(if local.is_some() && self.selected.is_some() {
            self.button_icon(
                "wallpaper-apply",
                "设为手机壁纸",
                UiIcon::Smartphone,
                Action::Wallpaper(WallpaperAction::Apply),
                Btn::Primary,
            )
        } else {
            self.disabled_button("设为手机壁纸")
        });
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
            .with_child(self.between(self.wrap(credits), self.wrap(controls)))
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
        id: &str,
        title: &str,
        author: &str,
        thumb: Option<AssetSource>,
        index: usize,
    ) -> El {
        let p = self.p();
        let image = thumb
            .map(|src| {
                Image::new(src, CacheOption::BySize)
                    .cover()
                    .with_corner_radius(CornerRadius::with_all(Radius::Pixels(R_CONTROL)))
                    .finish()
            })
            .unwrap_or_else(|| Align::new(self.content_icon(UiIcon::Image, 30., p.text3)).finish());
        let card = self.vstack(
            S1,
            vec![
                ConstrainedBox::new(image).with_height(128.).finish(),
                self.between(
                    self.heading(title),
                    self.content_icon(UiIcon::Maximize, 15., p.text3),
                ),
                self.line(author, CAPTION, p.text2),
            ],
        );
        self.hover_panel_interactive(
            format!("wallpaper-card-{id}"),
            card,
            Some(Action::Wallpaper(WallpaperAction::Preview(index))),
            None,
            None,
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
            self.button_icon(
                "wallpaper-gallery",
                "打开手机相册",
                UiIcon::Image,
                Action::Wallpaper(WallpaperAction::Gallery),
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
        let live = self.panel(vec![
            self.section_heading(UiIcon::Play, "动态壁纸"),
            self.text(
                "极光山峦随时间变化，切到其他应用时暂停绘制。",
                CAPTION,
                p.text2,
            ),
            self.bounded_wrap(vec![self.button(
                "wallpaper-live",
                "预览极光山峦",
                Action::Wallpaper(WallpaperAction::Live),
                Btn::Secondary,
            )]),
        ]);
        let generate = if self.fields[F_WALLPAPER_PROMPT].text.trim().is_empty() {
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
        let mut sections = vec![
            self.text(
                "首次使用，请在手机确认安装「StepX 壁纸」。",
                CAPTION,
                p.text2,
            ),
            self.responsive_columns(
                590.,
                S3,
                S3,
                CrossAxisAlignment::Start,
                vec![(1., self.panel(photos)), (1., live)],
            ),
            self.panel(vec![
                self.section_heading(UiIcon::Sparkles, "用 Amoo 生成"),
                self.input(F_WALLPAPER_PROMPT, "描述画面、色彩和风格", None),
                self.bounded_wrap(vec![generate]),
            ]),
        ];
        if self.selected.is_none() {
            sections.insert(
                0,
                self.between(
                    self.text(
                        "连接手机后可预览裁剪效果、应用壁纸或使用 Amoo 生图。",
                        CAPTION,
                        p.text2,
                    ),
                    self.button(
                        "wallpaper-connect",
                        "连接手机",
                        Action::Page(super::Page::Connect),
                        Btn::Secondary,
                    ),
                ),
            );
        }
        self.vstack(S4, sections)
    }
}
