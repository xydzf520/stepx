use super::{widgets::cached_is_file, Companion, Outcome, Page};
use facloud_ui::{TypedActionView, ViewContext};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use stepx_companion::{
    file_dialog::{DialogKind, FileDialog},
    wallpaper_feed::{self, FeedPhoto},
    wallpapers::{self, Launch, CATALOG},
};

pub(super) struct SelectedPhoto {
    pub path: PathBuf,
    pub desktop_preview: bool,
}

impl SelectedPhoto {
    fn load(path: PathBuf) -> anyhow::Result<Self> {
        let metadata = fs::metadata(&path)?;
        anyhow::ensure!(
            metadata.is_file() && (1..=wallpapers::MAX_PHOTO_BYTES).contains(&metadata.len()),
            "请选择不超过 64 MiB 的照片"
        );
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let desktop_preview = match extension.as_str() {
            // Android's ImageDecoder handles HEIF and AVIF when supported by the phone.
            "heic" | "heif" | "avif" => {
                let mut header = [0; 12];
                fs::File::open(&path)?.read_exact(&mut header)?;
                anyhow::ensure!(&header[4..8] == b"ftyp", "照片与 HEIF/AVIF 格式不符");
                false
            }
            "png" | "jpg" | "jpeg" | "webp" => {
                let (width, height) = image::ImageReader::open(&path)?
                    .with_guessed_format()?
                    .into_dimensions()?;
                anyhow::ensure!(width > 0 && height > 0, "无法读取照片尺寸");
                u64::from(width) * u64::from(height) <= 32_000_000
            }
            _ => anyhow::bail!("请选择 JPEG、PNG、WebP、HEIC、HEIF 或 AVIF 照片"),
        };
        Ok(Self {
            path,
            desktop_preview,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum WallpaperTab {
    #[default]
    Online,
    Featured,
    Dynamic,
    Personal,
}

impl WallpaperTab {
    pub(super) fn from_arg(value: &str) -> Option<Self> {
        match value {
            "featured" => Some(Self::Featured),
            "online" => Some(Self::Online),
            "dynamic" => Some(Self::Dynamic),
            "personal" => Some(Self::Personal),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LiveWallpaper {
    #[default]
    Aurora,
    TimeOfDay,
}

#[derive(Clone, Debug)]
pub(super) enum Photo {
    Featured(usize),
    Online(FeedPhoto),
}

impl Photo {
    pub fn source(&self) -> &str {
        match self {
            Self::Featured(_) => "https://github.com/elementary/wallpapers",
            Self::Online(p) => &p.source_url,
        }
    }
    pub fn key(&self) -> String {
        match self {
            Self::Featured(i) => CATALOG[*i].id.to_owned(),
            Self::Online(photo) => photo.id.clone(),
        }
    }
}

pub(super) enum Original {
    Loading,
    Ready(PathBuf),
    Failed(String),
}

pub(super) struct Preview {
    // Keep the set the user opened even if a catalog refresh finishes behind the viewer.
    pub photos: Vec<Photo>,
    pub index: usize,
    pub crop: bool,
}

impl Preview {
    fn advance(&mut self, direction: i32) {
        self.index = (self.index as i64 + i64::from(direction)).rem_euclid(self.photos.len() as i64)
            as usize;
    }
}

#[derive(Default)]
pub(super) struct Browser {
    pub tab: WallpaperTab,
    pub live: LiveWallpaper,
    pub viewer: Option<Preview>,
    pub originals: HashMap<String, Original>,
    pub thumbnails: HashMap<String, PathBuf>,
    pub thumbnail_errors: HashMap<String, String>,
    catalog: Vec<FeedPhoto>,
    pub visible: Vec<Photo>,
    pub page: usize,
    pub category: Option<&'static str>,
    pub provider: Option<&'static str>,
    pub favorites: BTreeSet<String>,
    pub refreshing: bool,
    initialized: bool,
    pending: Option<(String, Quick)>,
    pub error: Option<String>,
    pub save_notice: Option<(String, String)>,
    generation: u64,
}

impl Browser {
    pub(super) fn initial() -> Self {
        let tab = std::env::args()
            .skip_while(|arg| arg != "--wallpaper-tab")
            .nth(1)
            .and_then(|arg| WallpaperTab::from_arg(&arg))
            .unwrap_or_default();
        let path = Self::favorites_path();
        let favorites = fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self {
            tab,
            favorites,
            ..Self::default()
        }
    }

    fn favorites_path() -> PathBuf {
        stepx_companion::settings::path().with_file_name("wallpaper-favorites.json")
    }

    fn toggle_favorite(&mut self, id: &str) -> anyhow::Result<()> {
        use std::io::Write;
        let mut next = self.favorites.clone();
        if !next.remove(id) {
            next.insert(id.to_owned());
        }
        let path = Self::favorites_path();
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec(&next)?)?;
        file.persist(&path)?;
        self.favorites = next;
        Ok(())
    }

    pub fn has_uncategorized(&self) -> bool {
        self.catalog.iter().any(|p| p.category() == "其他")
    }

    pub const PAGE_SIZE: usize = 12;
    pub fn pages(&self) -> usize {
        self.visible.len().div_ceil(Self::PAGE_SIZE).max(1)
    }
    pub fn page_items(&self) -> impl Iterator<Item = &Photo> {
        self.visible
            .iter()
            .skip(self.page.saturating_sub(1) * Self::PAGE_SIZE)
            .take(Self::PAGE_SIZE)
    }
    fn select_items(&mut self) {
        self.visible = match self.tab {
            WallpaperTab::Featured => (0..CATALOG.len()).map(Photo::Featured).collect(),
            WallpaperTab::Dynamic => Vec::new(),
            WallpaperTab::Online => self
                .catalog
                .iter()
                .filter(|p| {
                    self.category.is_none_or(|v| v == p.category())
                        && self.provider.is_none_or(|v| v == p.provider())
                })
                .cloned()
                .map(Photo::Online)
                .collect(),
            WallpaperTab::Personal => (0..CATALOG.len())
                .map(Photo::Featured)
                .chain(
                    self.catalog
                        .iter()
                        .filter(|p| self.favorites.contains(&p.id))
                        .cloned()
                        .map(Photo::Online),
                )
                .filter(|p| self.favorites.contains(&p.key()))
                .collect(),
        };
        self.page = self.page.clamp(1, self.pages());
    }

    pub fn active_original(&self) -> Option<&Original> {
        let viewer = self.viewer.as_ref()?;
        self.originals.get(&viewer.photos[viewer.index].key())
    }
}

fn save_wallpaper_copy(source: &Path, destination: &Path) -> anyhow::Result<String> {
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow::anyhow!("目标目录无效"))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    std::io::copy(&mut fs::File::open(source)?, &mut file)?;
    file.persist_noclobber(destination).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            anyhow::anyhow!("同名文件已存在，请选择新名称保存")
        } else {
            e.error.into()
        }
    })?;
    Ok(format!("原图已保存到 {}", destination.display()))
}

#[derive(Clone, Debug)]
pub(super) enum Quick {
    Preview,
    Save,
    Phone,
}

#[derive(Clone, Debug)]
pub(super) enum WallpaperAction {
    ChoosePhoto,
    Local(PathBuf),
    Gallery,
    Tab(WallpaperTab),
    ViewLive(LiveWallpaper),
    SelectLive(LiveWallpaper),
    FeedPage(usize),
    Category(Option<&'static str>),
    Provider(Option<&'static str>),
    Favorite(String),
    Open(Photo, Quick),
    Refresh,
    Step(i32),
    Crop(bool),
    Retry,
    RetryThumbnail(String),
    Apply,
    Save,
    Close,
    OpenLive,
    Home,
}

impl Companion {
    pub(super) fn auto_load_wallpaper_feed(&mut self, ctx: &mut ViewContext<Self>) {
        if self.page != Page::Wallpapers || self.wallpapers.initialized {
            return;
        }
        self.wallpapers.initialized = true;
        self.wallpapers.catalog = wallpaper_feed::local_catalog(&wallpaper_feed::cache_dir());
        self.update_wallpaper_grid(ctx);
        self.refresh_wallpaper_catalog(ctx);
    }

    fn refresh_wallpaper_catalog(&mut self, ctx: &mut ViewContext<Self>) {
        if self.wallpapers.refreshing {
            return;
        }
        self.wallpapers.refreshing = true;
        self.wallpapers.error = None;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(wallpaper_feed::refresh_catalog(&wallpaper_feed::cache_dir()));
        });
        ctx.spawn(async move { rx.recv().await }, move |me, reply, ctx| {
            me.wallpapers.refreshing = false;
            match reply.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(update) => {
                    me.wallpapers.catalog = update.photos;
                    me.wallpapers.error = if update.errors.is_empty() {
                        None
                    } else {
                        Some(format!(
                            "{} 暂未更新，已保留可浏览的目录。",
                            update.errors.join("、")
                        ))
                    };
                    me.update_wallpaper_grid(ctx);
                }
                Err(_) => {
                    me.wallpapers.error = Some("在线图库更新失败，已保留可浏览的目录。".into())
                }
            }
            ctx.notify();
        });
    }

    fn update_wallpaper_grid(&mut self, ctx: &mut ViewContext<Self>) {
        self.wallpapers.select_items();
        self.wallpapers.generation += 1;
        let mut queues = [VecDeque::new(), VecDeque::new(), VecDeque::new()];
        let photos = self.wallpapers.page_items().filter_map(|p| match p {
            Photo::Online(p) => Some(p),
            _ => None,
        });
        for (i, photo) in photos
            .filter(|photo| {
                !self
                    .wallpapers
                    .thumbnails
                    .get(&photo.id)
                    .is_some_and(|path| cached_is_file(path))
                    && !self.wallpapers.thumbnail_errors.contains_key(&photo.id)
            })
            .enumerate()
        {
            queues[i % 3].push_back(photo.clone());
        }
        for queue in queues {
            self.load_wallpaper_thumbnails(self.wallpapers.generation, queue, ctx);
        }
    }

    fn load_wallpaper_thumbnails(
        &mut self,
        generation: u64,
        mut queue: VecDeque<FeedPhoto>,
        ctx: &mut ViewContext<Self>,
    ) {
        if generation != self.wallpapers.generation {
            return;
        }
        let Some(photo) = queue.pop_front() else {
            return;
        };
        let id = photo.id.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(wallpaper_feed::thumbnail(
                &photo,
                &wallpaper_feed::cache_dir(),
            ));
        });
        ctx.spawn(async move { rx.recv().await }, move |me, result, ctx| {
            match result.map_err(anyhow::Error::from).and_then(|result| result) {
                Ok(path) => {
                    me.wallpapers.thumbnail_errors.remove(&id);
                    me.wallpapers.thumbnails.insert(id, path);
                }
                Err(error) => {
                    me.wallpapers.thumbnails.remove(&id);
                    me.wallpapers
                        .thumbnail_errors
                        .insert(id, error.to_string());
                }
            }
            ctx.notify();
            me.load_wallpaper_thumbnails(generation, queue, ctx);
        });
    }

    fn load_wallpaper_original(&mut self, retry: bool, ctx: &mut ViewContext<Self>) {
        let Some(viewer) = &self.wallpapers.viewer else {
            return;
        };
        let photo = viewer.photos[viewer.index].clone();
        let key = photo.key();
        match self.wallpapers.originals.get(&key) {
            Some(Original::Loading) => return,
            Some(Original::Ready(path)) if cached_is_file(path) => return,
            Some(Original::Failed(_)) if !retry => return,
            _ => {}
        }
        self.wallpapers
            .originals
            .insert(key.clone(), Original::Loading);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = match photo {
                Photo::Featured(i) => wallpapers::catalog_original(CATALOG[i].id),
                Photo::Online(photo) => {
                    wallpaper_feed::original(&photo, &wallpaper_feed::cache_dir())
                }
            };
            let _ = tx.send_blocking(result);
        });
        ctx.spawn(async move { rx.recv().await }, move |me, result, ctx| {
            let state = match result
                .map_err(anyhow::Error::from)
                .and_then(|result| result)
            {
                Ok(path) => Original::Ready(path),
                Err(error) => Original::Failed(error.to_string()),
            };
            me.wallpapers.originals.insert(key.clone(), state);
            me.finish_wallpaper_quick(&key, ctx);
            ctx.notify();
        });
    }

    fn finish_wallpaper_quick(&mut self, key: &str, ctx: &mut ViewContext<Self>) {
        if self.page != Page::Wallpapers
            || !self
                .wallpapers
                .viewer
                .as_ref()
                .is_some_and(|v| v.photos[v.index].key() == key)
            || !self
                .wallpapers
                .pending
                .as_ref()
                .is_some_and(|(k, _)| k == key)
            || !matches!(self.wallpapers.active_original(), Some(Original::Ready(_)))
        {
            return;
        }
        match self.wallpapers.pending.take().map(|(_, action)| action) {
            Some(Quick::Save) => self.handle_wallpaper(WallpaperAction::Save, ctx),
            Some(Quick::Phone) => self.handle_wallpaper(WallpaperAction::Apply, ctx),
            _ => {}
        }
    }

    pub(super) fn handle_wallpaper(
        &mut self,
        action: WallpaperAction,
        ctx: &mut ViewContext<Self>,
    ) {
        let action = match action {
            WallpaperAction::ViewLive(effect) => {
                self.wallpapers.tab = WallpaperTab::Dynamic;
                self.wallpapers.live = effect;
                self.wallpapers.viewer = None;
                self.handle_action(&super::Action::Page(Page::Wallpapers), ctx);
                self.scroll = Default::default();
                ctx.notify();
                return;
            }
            WallpaperAction::SelectLive(effect) => {
                self.wallpapers.live = effect;
                return;
            }
            WallpaperAction::Tab(tab) => {
                if self.wallpapers.tab == tab {
                    return;
                }
                self.wallpapers.tab = tab;
                self.wallpapers.viewer = None;
                self.focus = None;
                self.scroll = Default::default();
                self.trigger_subtab_switch();
                self.wallpapers.page = 1;
                self.update_wallpaper_grid(ctx);
                return;
            }
            WallpaperAction::Refresh => {
                self.wallpapers.thumbnail_errors.clear();
                self.refresh_wallpaper_catalog(ctx);
                return;
            }
            WallpaperAction::RetryThumbnail(id) => {
                self.wallpapers.thumbnail_errors.remove(&id);
                self.update_wallpaper_grid(ctx);
                return;
            }
            WallpaperAction::FeedPage(page) => {
                self.wallpapers.page = page.clamp(1, self.wallpapers.pages());
                self.update_wallpaper_grid(ctx);
                self.scroll = Default::default();
                return;
            }
            WallpaperAction::Category(category) => {
                self.wallpapers.category = category;
                self.wallpapers.page = 1;
                self.update_wallpaper_grid(ctx);
                return;
            }
            WallpaperAction::Provider(provider) => {
                self.wallpapers.provider = provider;
                self.wallpapers.page = 1;
                self.update_wallpaper_grid(ctx);
                return;
            }
            WallpaperAction::Favorite(key) => {
                match self.wallpapers.toggle_favorite(&key) {
                    Ok(()) => {
                        self.status = if self.wallpapers.favorites.contains(&key) {
                            "已加入「我的壁纸」"
                        } else {
                            "已取消收藏"
                        }
                        .into();
                        self.error = false;
                        if self.wallpapers.tab == WallpaperTab::Personal {
                            self.update_wallpaper_grid(ctx);
                        }
                    }
                    Err(e) => {
                        self.error = true;
                        self.status = format!("收藏未保存 · {e}");
                    }
                }
                return;
            }
            WallpaperAction::Open(photo, quick) => {
                let key = photo.key();
                let (photos, index) =
                    match self.wallpapers.visible.iter().position(|p| p.key() == key) {
                        Some(i) => (self.wallpapers.visible.clone(), i),
                        None => (vec![photo], 0),
                    };
                self.focus = None;
                self.wallpapers.save_notice = None;
                self.wallpapers.pending = Some((key.clone(), quick));
                self.wallpapers.viewer = Some(Preview {
                    photos,
                    index,
                    crop: false,
                });
                self.load_wallpaper_original(true, ctx);
                self.finish_wallpaper_quick(&key, ctx);
                return;
            }
            WallpaperAction::Step(direction) => {
                self.wallpapers.pending = None;
                if let Some(viewer) = &mut self.wallpapers.viewer {
                    viewer.advance(direction);
                    self.load_wallpaper_original(false, ctx);
                }
                return;
            }
            WallpaperAction::Retry => {
                self.load_wallpaper_original(true, ctx);
                return;
            }
            WallpaperAction::Crop(enabled) => {
                if let Some(viewer) = &mut self.wallpapers.viewer {
                    viewer.crop = enabled;
                }
                return;
            }
            WallpaperAction::Close => {
                self.wallpapers.viewer = None;
                return;
            }
            WallpaperAction::Save => {
                let Some(viewer) = &self.wallpapers.viewer else {
                    return;
                };
                let photo = &viewer.photos[viewer.index];
                let key = photo.key();
                let Some(Original::Ready(path)) = self.wallpapers.active_original() else {
                    return;
                };
                let source = path.clone();
                let title = match photo {
                    Photo::Featured(i) => CATALOG[*i].title,
                    Photo::Online(photo) => &photo.title,
                };
                let name: String = title
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '-' || *c == ' ')
                    .take(64)
                    .collect();
                let name = if name.trim().is_empty() {
                    "wallpaper"
                } else {
                    name.trim()
                };
                let extension = source
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or("jpg");
                self.choose_path(
                    FileDialog::new()
                        .set_title("保存壁纸原图")
                        .set_filename(&format!("{name}.{extension}"))
                        .set_location(&stepx_companion::settings::downloads()),
                    DialogKind::SaveFile,
                    move |_, destination, ctx| {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let result = save_wallpaper_copy(&source, &destination);
                            let _ = tx.send_blocking(result);
                        });
                        ctx.spawn(async move { rx.recv().await }, move |app, result, ctx| {
                            let message = match result.map_err(anyhow::Error::from).and_then(|r| r)
                            {
                                Ok(message) => message,
                                Err(error) => format!("保存失败 · {error}"),
                            };
                            app.wallpapers.save_notice = Some((key, message));
                            ctx.notify();
                        });
                        Ok(())
                    },
                );
                return;
            }
            WallpaperAction::Apply => {
                let Some(Original::Ready(path)) = self.wallpapers.active_original() else {
                    return;
                };
                let action = WallpaperAction::Local(path.clone());
                action
            }
            action => action,
        };
        if matches!(action, WallpaperAction::ChoosePhoto) {
            self.choose_path(
                FileDialog::new().set_title("选择电脑照片").add_filter(
                    "照片",
                    &[
                        "jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "JPG", "JPEG", "PNG",
                        "WEBP", "HEIC", "HEIF", "AVIF",
                    ],
                ),
                DialogKind::OpenFile,
                |app, path, _| {
                    app.wallpaper_photo = Some(SelectedPhoto::load(path)?);
                    app.error = false;
                    app.status = "已选择电脑照片".into();
                    Ok(())
                },
            );
            return;
        }
        if self.selected.is_none() {
            self.status = "请先连接手机，再打开壁纸预览".into();
            self.error = true;
            return;
        }
        if self.wallpaper_job.upgrade().is_some() {
            self.status = "正在打开手机壁纸预览…".into();
            return;
        }
        // The worker also drops this token on early transport or launch errors.
        let job = Arc::new(());
        self.wallpaper_job = Arc::downgrade(&job);
        let effect = self.wallpapers.live;
        let label = match action {
            WallpaperAction::Local(_) => "正在发送原图…",
            WallpaperAction::Gallery => "正在打开手机相册…",
            WallpaperAction::Home => "正在打开手机壁纸库…",
            _ => "正在打开动态壁纸预览…",
        };
        self.with_device(label, move |adb, device| {
            let _job = job;
            let (launch, notice) = match &action {
                WallpaperAction::Local(path) => (
                    Launch::Local(path),
                    "原图已发送，请在手机调整取景和应用位置",
                ),
                WallpaperAction::Gallery => (Launch::Gallery, "请在手机选择照片"),
                WallpaperAction::OpenLive if effect == LiveWallpaper::TimeOfDay => {
                    return Ok(Outcome::Notice(stepx_companion::wallpaper::enable_live(
                        adb, &device,
                    )?));
                }
                WallpaperAction::OpenLive => (
                    Launch::Live,
                    "已在手机发起「极光山峦」预览。请在手机查看并确认",
                ),
                WallpaperAction::Home => (Launch::Home, "已在手机打开 StepX 壁纸库"),
                _ => unreachable!("desktop actions return before device dispatch"),
            };
            wallpapers::open(adb, &device.transport, launch)?;
            Ok(Outcome::Notice(notice.into()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_before_paging_and_clamp_the_page_after_a_favorite_is_removed() {
        let cache = tempfile::tempdir().unwrap();
        let mut browser = Browser {
            catalog: stepx_companion::wallpaper_feed::local_catalog(cache.path()),
            tab: WallpaperTab::Online,
            provider: Some("KDE Plasma"),
            page: usize::MAX,
            ..Default::default()
        };
        browser.select_items();
        assert_eq!(browser.visible.len(), 13);
        assert_eq!(browser.page, 2);
        assert_eq!(browser.page_items().count(), 1);
        browser.favorites = browser.visible.iter().map(Photo::key).collect();
        browser.tab = WallpaperTab::Personal;
        browser.select_items();
        let last = browser.page_items().next().unwrap().key();
        browser.favorites.remove(&last);
        browser.select_items();
        assert_eq!(browser.page, 1);
        assert_eq!(browser.page_items().count(), Browser::PAGE_SIZE);
    }

    #[test]
    fn wallpaper_viewer_tracks_the_selected_photo_when_downloads_finish_out_of_order() {
        let mut browser = Browser {
            viewer: Some(Preview {
                photos: vec![Photo::Featured(0), Photo::Featured(1)],
                index: 0,
                crop: false,
            }),
            ..Default::default()
        };
        browser.viewer.as_mut().unwrap().advance(-1);
        assert_eq!(browser.viewer.as_ref().unwrap().index, 1);
        browser
            .originals
            .insert(CATALOG[0].id.into(), Original::Ready("first.jpg".into()));
        assert!(browser.active_original().is_none());
        browser
            .originals
            .insert(CATALOG[1].id.into(), Original::Failed("offline".into()));
        assert!(matches!(
            browser.active_original(),
            Some(Original::Failed(_))
        ));
        browser.viewer.as_mut().unwrap().advance(1);
        assert!(
            matches!(browser.active_original(), Some(Original::Ready(path)) if path == Path::new("first.jpg"))
        );
        browser.viewer = None;
        assert!(browser.active_original().is_none());
    }

    #[test]
    fn wallpaper_export_preserves_the_original_and_existing_files() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.jpg");
        let destination = directory.path().join("我的壁纸.jpg");
        fs::write(&source, CATALOG[0].thumbnail).unwrap();
        save_wallpaper_copy(&source, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), CATALOG[0].thumbnail);
        fs::write(&destination, "existing").unwrap();
        assert!(save_wallpaper_copy(&source, &destination).is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"existing");
        assert_eq!(fs::read(&source).unwrap(), CATALOG[0].thumbnail);
    }

    #[test]
    fn computer_photo_previews_supported_formats_and_checks_phone_only_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = dir.path().join("photo.JPG");
        fs::write(&jpeg, wallpapers::CATALOG[0].thumbnail).unwrap();
        assert!(SelectedPhoto::load(jpeg).unwrap().desktop_preview);

        let heic = dir.path().join("photo.HEIC");
        fs::write(&heic, b"\x00\x00\x00\x18ftypheic").unwrap();
        assert!(!SelectedPhoto::load(heic.clone()).unwrap().desktop_preview);
        fs::write(&heic, b"invalid file header").unwrap();
        assert!(SelectedPhoto::load(heic.clone()).is_err());
        fs::File::create(&heic)
            .unwrap()
            .set_len(wallpapers::MAX_PHOTO_BYTES + 1)
            .unwrap();
        assert!(SelectedPhoto::load(heic).is_err());
    }
}
