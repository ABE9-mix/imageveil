//! 应用状态：所有界面模块共享的数据结构。
//!
//! 结构在这里定死，`ui_library.rs` / `ui_tools.rs` 只负责把这些状态画出来，
//! 不要在界面代码里另起状态。

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::batch::{BatchHandle, BatchReport};
use crate::theme;
use crate::veil;

pub const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif"];

#[derive(PartialEq, Clone, Copy)]
pub enum Screen {
    Library,
    Tools,
}

#[derive(PartialEq, Clone, Copy)]
pub enum ToolsTab {
    Seal,
    Reveal,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Scope {
    Single,
    Folder,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Lock {
    /// 普通图片
    None,
    /// 混淆图但还没解锁
    Locked,
    /// 已解锁（显示还原图）
    Unlocked,
}

pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub bytes_len: u64,
    pub dims: Option<(u32, u32)>,
    pub is_veil: bool,
    pub meta: Option<veil::Meta>,
    pub encrypted: bool,
    pub thumb: Option<egui::TextureHandle>,
    pub image: Option<egui::TextureHandle>,
    pub lock: Lock,
    pub password: String,
    pub note: String,
}

impl Item {
    pub fn display_size(&self) -> String {
        match self.dims {
            Some((w, h)) => format!("{w} × {h}"),
            None => String::from("—"),
        }
    }
}

pub struct Library {
    pub dir: Option<PathBuf>,
    pub items: Vec<Item>,
    pub selected: usize,
    /// 标记：缩略图还没生成
    pub pending_thumbs: bool,
}

impl Default for Library {
    fn default() -> Self {
        Library {
            dir: None,
            items: Vec::new(),
            selected: 0,
            pending_thumbs: false,
        }
    }
}

pub struct ViewerState {
    pub zoom: f32,
    pub fit: bool,
    pub offset: egui::Vec2,
}

impl Default for ViewerState {
    fn default() -> Self {
        ViewerState {
            zoom: 1.0,
            fit: true,
            offset: egui::Vec2::ZERO,
        }
    }
}

pub struct ToolsState {
    pub tab: ToolsTab,
    pub scope: Scope,
    pub src_dir: Option<PathBuf>,
    pub out_dir: Option<PathBuf>,
    pub src_file: Option<PathBuf>,
    pub mode: &'static str,
    pub block: u32,
    pub password: String,
    pub show_pwd: bool,
    pub job: Option<BatchHandle>,
    pub last: Option<BatchReport>,
    pub status: String,
    pub status_err: bool,
    // ---- 预览 ----
    pub preview_src_id: Option<PathBuf>,
    pub preview_src_tex: Option<egui::TextureHandle>,
    pub preview_out_tex: Option<egui::TextureHandle>,
    pub preview_note: String,
    pub preview_at: Option<std::time::Instant>,
    pub preview_key: Option<String>,
}

impl Default for ToolsState {
    fn default() -> Self {
        ToolsState {
            tab: ToolsTab::Seal,
            scope: Scope::Folder,
            src_dir: None,
            out_dir: None,
            src_file: None,
            mode: "combo",
            block: 16,
            password: String::new(),
            show_pwd: false,
            job: None,
            last: None,
            status: String::from("选择源目录后开始"),
            status_err: false,
            preview_src_id: None,
            preview_src_tex: None,
            preview_out_tex: None,
            preview_note: String::new(),
            preview_at: None,
            preview_key: None,
        }
    }
}

pub struct Shot {
    pub path: Option<PathBuf>,
    pub frames: u32,
}

pub struct App {
    pub screen: Screen,
    pub lib: Library,
    pub viewer: ViewerState,
    pub tools: ToolsState,
    pub toast: Option<(String, bool, f64)>,
    pub shot: Shot,
    pub ctx_ready: bool,
    /// 左侧缩略图栏是否展开
    pub sidebar_open: bool,
    /// 深色模式
    pub dark: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        shot: Option<PathBuf>,
        start: Option<PathBuf>,
        tools: bool,
        collapsed: bool,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut app = App {
            screen: if tools { Screen::Tools } else { Screen::Library },
            lib: Library::default(),
            viewer: ViewerState::default(),
            tools: ToolsState::default(),
            toast: None,
            shot: Shot { path: shot, frames: 0 },
            ctx_ready: false,
            sidebar_open: !collapsed,
            dark: theme::is_dark(),
        };
        if let Some(p) = start {
            if tools {
                // `--tools --open <路径>`：直接进工具页并预填源
                if p.is_dir() {
                    app.tools.scope = Scope::Folder;
                    app.tools.src_dir = Some(p);
                } else {
                    app.tools.scope = Scope::Single;
                    app.tools.src_dir = p.parent().map(|x| x.to_path_buf());
                    app.tools.src_file = Some(p);
                }
                app.refresh_tools_preview(&cc.egui_ctx);
            } else if p.is_dir() {
                app.load_dir(&cc.egui_ctx, &p);
            } else if let Some(parent) = p.parent() {
                app.load_dir(&cc.egui_ctx, parent);
                if let Some(idx) = app.lib.items.iter().position(|i| i.path == p) {
                    app.select_item(&cc.egui_ctx, idx);
                }
            }
        }
        app
    }

    pub fn notify(&mut self, msg: impl Into<String>, err: bool) {
        self.toast = Some((msg.into(), err, 4.0));
    }

    pub fn current(&self) -> Option<&Item> {
        self.lib.items.get(self.lib.selected)
    }

    // ------------------------------------------------ 目录与选择

    pub fn load_dir(&mut self, ctx: &egui::Context, dir: &Path) {
        let mut items: Vec<Item> = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else {
            self.notify(format!("打不开目录：{}", dir.display()), true);
            return;
        };
        let mut paths: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();

        for path in paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_owned();
            let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let meta = std::fs::read(&path).ok().and_then(|b| veil::peek_meta(&b));
            let is_veil = meta.is_some();
            let encrypted = meta.as_ref().map(|m| m.enc != "none").unwrap_or(false);
            items.push(Item {
                path,
                name,
                bytes_len: len,
                dims: None,
                is_veil,
                meta,
                encrypted,
                thumb: None,
                image: None,
                lock: if encrypted {
                    Lock::Locked
                } else if is_veil {
                    Lock::Unlocked
                } else {
                    Lock::None
                },
                password: String::new(),
                note: String::new(),
            });
        }

        self.lib.dir = Some(dir.to_path_buf());
        self.lib.items = items;
        self.lib.selected = 0;
        self.lib.pending_thumbs = true;
        self.viewer = ViewerState::default();
        if self.lib.items.is_empty() {
            self.notify("这个目录里没有图片", true);
        } else {
            self.notify(format!("载入 {} 张图片", self.lib.items.len()), false);
            self.select_item(ctx, 0);
        }
    }

    pub fn select_item(&mut self, ctx: &egui::Context, idx: usize) {
        if idx >= self.lib.items.len() {
            return;
        }
        self.lib.selected = idx;
        self.viewer = ViewerState::default();
        self.ensure_thumb(ctx, idx);
        self.ensure_image(ctx, idx);
    }

    pub fn step(&mut self, ctx: &egui::Context, delta: i32) {
        if self.lib.items.is_empty() {
            return;
        }
        let next = self.lib.selected as i32 + delta;
        if next < 0 && self.lib.selected == 0 {
            return;
        }
        let clamped = next.clamp(0, self.lib.items.len() as i32 - 1) as usize;
        if clamped != self.lib.selected {
            self.select_item(ctx, clamped);
        }
    }

    /// 生成缩略图（160px 长边）。
    pub fn ensure_thumb(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(item) = self.lib.items.get_mut(idx) else { return };
        if item.thumb.is_some() {
            return;
        }
        let Ok(bytes) = std::fs::read(&item.path) else { return };
        if item.is_veil {
            if item.lock == Lock::Unlocked {
                // 没有密码的混淆图：直接还原出缩略图
                if let Ok((png, _meta)) = veil::reveal(&bytes, "") {
                    if let Ok(img) = image::load_from_memory(&png) {
                        let small = img.thumbnail(320, 320).to_rgba8();
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [small.width() as usize, small.height() as usize],
                            small.as_raw(),
                        );
                        item.thumb = Some(ctx.load_texture(
                            format!("thumb-open-{idx}"),
                            color,
                            egui::TextureOptions::LINEAR,
                        ));
                        return;
                    }
                }
            }
            // 加密图不预览内容：占位色块，避免误导
            let img = egui::ColorImage::new([160, 120], theme::bg_sunken());
            item.thumb = Some(ctx.load_texture(format!("thumb-lock-{idx}"), img, egui::TextureOptions::LINEAR));
            return;
        }
        if let Ok(img) = image::load_from_memory(&bytes) {
            let small = img.thumbnail(320, 320).to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [small.width() as usize, small.height() as usize],
                small.as_raw(),
            );
            item.thumb = Some(ctx.load_texture(format!("thumb-{idx}"), color, egui::TextureOptions::LINEAR));
        }
    }

    /// 生成大图纹理（混淆图需要先解锁）。
    pub fn ensure_image(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(item) = self.lib.items.get_mut(idx) else { return };
        if item.image.is_some() {
            return;
        }
        let Ok(bytes) = std::fs::read(&item.path) else { return };

        if item.is_veil {
            if item.lock != Lock::Unlocked {
                return;
            }
            match veil::reveal(&bytes, &item.password) {
                Ok((png, meta)) => {
                    item.dims = Some((meta.w, meta.h));
                    item.note = String::from("已还原");
                    if let Ok(img) = image::load_from_memory(&png) {
                        let rgba = img.to_rgba8();
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        );
                        item.image = Some(ctx.load_texture(format!("img-{idx}"), color, egui::TextureOptions::LINEAR));
                    }
                }
                Err(e) => {
                    item.note = e;
                    item.lock = Lock::Locked;
                }
            }
            return;
        }

        if let Ok(img) = image::load_from_memory(&bytes) {
            item.dims = Some((img.width(), img.height()));
            let rgba = img.to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            );
            item.image = Some(ctx.load_texture(format!("img-{idx}"), color, egui::TextureOptions::LINEAR));
        }
    }

    /// 尝试用当前密码解锁。
    pub fn unlock(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(item) = self.lib.items.get_mut(idx) else { return };
        let Ok(bytes) = std::fs::read(&item.path) else { return };
        match veil::reveal(&bytes, &item.password) {
            Ok((_png, meta)) => {
                item.lock = Lock::Unlocked;
                item.note = String::from("已还原");
                item.dims = Some((meta.w, meta.h));
                item.image = None;
                self.ensure_image(ctx, idx);
            }
            Err(e) => {
                item.note = e;
                item.lock = Lock::Locked;
            }
        }
    }

    /// 导出当前项的还原图（普通图 = 原图副本；混淆图 = 还原结果）。
    pub fn export_current(&mut self, ctx: &egui::Context) {
        let idx = self.lib.selected;
        let Some(item) = self.lib.items.get(idx) else { return };
        let stem = std::path::Path::new(&item.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .replace(".veil", "");
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{stem}.restored.png"))
            .add_filter("PNG", &["png"])
            .save_file()
        else {
            return;
        };
        let bytes = if item.is_veil {
            let Ok(raw) = std::fs::read(&item.path) else { return };
            match veil::reveal(&raw, &item.password) {
                Ok((png, _)) => png,
                Err(e) => {
                    self.notify(e, true);
                    return;
                }
            }
        } else {
            let Ok(raw) = std::fs::read(&item.path) else { return };
            match image::load_from_memory(&raw) {
                Ok(img) => {
                    let mut out = std::io::Cursor::new(Vec::new());
                    if img.write_to(&mut out, image::ImageFormat::Png).is_err() {
                        self.notify("导出失败", true);
                        return;
                    }
                    out.into_inner()
                }
                Err(_) => {
                    self.notify("这个文件不是图片", true);
                    return;
                }
            }
        };
        match std::fs::write(&path, bytes) {
            Ok(_) => self.notify(format!("已导出：{}", path.display()), false),
            Err(e) => self.notify(format!("写入失败：{e}"), true),
        }
        let _ = ctx;
    }
}

/// 混淆方式的中文名。
pub fn mode_name(id: &str) -> &'static str {
    match id {
        "hilbert" => "希尔伯特曲线",
        "morton" => "莫顿曲线 (Z 序)",
        "block" => "方块重排",
        "pixel" => "像素置换",
        _ => "组合",
    }
}

/// 从任意图片字节建纹理（会先缩到 1200px 以内，避免占显存）。
pub fn tex_from_bytes(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = if img.width() > 1200 || img.height() > 1200 {
        img.thumbnail(1200, 1200)
    } else {
        img
    };
    let rgba = small.to_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    );
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

pub fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|s| s.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

impl App {
    /// 工具页当前要预览的源：单文件模式用它；批量模式用目录里第一张图。
    pub fn tools_preview_source(&self) -> Option<PathBuf> {
        if self.tools.scope == Scope::Single {
            return self.tools.src_file.clone();
        }
        let dir = self.tools.src_dir.as_ref()?;
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_image_path(p))
            .collect();
        files.sort();
        files.into_iter().next()
    }

    /// 生成工具页预览（同步；调用方负责 400ms 防抖）。
    pub fn refresh_tools_preview(&mut self, ctx: &egui::Context) {
        let Some(path) = self.tools_preview_source() else {
            self.tools.preview_src_tex = None;
            self.tools.preview_out_tex = None;
            self.tools.preview_src_id = None;
            self.tools.preview_note.clear();
            return;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            self.tools.preview_note = String::from("读不到这个文件");
            return;
        };
        if self.tools.preview_src_id.as_deref() != Some(path.as_path()) {
            self.tools.preview_src_tex = tex_from_bytes(ctx, "tools-src", &bytes);
            self.tools.preview_src_id = Some(path.clone());
        }
        if self.tools.tab == ToolsTab::Seal {
            let small = veil::shrink_png(&bytes, 900).unwrap_or(bytes);
            match veil::seal(&small, self.tools.mode, self.tools.block, "", None) {
                Ok(out) => {
                    if let Ok(thumb) = veil::thumbnail_png(&out.png, 900) {
                        self.tools.preview_out_tex = tex_from_bytes(ctx, "tools-out", &thumb);
                    }
                    self.tools.preview_note = format!(
                        "{} · 块 {} · {} × {}",
                        mode_name(&out.meta.mode),
                        out.meta.block,
                        out.meta.w,
                        out.meta.h
                    );
                }
                Err(e) => {
                    self.tools.preview_note = e;
                    self.tools.preview_out_tex = None;
                }
            }
        } else {
            self.tools.preview_out_tex = None;
            self.tools.preview_note = String::from("解密后预览会显示在这里");
        }
    }
}
