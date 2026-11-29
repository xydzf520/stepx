use super::{widgets::cached_is_file, Companion, Outcome, Page};
use facloud_ui::ViewContext;
use std::collections::{HashMap, VecDeque};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use stepx_companion::{
    file_dialog::{DialogKind, FileDialog},
    wallpaper_feed::{self, FeedPage, FeedPhoto},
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
    Personal,
}

#[derive(Clone)]
pub(super) enum Photo {
    Featured(usize),
    Online(FeedPhoto),
}

impl Photo {
    pub fn key(&self) -> String {
        match self {
            Self::Featured(i) => CATALOG[*i].id.to_owned(),
            Self::Online(photo) => format!("calyx:{}", photo.id),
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
    pub viewer: Option<Preview>,
    pub originals: HashMap<String, Original>,
    pub thumbnails: HashMap<String, PathBuf>,
    pub feed: Option<FeedPage>,
    pub page: u32,
    pub loading_page: Option<u32>,
    pub error: Option<String>,
    pub save_notice: Option<(String, String)>,
    generation: u64,
}

impl Browser {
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
pub(super) enum WallpaperAction {
    ChoosePhoto,
    Local(PathBuf),
    Gallery,
    Tab(WallpaperTab),
    FeedPage(u32),
    Refresh,
    Preview(usize),
    Step(i32),
    Crop(bool),
    Retry,
    Apply,
    Save,
    Close,
    Live,
    Home,
}

impl Companion {
    pub(super) fn auto_load_wallpaper_feed(&mut self, ctx: &mut ViewContext<Self>) {
        if self.page == Page::Wallpapers
            && self.wallpapers.tab == WallpaperTab::Online
            && self.wallpapers.feed.is_none()
            && self.wallpapers.error.is_none()
            && self.wallpapers.loading_page.is_none()
        {
            self.fetch_wallpaper_page(1, true, ctx);
        }
    }

    fn fetch_wallpaper_page(&mut self, page: u32, refresh: bool, ctx: &mut ViewContext<Self>) {
        if page == 0 || self.wallpapers.loading_page == Some(page) {
            return;
        }
        self.wallpapers.loading_page = Some(page);
        self.wallpapers.error = None;
        self.wallpapers.generation += 1;
        let generation = self.wallpapers.generation;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let cache = wallpaper_feed::cache_dir();
            let (result, refresh_after) = match wallpaper_feed::cached_page(page, &cache) {
                Ok(cached) => (Ok(cached), refresh),
                Err(_) => (wallpaper_feed::refresh_page(page, &cache), false),
            };
            let _ = tx.send_blocking((result, refresh_after));
        });
        ctx.spawn(async move { rx.recv().await }, move |me, reply, ctx| {
            if me.wallpapers.generation != generation {
                return;
            }
            let (result, refresh_after) = reply.unwrap_or_else(|error| (Err(error.into()), false));
            me.wallpapers.loading_page = refresh_after.then_some(page);
            me.set_wallpaper_feed(page, result, false, ctx);
            if refresh_after {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = tx.send_blocking(wallpaper_feed::refresh_page(
                        page,
                        &wallpaper_feed::cache_dir(),
                    ));
                });
                ctx.spawn(async move { rx.recv().await }, move |me, reply, ctx| {
                    if me.wallpapers.generation != generation {
                        return;
                    }
                    me.wallpapers.loading_page = None;
                    let result = reply.map_err(anyhow::Error::from).and_then(|r| r);
                    me.set_wallpaper_feed(page, result, true, ctx);
                    ctx.notify();
                });
            }
            ctx.notify();
        });
        ctx.notify();
    }

    fn set_wallpaper_feed(
        &mut self,
        page: u32,
        result: anyhow::Result<FeedPage>,
        already_loaded: bool,
        ctx: &mut ViewContext<Self>,
    ) {
        let feed = match result {
            Ok(feed) => feed,
            Err(error) => {
                self.wallpapers.error = Some(error.to_string());
                return;
            }
        };
        // A background refresh usually returns the same eight images that are already loading.
        let same_photos = already_loaded
            && self.wallpapers.feed.as_ref().is_some_and(|old| {
                old.photos
                    .iter()
                    .map(|p| &p.id)
                    .eq(feed.photos.iter().map(|p| &p.id))
            });
        self.wallpapers.page = page;
        self.wallpapers.feed = Some(feed);
        if same_photos {
            return;
        }
        let mut queues = [VecDeque::new(), VecDeque::new()];
        let photos = &self.wallpapers.feed.as_ref().unwrap().photos;
        for (i, photo) in photos
            .iter()
            .filter(|photo| {
                !self
                    .wallpapers
                    .thumbnails
                    .get(&photo.id)
                    .is_some_and(|path| cached_is_file(path))
            })
            .enumerate()
        {
            queues[i % 2].push_back(photo.clone());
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
            if let Ok(Ok(path)) = result {
                me.wallpapers.thumbnails.insert(id, path);
                ctx.notify();
            }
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
            me.wallpapers.originals.insert(key, state);
            ctx.notify();
        });
    }

    pub(super) fn handle_wallpaper(
        &mut self,
        action: WallpaperAction,
        ctx: &mut ViewContext<Self>,
    ) {
        let action = match action {
            WallpaperAction::Tab(tab) => {
                self.wallpapers.tab = tab;
                self.wallpapers.viewer = None;
                self.focus = None;
                self.scroll = Default::default();
                self.trigger_subtab_switch();
                self.auto_load_wallpaper_feed(ctx);
                return;
            }
            WallpaperAction::Refresh => {
                self.fetch_wallpaper_page(self.wallpapers.page.max(1), true, ctx);
                return;
            }
            WallpaperAction::FeedPage(page) => {
                self.fetch_wallpaper_page(page, false, ctx);
                return;
            }
            WallpaperAction::Preview(index) => {
                let photos: Vec<Photo> = match self.wallpapers.tab {
                    WallpaperTab::Featured => (0..CATALOG.len()).map(Photo::Featured).collect(),
                    WallpaperTab::Online => self
                        .wallpapers
                        .feed
                        .iter()
                        .flat_map(|f| f.photos.iter().cloned().map(Photo::Online))
                        .collect(),
                    WallpaperTab::Personal => return,
                };
                if index < photos.len() {
                    self.focus = None;
                    self.wallpapers.save_notice = None;
                    self.wallpapers.viewer = Some(Preview {
                        photos,
                        index,
                        crop: false,
                    });
                    self.load_wallpaper_original(false, ctx);
                }
                return;
            }
            WallpaperAction::Step(direction) => {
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
                self.wallpapers.viewer = None;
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
        if self.wallpaper_job.upgrade().is_some() {
            self.status = "正在打开手机壁纸预览…".into();
            return;
        }
        self.work.image_viewer = None;
        // The worker also drops this token on early transport or launch errors.
        let job = Arc::new(());
        self.wallpaper_job = Arc::downgrade(&job);
        self.with_device("正在打开手机壁纸预览…", move |adb, device| {
            let _job = job;
            let launch = match &action {
                WallpaperAction::Local(path) => Launch::Local(path),
                WallpaperAction::Gallery => Launch::Gallery,
                WallpaperAction::Live => Launch::Live,
                WallpaperAction::Home => Launch::Home,
                _ => unreachable!("desktop actions return before device dispatch"),
            };
            wallpapers::open(adb, &device.transport, launch)?;
            Ok(Outcome::Notice(
                "已在手机打开壁纸服务，请在手机预览并确认应用".into(),
            ))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
