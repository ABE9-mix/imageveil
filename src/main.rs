//! ImageVeil —— 图片查看器 + 混淆工具（原生桌面程序）
//!
//! 主界面是图片查看器（对标 Windows 照片查看器）；混淆是二级页（顶栏「工具」）。
//! 界面模块分工：
//!   `ui_library.rs` 缩略图栏 + 大图 + 缩放平移 + 解锁
//!   `ui_tools.rs`   混淆工具页（加密/解密、单个/批量、进度）

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// 少数结构体字段/辅助函数是给后续迭代预留的，先不报警。
#![allow(dead_code)]

mod batch;
mod state;
mod theme;
mod ui_library;
mod ui_tools;
mod veil;

use std::path::PathBuf;

use eframe::egui;

use batch::{BatchKind, BatchSpec};
use state::{App, Screen, ToolsTab};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    // ---- 命令行模式 ----
    if args.len() >= 2 {
        match args[1].as_str() {
            "--selftest" => {
                let dir = args.get(2).cloned().unwrap_or_else(|| String::from("."));
                let out = args.get(3).cloned().unwrap_or_default();
                run_selftest(&dir, &out);
            }
            "--batch-seal" | "--batch-reveal" => {
                let kind = if args[1] == "--batch-seal" {
                    BatchKind::Seal
                } else {
                    BatchKind::Reveal
                };
                let src = PathBuf::from(args.get(2).cloned().unwrap_or_default());
                let dst = PathBuf::from(args.get(3).cloned().unwrap_or_default());
                if src.as_os_str().is_empty() || dst.as_os_str().is_empty() {
                    eprintln!("用法: imageveil --batch-seal <源目录> <输出目录> [mode] [block] [password]");
                    eprintln!("      imageveil --batch-reveal <源目录> <输出目录> [password]");
                    std::process::exit(2);
                }
                let (mode, block, password) = if kind == BatchKind::Seal {
                    (
                        args.get(4).cloned().unwrap_or_else(|| String::from("combo")),
                        args.get(5).and_then(|s| s.parse::<u32>().ok()).unwrap_or(16),
                        args.get(6).cloned().unwrap_or_default(),
                    )
                } else {
                    (
                        String::from("combo"),
                        16,
                        args.get(4).cloned().unwrap_or_default(),
                    )
                };
                let spec = BatchSpec {
                    kind,
                    src,
                    dst,
                    mode,
                    block,
                    password,
                    recursive: false,
                };
                let report = batch::run_blocking(&spec);
                let verb = if kind == BatchKind::Seal { "sealed" } else { "restored" };
                for e in report.errors.iter().take(10) {
                    eprintln!("  ! {e}");
                }
                println!(
                    "{} {} / failed {} / skipped {}",
                    verb, report.done.saturating_sub(report.failed + report.skipped), report.failed, report.skipped
                );
                std::process::exit(if report.failed == 0 { 0 } else { 1 });
            }
            _ => {}
        }
    }

    // ---- 图形界面 ----
    let mut shot: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let mut start_tools = false;
    let mut collapsed = false;
    let mut start_dark = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--shot" => {
                if let Some(v) = args.get(i + 1) {
                    shot = Some(PathBuf::from(v));
                }
                i += 2;
            }
            "--open" => {
                if let Some(v) = args.get(i + 1) {
                    open = Some(PathBuf::from(v));
                }
                i += 2;
            }
            "--tools" => {
                start_tools = true;
                i += 1;
            }
            "--collapsed" => {
                collapsed = true;
                i += 1;
            }
            "--dark" => {
                start_dark = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    theme::set_dark(start_dark);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 680.0])
            .with_decorations(false)
            .with_title("ImageVeil"),
        ..Default::default()
    };

    eframe::run_native(
        "ImageVeil",
        options,
        Box::new(move |cc| {
            Ok(Box::new(App::new(
                cc,
                shot.clone(),
                open.clone(),
                start_tools,
                collapsed,
            )))
        }),
    )
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 拖进来的文件夹/文件
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            if path.is_dir() {
                self.screen = Screen::Library;
                self.load_dir(ctx, &path);
            } else if let Some(parent) = path.parent() {
                self.screen = Screen::Library;
                self.load_dir(ctx, parent);
                if let Some(idx) = self.lib.items.iter().position(|i| i.path == path) {
                    self.select_item(ctx, idx);
                }
            }
        }

        // 快捷键（查看器）
        if self.screen == Screen::Library {
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.step(ctx, 1);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.step(ctx, -1);
            }
        }

        // 批量进度
        if let Some(job) = &mut self.tools.job {
            let ended = job.poll();
            if ended {
                if let Some(rep) = job.finished.take() {
                    self.tools.status = format!(
                        "完成：成功 {} · 跳过 {} · 失败 {}（{} ms）",
                        rep.done.saturating_sub(rep.failed + rep.skipped),
                        rep.skipped,
                        rep.failed,
                        rep.ms
                    );
                    self.tools.status_err = rep.failed > 0;
                    self.tools.last = Some(rep);
                }
                self.tools.job = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
        }

        // toast 倒计时
        if let Some((_, _, left)) = &mut self.toast {
            *left -= ctx.input(|i| i.stable_dt) as f64;
            if *left <= 0.0 {
                self.toast = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        if self.shot.path.is_some() {
            self.handle_shot(ctx);
        }

        // ---- 自绘标题栏（无边框窗口） ----
        egui::TopBottomPanel::top("titlebar")
            .exact_height(theme::TOPBAR_H)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_container())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .inner_margin(egui::Margin::symmetric(8.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    logo(ui);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("ImageVeil")
                            .size(theme::FS_BODY)
                            .color(theme::text()),
                    );
                    ui.add_space(14.0);
                    if tab_label(ui, "图库", self.screen == Screen::Library) {
                        self.screen = Screen::Library;
                    }
                    if tab_label(ui, "工具", self.screen == Screen::Tools) {
                        self.screen = Screen::Tools;
                    }

                    // 中间空白：拖动窗口 / 双击最大化
                    let buttons_w = if self.screen == Screen::Library { 372.0 } else { 150.0 };
                    let rest = (ui.available_width() - buttons_w).max(0.0);
                    let (_, drag_resp) = ui.allocate_exact_size(
                        egui::vec2(rest, theme::TOPBAR_H),
                        egui::Sense::drag(),
                    );
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if win_button(ui, Chip::Close, theme::error()) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        if win_button(ui, if maxed { Chip::Restore } else { Chip::Max }, theme::bg_hover()) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
                        }
                        if win_button(ui, Chip::Min, theme::bg_hover()) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        if win_button(ui, Chip::Theme, theme::bg_hover()) {
                            self.dark = !self.dark;
                            theme::set_dark(self.dark);
                            theme::apply(ctx);
                        }
                        ui.add_space(8.0);
                        theme::vline(ui, 20.0);
                        ui.add_space(8.0);
                        if self.screen == Screen::Library {
                            if ui.add(theme::secondary("导出还原图")).clicked() {
                                self.export_current(ctx);
                            }
                            ui.add_space(6.0);
                            if ui.add(theme::primary("打开文件夹")).clicked() {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    self.load_dir(ctx, &dir);
                                }
                            }
                        }
                    });
                });
            });

        // 无边框窗口的边缘缩放热区
        resize_edges(ctx);


        // ---- 底部状态栏（仅图库） ----
        if self.screen == Screen::Library {
            egui::TopBottomPanel::bottom("statusbar")
                .exact_height(theme::STATUSBAR_H)
                .frame(
                    egui::Frame::none()
                        .fill(theme::bg_container())
                        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                        .inner_margin(egui::Margin::symmetric(16.0, 0.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        if let Some(item) = self.current() {
                            let idx = self.lib.selected + 1;
                            let total = self.lib.items.len();
                            let text = format!(
                                "{} / {}   {}   {}   {}",
                                idx,
                                total,
                                theme::ellipsis(&item.name, 42),
                                item.display_size(),
                                theme::human_size(item.bytes_len)
                            );
                            ui.label(theme::aux(text));
                            if item.is_veil {
                                ui.add_space(8.0);
                                theme::tag(
                                    ui,
                                    if item.lock == state::Lock::Unlocked { "已还原" } else { "加密" },
                                    if item.lock == state::Lock::Unlocked {
                                        theme::TagKind::Success
                                    } else {
                                        theme::TagKind::Danger
                                    },
                                );
                            }
                        } else {
                            ui.label(theme::aux("未打开文件夹"));
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // 视觉从左到右：‹ › − 百分比 + 适应
                            if ui.add(theme::text_button("适应")).clicked() {
                                self.viewer.fit = true;
                                self.viewer.offset = egui::Vec2::ZERO;
                            }
                            if ui.add(theme::text_button("+")).clicked() {
                                self.viewer.fit = false;
                                self.viewer.zoom = (self.viewer.zoom * 1.25).min(8.0);
                            }
                            ui.label(theme::aux(format!("{:.0}%", self.viewer.zoom * 100.0)));
                            if ui.add(theme::text_button("−")).clicked() {
                                self.viewer.fit = false;
                                self.viewer.zoom = (self.viewer.zoom / 1.25).max(0.1);
                            }
                            ui.add_space(8.0);
                            let can_next = !self.lib.items.is_empty()
                                && self.lib.selected + 1 < self.lib.items.len();
                            if ui.add_enabled(can_next, theme::text_button("›")).clicked() {
                                self.step(ctx, 1);
                            }
                            if ui.add_enabled(self.lib.selected > 0, theme::text_button("‹")).clicked() {
                                self.step(ctx, -1);
                            }
                        });
                    });
                });
        }

        // ---- 内容区 ----
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::bg_page()))
            .show(ctx, |ui| match self.screen {
                Screen::Library => self.ui_library(ui, ctx),
                Screen::Tools => self.ui_tools(ui, ctx),
            });

        // ---- toast ----
        if let Some((msg, err, _)) = &self.toast {
            let color = if *err { theme::error() } else { theme::success() };
            egui::Area::new(egui::Id::new("toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-24.0, -56.0))
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(theme::bg_container())
                        .stroke(egui::Stroke::new(1.0_f32, color))
                        .rounding(theme::RADIUS_SM)
                        .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(msg).size(theme::FS_BODY).color(color));
                        });
                });
        }
    }
}

impl App {
    /// 工具页「开始处理」：按当前表单起批量任务。
    pub fn start_tools_job(&mut self, ctx: &egui::Context) {
        let kind = match self.tools.tab {
            ToolsTab::Seal => BatchKind::Seal,
            ToolsTab::Reveal => BatchKind::Reveal,
        };
        let Some(src) = self.tools.src_dir.clone() else {
            self.tools.status = String::from("先选源目录");
            self.tools.status_err = true;
            return;
        };
        let dst = self
            .tools
            .out_dir
            .clone()
            .unwrap_or_else(|| src.join(if kind == BatchKind::Seal { "veiled" } else { "restored" }));

        let spec = BatchSpec {
            kind,
            src,
            dst,
            mode: String::from(self.tools.mode),
            block: self.tools.block,
            password: self.tools.password.clone(),
            recursive: false,
        };
        self.tools.status = String::from("正在处理…");
        self.tools.status_err = false;
        self.tools.job = Some(batch::start(spec, Some(ctx.clone())));
    }

    fn handle_shot(&mut self, ctx: &egui::Context) {
        if self.lib.pending_thumbs || self.tools.job.is_some() {
            self.shot.frames = 18;
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Some(path) = self.shot.path.take() {
                let (w, h) = (img.size[0] as u32, img.size[1] as u32);
                let mut pixels: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
                for c in img.pixels.iter() {
                    pixels.push(c.r());
                    pixels.push(c.g());
                    pixels.push(c.b());
                    pixels.push(c.a());
                }
                if let Some(buf) = image::RgbaImage::from_raw(w, h, pixels) {
                    let _ = buf.save(&path);
                }
            }
            std::process::exit(0);
        }
        self.shot.frames += 1;
        if self.shot.frames == 20 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        if self.shot.frames < 120 {
            ctx.request_repaint();
        } else {
            std::process::exit(3);
        }
    }
}

/// 窗口/工具按钮图标：全部用线段画，不依赖字体字形。
#[derive(Clone, Copy)]
enum Chip {
    Min,
    Max,
    Restore,
    Close,
    Theme,
}

/// 自绘窗口按钮（无边框窗口用）。
fn win_button(ui: &mut egui::Ui, icon: Chip, hover: egui::Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(46.0, theme::TOPBAR_H),
        egui::Sense::click(),
    );
    let hovered = resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, 0.0, hover);
    }
    let c = rect.center();
    let stroke = egui::Stroke::new(
        1.0_f32,
        if hovered {
            theme::on_brand()
        } else {
            theme::text_2()
        },
    );
    match icon {
        Chip::Min => {
            painter.line_segment(
                [egui::pos2(c.x - 5.0, c.y + 0.5), egui::pos2(c.x + 5.0, c.y + 0.5)],
                stroke,
            );
        }
        Chip::Max => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(9.0, 9.0)),
                0.0,
                stroke,
            );
        }
        Chip::Restore => {
            painter.rect_stroke(
                egui::Rect::from_center_size(
                    egui::pos2(c.x + 1.5, c.y + 1.5),
                    egui::vec2(8.0, 8.0),
                ),
                0.0,
                stroke,
            );
            painter.rect_stroke(
                egui::Rect::from_center_size(
                    egui::pos2(c.x - 1.5, c.y - 1.5),
                    egui::vec2(8.0, 8.0),
                ),
                0.0,
                stroke,
            );
        }
        Chip::Close => {
            painter.line_segment(
                [egui::pos2(c.x - 5.0, c.y - 5.0), egui::pos2(c.x + 5.0, c.y + 5.0)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(c.x + 5.0, c.y - 5.0), egui::pos2(c.x - 5.0, c.y + 5.0)],
                stroke,
            );
        }
        Chip::Theme => {
            // 深色模式显示太阳（圆 + 射线），浅色模式显示月亮（月牙）
            if theme::is_dark() {
                painter.circle_stroke(c, 3.6, stroke);
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    let (sn, cs) = a.sin_cos();
                    painter.line_segment(
                        [
                            egui::pos2(c.x + cs * 5.6, c.y + sn * 5.6),
                            egui::pos2(c.x + cs * 7.2, c.y + sn * 7.2),
                        ],
                        stroke,
                    );
                }
            } else {
                painter.circle_filled(
                    egui::pos2(c.x - 0.8, c.y + 0.6),
                    5.2,
                    if hovered { theme::on_brand() } else { theme::text_2() },
                );
                let cut = if hovered { hover } else { theme::bg_container() };
                painter.circle_filled(egui::pos2(c.x + 1.8, c.y - 1.4), 5.2, cut);
            }
        }
    }
    resp.clicked()
}

/// 无边框窗口的 8 个缩放热区（放在最底层，不抢按钮点击）。
fn resize_edges(ctx: &egui::Context) {
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if maximized {
        return;
    }
    egui::Area::new(egui::Id::new("veil-resize"))
        .fixed_pos(egui::Pos2::ZERO)
        .order(egui::Order::Background)
        .show(ctx, |ui| {
            let r = ctx.screen_rect();
            let e = 5.0_f32;
            let zones = [
                (egui::Rect::from_min_max(r.min, egui::pos2(r.max.x, r.min.y + e)), egui::viewport::ResizeDirection::North),
                (egui::Rect::from_min_max(egui::pos2(r.min.x, r.max.y - e), r.max), egui::viewport::ResizeDirection::South),
                (egui::Rect::from_min_max(r.min, egui::pos2(r.min.x + e, r.max.y)), egui::viewport::ResizeDirection::West),
                (egui::Rect::from_min_max(egui::pos2(r.max.x - e, r.min.y), r.max), egui::viewport::ResizeDirection::East),
                (egui::Rect::from_min_max(r.min, r.min + egui::vec2(e * 2.0, e * 2.0)), egui::viewport::ResizeDirection::NorthWest),
                (egui::Rect::from_min_max(egui::pos2(r.max.x - e * 2.0, r.min.y), egui::pos2(r.max.x, r.min.y + e * 2.0)), egui::viewport::ResizeDirection::NorthEast),
                (egui::Rect::from_min_max(egui::pos2(r.min.x, r.max.y - e * 2.0), egui::pos2(r.min.x + e * 2.0, r.max.y)), egui::viewport::ResizeDirection::SouthWest),
                (egui::Rect::from_min_max(egui::pos2(r.max.x - e * 2.0, r.max.y - e * 2.0), r.max), egui::viewport::ResizeDirection::SouthEast),
            ];
            for (i, (rect, dir)) in zones.iter().enumerate() {
                let resp = ui.interact(*rect, egui::Id::new(("veil-resize", i)), egui::Sense::drag());
                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(*dir));
                }
            }
        });
}

fn logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, theme::RADIUS_MD, theme::brand());
    let inner = egui::Rect::from_min_size(
        rect.min + egui::vec2(6.0, 6.0),
        egui::vec2(12.0, 12.0),
    );
    ui.painter().rect_filled(inner, 2.0, theme::on_brand());
    let dot = egui::Rect::from_min_size(
        rect.min + egui::vec2(9.0, 9.0),
        egui::vec2(6.0, 6.0),
    );
    ui.painter().rect_filled(dot, 1.0, theme::brand());
}

/// 顶栏 Tab：选中时下方 2px 品牌色条。
fn tab_label(ui: &mut egui::Ui, text: &str, active: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::new(theme::FS_BODY, egui::FontFamily::Proportional),
        if active { theme::brand() } else { theme::text_2() },
    );
    let size = egui::vec2(galley.size().x + 24.0, theme::TOPBAR_H);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered();
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if active {
            theme::brand()
        } else if hovered {
            theme::text()
        } else {
            theme::text_2()
        },
    );
    if active {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 12.0, rect.max.y - 2.0),
            egui::vec2(rect.width() - 24.0, 2.0),
        );
        ui.painter().rect_filled(bar, 0.0, theme::brand());
    }
    resp.clicked()
}

fn run_selftest(dir: &str, out_path: &str) -> ! {
    use std::fmt::Write as _;
    let modes = ["hilbert", "morton", "block", "pixel", "combo"];
    let mut lines = String::new();
    let mut total = 0usize;
    let mut pass = 0usize;

    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    entries.sort();

    for path in entries.iter() {
        if path.extension().and_then(|s| s.to_str()) != Some("png") {
            continue;
        }
        let Ok(raw) = std::fs::read(path) else { continue };
        if veil::peek_meta(&raw).is_some() {
            continue;
        }
        let Ok((w, h, src_rgba)) = veil::load_any_image(&raw) else { continue };
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image.png")
            .to_owned();
        for mode in modes {
            for pwd in ["", "test-pw-123"] {
                total += 1;
                let tag = if pwd.is_empty() { "nopw" } else { "pw" };
                let result = (|| -> Result<usize, String> {
                    let sealed = veil::seal(&raw, mode, 16, pwd, None)?;
                    let (png, _meta) = veil::reveal(&sealed.png, pwd)?;
                    let dec = veil::decode_png(&png)?;
                    if dec.w != w || dec.h != h {
                        return Err(format!("尺寸 {}x{} != {}x{}", dec.w, dec.h, w, h));
                    }
                    if dec.rgba.len() != src_rgba.len() {
                        return Err(String::from("还原缓冲区长度不符"));
                    }
                    let mut diff = 0usize;
                    for (a, b) in src_rgba.iter().zip(dec.rgba.iter()) {
                        if a != b {
                            diff += 1;
                        }
                    }
                    Ok(diff)
                })();
                match result {
                    Ok(0) => {
                        pass += 1;
                        let _ = writeln!(lines, "PASS  {name:<18} {mode:<8} {tag}");
                    }
                    Ok(d) => {
                        let _ = writeln!(lines, "FAIL  {name:<18} {mode:<8} {tag}  diff_bytes={d}");
                    }
                    Err(e) => {
                        let _ = writeln!(lines, "ERR   {name:<18} {mode:<8} {tag}  {e}");
                    }
                }
            }
        }
    }

    let summary = format!("{pass}/{total} passed\n{lines}");
    println!("{summary}");
    if !out_path.is_empty() {
        let _ = std::fs::write(out_path, &summary);
    }
    std::process::exit(if pass == total { 0 } else { 1 });
}
