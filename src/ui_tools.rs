//! 混淆工具（二级页）：加密 / 解密、单个 / 文件夹批量、进度与结果，右侧带实时预览。
//!
//! 验收条目：ACC-08（单文件加密）、ACC-09（单文件解密）、ACC-10/11（批量加密 / 解密导出）、
//! ACC-12（跳过 / 失败计数与错误清单）、ACC-13（进度条 + 当前文件名 + 取消）、
//! ACC-14（与 CLI 同构的结果文案）、ACC-24（长路径 / 长文件名省略 + 窄窗可滚动）。
//!
//! 版式（v3）：可用宽度 ≥ 900 时左右两栏——左栏固定 560 且可滚动（页签、表单、进度、结果），
//! 右栏自适应（「原图」「混淆效果」两张预览卡片，上下各占一半）+ 底部一行说明；
//! 可用宽度 < 900 时整体回退成单列（表单在上、预览在下）。
//! 预览由 `App::refresh_tools_preview` 生成：参数变化防抖 400ms，换源 / 换页签立刻刷新。
//!
//! 颜色、字号、圆角、间距一律取自 [`crate::theme`]，不在这里写死色值（ACC-20/21/23）。

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::batch::BatchReport;
use crate::state::{App, Scope, ToolsTab};
use crate::theme;
use crate::veil;

/// 混淆方式：`(写回 state 的 id, 界面中文名, 一句话说明)`。
const MODES: [(&str, &str, &str); 5] = [
    ("hilbert", "希尔伯特曲线", "沿回环曲线折叠，纹理被拉成连续色带"),
    ("morton", "莫顿曲线 (Z 序)", "按 Z 字形逐级折叠，纹理变成细密条纹"),
    ("block", "方块重排", "切块后打乱位置并翻转，像被搅乱的拼图"),
    ("pixel", "像素置换", "每个像素单独换位，整图变成均匀噪点"),
    ("combo", "组合", "先切块打乱再打散像素，纹理最难辨认"),
];

/// 左栏（表单）固定宽度。
const FORM_COL_W: f32 = 560.0;
/// 两栏之间的间距（8 网格）。
const COL_GAP: f32 = 24.0;
/// 低于这个可用宽度就回退成单列（上下布局）。
const TWO_COL_MIN_W: f32 = 900.0;
/// 单列时表单的最大宽度（沿用旧版居中 720 的版式）。
const SINGLE_MAX_W: f32 = 720.0;
/// 单列时每张预览卡片的高度。
const SINGLE_CARD_H: f32 = 200.0;
/// 页面内边距（DESIGN §3）。
const PAGE_PAD: f32 = 24.0;
/// 卡片内边距（DESIGN §3）。
const CARD_PAD: f32 = 16.0;
/// 标签列宽度。
const LABEL_W: f32 = 88.0;
/// 元素间距（DESIGN §3：12）。
const GAP: f32 = 12.0;
/// 二级 Tab 高度（DESIGN §6：40 高）。
const TAB_H: f32 = 40.0;
/// 二级 Tab 文字横向内边距。
const TAB_PAD_X: f32 = 16.0;
/// 预览卡片内边距。
const PREVIEW_PAD: f32 = 12.0;
/// 预览卡片左上角标签占用的高度（标签 12px + 间距）。
const PREVIEW_LABEL_H: f32 = 18.0;
/// 预览底部说明行高度。
const PREVIEW_NOTE_H: f32 = 20.0;
/// 参数变化后延迟多久才生成预览（拖动滑块时不至于每帧重算）。
const PREVIEW_DEBOUNCE_MS: u64 = 400;
/// 防抖窗口内的复查间隔。
const PREVIEW_TICK_MS: u64 = 80;
/// 预览等待期的占位文案。
const PREVIEW_EMPTY: &str = "选择源文件/文件夹后显示预览";

impl App {
    pub fn ui_tools(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // 工具页整页白底（中央面板在外壳里是 #f3f3f3，这里按设计稿铺白）
        ui.painter().rect_filled(ui.max_rect(), 0.0, theme::bg_page());

        // 防抖：参数变了等 400ms 再生成预览；换源 / 换页签已经在事件里立刻刷过
        self.preview_tick(ctx);

        // 整页内容 = 中央面板 - 页边距（顶栏 / 状态栏由 main.rs 的面板扣掉）
        let page = ui.max_rect().shrink2(egui::vec2(PAGE_PAD, PAGE_PAD));
        let builder = egui::UiBuilder::new()
            .max_rect(page)
            .layout(egui::Layout::top_down(egui::Align::Min));
        ui.scope_builder(builder, |ui| {
            ui.set_width(page.width());
            // 纵向节奏全部由显式 add_space 控制（8 网格，ACC-22）
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);

            self.tools_header(ui);
            ui.add_space(16.0);
            self.tools_tabs(ui, ctx);
            ui.add_space(16.0);

            let width = page.width();
            if width < TWO_COL_MIN_W {
                self.tools_single_col(ui, ctx, width);
            } else {
                let height = ui.available_height().max(240.0);
                self.tools_two_cols(ui, ctx, width, height);
            }
        });
    }

    // ------------------------------------------------------------ 标题 + 状态徽章

    fn tools_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(theme::title("混淆工具"));
            ui.add_space(GAP);
            self.status_badge(ui);
        });
        ui.add_space(6.0);
        ui.label(theme::aux("把图片打乱成一张乱码 PNG，只有 ImageVeil 能还原"));
    }

    /// 状态徽章（标题右侧）：8px 圆点 + 12px 文字，四态。
    fn status_badge(&self, ui: &mut egui::Ui) {
        let font = egui::FontId::new(theme::FS_AUX, egui::FontFamily::Proportional);

        if self.tools.job.is_some() {
            // 处理中：旋转的小 Spinner 代替圆点
            let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), egui::Sense::hover());
            let spin = egui::Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0));
            egui::Spinner::new()
                .size(12.0)
                .color(theme::warning())
                .paint_at(ui, spin);
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("处理中")
                    .size(theme::FS_AUX)
                    .color(theme::warning()),
            );
            return;
        }

        let (color, text) = match &self.tools.last {
            Some(rep) if rep.failed > 0 => (theme::error(), format!("有 {} 个失败", rep.failed)),
            Some(_) => (theme::success(), String::from("已完成")),
            None => (theme::text_3(), String::from("就绪")),
        };
        let galley = ui.painter().layout_no_wrap(text, font, color);
        let width = 8.0 + 6.0 + galley.size().x;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
        let cy = rect.center().y;
        ui.painter()
            .circle_filled(egui::pos2(rect.left() + 4.0, cy), 4.0, color);
        ui.painter().galley(
            egui::pos2(rect.left() + 14.0, cy - galley.size().y * 0.5),
            galley,
            color,
        );
    }

    // ------------------------------------------------------------ 二级 Tab

    fn tools_tabs(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let before = self.tools.tab;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (label, tab) in [("加密", ToolsTab::Seal), ("解密", ToolsTab::Reveal)] {
                if self.tools_tab(ui, label, tab) {
                    // 只切页签，不动已选的源 / 输出 / 参数
                    self.tools.tab = tab;
                }
            }
        });
        if self.tools.tab != before {
            // 换页签：原图 / 混淆效果 两张卡片都要换内容，立刻重画
            self.preview_now(ctx);
        }
    }

    /// 二级 Tab：选中 = BRAND 文字 + 下方 2px BRAND 条，未选中 = TEXT_2。
    fn tools_tab(&self, ui: &mut egui::Ui, label: &str, tab: ToolsTab) -> bool {
        let font = egui::FontId::new(theme::FS_BODY, egui::FontFamily::Proportional);
        let text_w = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font.clone(), theme::text_2())
            .size()
            .x;
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(text_w + TAB_PAD_X * 2.0, TAB_H),
            egui::Sense::click(),
        );
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = self.tools.tab == tab;
        let color = if active {
            theme::brand()
        } else if resp.hovered() {
            theme::text()
        } else {
            theme::text_2()
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, color);
        ui.painter()
            .galley(rect.center() - galley.size() * 0.5, galley, color);
        if active {
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + 12.0, rect.max.y - 2.0),
                egui::vec2(rect.width() - 24.0, 2.0),
            );
            ui.painter().rect_filled(bar, 0.0, theme::brand());
        }
        resp.clicked()
    }

    // ------------------------------------------------------------ 两栏 / 单栏骨架

    /// 左右两栏：左 560 固定 + 右自适应（窗口 1024 宽时右栏约 392）。
    fn tools_two_cols(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32, height: f32) {
        let left_w = FORM_COL_W;
        let right_w = (width - left_w - COL_GAP).max(280.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    self.tools_left_col(ui, ctx, left_w, height);
                },
            );
            ui.add_space(COL_GAP);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    self.tools_preview_col(ui, right_w, height);
                },
            );
        });
    }

    /// 窄窗回退：单列、表单居中 720，预览接在下面。
    fn tools_single_col(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32) {
        let content_w = width.min(SINGLE_MAX_W);
        let left = ((width - content_w) * 0.5).max(0.0);
        egui::ScrollArea::vertical()
            .id_salt("tools-single-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(left);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                        ui.set_width(content_w);
                        self.tools_left_body(ui, ctx, content_w);
                        ui.add_space(16.0);
                        let stack_h = SINGLE_CARD_H * 2.0 + GAP + PREVIEW_NOTE_H + GAP;
                        self.tools_preview_col(ui, content_w, stack_h);
                    });
                });
                ui.add_space(PAGE_PAD);
            });
    }

    /// 左栏：滚动容器（表单 + 进度 + 结果 + 状态文案）。
    fn tools_left_col(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32, height: f32) {
        // 预留 6px 给竖向滚动条，避免卡片被条压住
        let inner_w = (width - 6.0).max(240.0);
        egui::ScrollArea::vertical()
            .id_salt("tools-left-scroll")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                self.tools_left_body(ui, ctx, inner_w);
                ui.add_space(PAGE_PAD);
            });
    }

    /// 表单卡片 + 进度 + 结果 + 一句状态文案（两栏 / 单栏共用，版式差异由宽度决定）。
    fn tools_left_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32) {
        let before = self.preview_signature();
        egui::Frame::none()
            .fill(theme::bg_container())
            .stroke(egui::Stroke::new(1.0_f32, theme::border()))
            .rounding(egui::Rounding::same(theme::RADIUS_MD))
            .inner_margin(egui::Margin::same(CARD_PAD))
            .show(ui, |ui| {
                // 扣掉左右内边距和 1px 描边，避免卡片顶到滚动条
                ui.set_width(width - CARD_PAD * 2.0 - 2.0);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                self.tools_form(ui, ctx);
            });
        // 方式 / 块大小 / 源变了 → 起 400ms 防抖（换源、换页签已在事件处立刻刷过）
        if self.preview_signature() != before {
            self.preview_dirty();
            // 用户停手后 egui 会空闲，这里自己把下一帧约出来，防抖到点才有人检查
            ctx.request_repaint_after(Duration::from_millis(PREVIEW_TICK_MS));
        }

        if self.tools.job.is_some() {
            ui.add_space(16.0);
            self.tools_progress(ui, width);
        }
        if self.tools.last.is_some() {
            ui.add_space(16.0);
            self.tools_result(ui, width);
        }

        if !self.tools.status.is_empty() {
            ui.add_space(GAP);
            let color = if self.tools.status_err {
                theme::error()
            } else {
                theme::text_2()
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(self.tools.status.clone())
                        .size(theme::FS_AUX)
                        .color(color),
                )
                .wrap(),
            );
        }
    }

    // ------------------------------------------------------------ 预览栏

    /// 右栏：卡片 + 底部说明。加密页两张上下各半高，解密页只有一张「解密后预览」。
    fn tools_preview_col(&mut self, ui: &mut egui::Ui, width: f32, height: f32) {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
        let seal = self.tools.tab == ToolsTab::Seal;
        let cards_h = (height - PREVIEW_NOTE_H - GAP).max(120.0);

        if seal {
            let each = ((cards_h - GAP) * 0.5).max(96.0);
            preview_card(
                ui,
                egui::vec2(width, each),
                "原图",
                self.tools.preview_src_tex.as_ref(),
                PREVIEW_EMPTY,
            );
            ui.add_space(GAP);
            let out_empty = if self.tools.preview_src_tex.is_some() {
                "正在生成混淆预览…"
            } else {
                PREVIEW_EMPTY
            };
            preview_card(
                ui,
                egui::vec2(width, each),
                "混淆效果",
                self.tools.preview_out_tex.as_ref(),
                out_empty,
            );
        } else {
            // 解密页：源是混淆图，只有「解密后预览」一个位置；
            // state 不生成解密预览，所以这里退一步显示源纹理，说明行会标注。
            preview_card(
                ui,
                egui::vec2(width, cards_h),
                "解密后预览",
                self.tools
                    .preview_out_tex
                    .as_ref()
                    .or(self.tools.preview_src_tex.as_ref()),
                PREVIEW_EMPTY,
            );
        }

        ui.add_space(GAP);
        // 底部说明行：有内容才画，没有就空着（高度已预留，不会跳）
        let mut note = self.tools.preview_note.clone();
        if !seal && self.tools.preview_out_tex.is_none() && self.tools.preview_src_tex.is_some() {
            note.push_str("（当前显示源图，解密结果点「开始处理」后查看）");
        }
        if !note.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(note)
                        .size(theme::FS_AUX)
                        .color(theme::text_2()),
                )
                .truncate(),
            );
        }
    }

    // ------------------------------------------------------------ 预览防抖

    /// 预览缓存键：页签 + 混淆方式 + 块大小 + 源目录 + 源文件。
    fn preview_signature(&self) -> String {
        let tab = match self.tools.tab {
            ToolsTab::Seal => "seal",
            ToolsTab::Reveal => "reveal",
        };
        let dir = self
            .tools
            .src_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let file = self
            .tools
            .src_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        format!("{tab}|{}|{}|{dir}|{file}", self.tools.mode, self.tools.block)
    }

    /// 参数变化：只记时间戳，400ms 后再真正重算。
    fn preview_dirty(&mut self) {
        self.tools.preview_at = Some(Instant::now());
    }

    /// 立刻重算（换源 / 换页签 / 首帧）。
    fn preview_now(&mut self, ctx: &egui::Context) {
        self.tools.preview_at = None;
        self.tools.preview_key = Some(self.preview_signature());
        self.refresh_tools_preview(ctx);
    }

    /// 每帧调用：签名变了且防抖到点就重算，否则排一次 80ms 后的重绘。
    fn preview_tick(&mut self, ctx: &egui::Context) {
        let sig = self.preview_signature();
        if self.tools.preview_key.as_deref() == Some(sig.as_str()) {
            // 已经是这版参数的图了，顺手清掉可能残留的防抖计时
            self.tools.preview_at = None;
            return;
        }
        match self.tools.preview_at {
            Some(at) if at.elapsed() < Duration::from_millis(PREVIEW_DEBOUNCE_MS) => {
                ctx.request_repaint_after(Duration::from_millis(PREVIEW_TICK_MS));
            }
            _ => {
                self.tools.preview_at = None;
                self.tools.preview_key = Some(sig);
                self.refresh_tools_preview(ctx);
            }
        }
    }

    // ------------------------------------------------------------ 表单卡片

    fn tools_form(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let seal = self.tools.tab == ToolsTab::Seal;

        // 处理方式
        form_row(ui, "处理方式", |ui| {
            // 选中项文字在 egui 里默认取 strong_text_color（品牌蓝），这里按 DESIGN 保持正文色
            ui.scope(|ui| {
                ui.visuals_mut().widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, theme::text());
                ui.radio_value(&mut self.tools.scope, Scope::Single, theme::body("单个文件"));
                ui.add_space(24.0);
                ui.radio_value(&mut self.tools.scope, Scope::Folder, theme::body("文件夹批量"));
            });
        });
        ui.add_space(GAP);

        // 源
        let single = self.tools.scope == Scope::Single;
        form_row(ui, "源", |ui| {
            let btn = if single { "选择文件…" } else { "选择文件夹…" };
            if ui.add(theme::secondary(btn)).clicked() {
                let picked = if single {
                    rfd::FileDialog::new()
                        .add_filter("图片", &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif"])
                        .pick_file()
                        // 选完文件把父目录同时记进 src_dir：批量任务只认目录
                        .map(|file| (file.parent().map(Path::to_path_buf), Some(file)))
                } else {
                    rfd::FileDialog::new()
                        .pick_folder()
                        .map(|dir| (Some(dir), None))
                };
                if let Some((dir, file)) = picked {
                    self.tools.src_dir = dir;
                    self.tools.src_file = file;
                    // 换源：丢掉旧纹理并立刻重画，不等 400ms 防抖
                    self.tools.preview_src_id = None;
                    self.preview_now(ctx);
                }
            }
            ui.add_space(8.0);
            let shown = if single {
                self.tools
                    .src_file
                    .as_ref()
                    .map(|p| short_path(&p.display().to_string(), 56))
            } else {
                self.tools
                    .src_dir
                    .as_ref()
                    .map(|p| short_path(&p.display().to_string(), 56))
            };
            match shown {
                Some(text) => value_label(ui, text, theme::text()),
                None => value_label(ui, String::from("未选择"), theme::text_3()),
            }
        });
        ui.add_space(GAP);

        // 输出目录
        form_row(ui, "输出目录", |ui| {
            if ui.add(theme::secondary("选择文件夹…")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.tools.out_dir = Some(dir);
                }
            }
            ui.add_space(8.0);
            let sub = if seal { "veiled" } else { "restored" };
            match &self.tools.out_dir {
                Some(dir) => value_label(
                    ui,
                    short_path(&dir.display().to_string(), 56),
                    theme::text(),
                ),
                None => value_label(
                    ui,
                    format!("默认：源目录下 {sub}/"),
                    theme::text_3(),
                ),
            }
        });

        // 参数（仅加密）
        if seal {
            ui.add_space(GAP);
            form_row(ui, "混淆方式", |ui| {
                let current = MODES
                    .iter()
                    .find(|(id, _, _)| *id == self.tools.mode)
                    .map(|(_, name, _)| *name)
                    .unwrap_or("组合");
                egui::ComboBox::from_id_salt("tools-mode")
                    .selected_text(theme::body(current))
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for (id, name, _) in MODES.iter() {
                            ui.selectable_value(&mut self.tools.mode, *id, *name);
                        }
                    });
                ui.add_space(8.0);
                let hint = MODES
                    .iter()
                    .find(|(id, _, _)| *id == self.tools.mode)
                    .map(|(_, _, hint)| *hint)
                    .unwrap_or("");
                ui.add(
                    egui::Label::new(theme::aux_dim(hint))
                        .truncate()
                        .selectable(false),
                );
            });

            ui.add_space(GAP);
            let blockable = matches!(self.tools.mode, "block" | "combo");
            form_row(ui, "块大小", |ui| {
                ui.add_enabled_ui(blockable, |ui| {
                    // egui 默认滑块轨道取 theme 里的白色（在卡片上等于隐形），
                    // 这里按 DESIGN §5 的进度条配色重涂：槽 #e8e8e8、值 BRAND、细描边手柄。
                    ui.scope(|ui| {
                        let v = ui.visuals_mut();
                        v.widgets.inactive.bg_fill = theme::bg_active();
                        v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
                        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.5_f32, theme::brand());
                        v.widgets.hovered.bg_fill = theme::bg_active();
                        v.widgets.hovered.fg_stroke =
                            egui::Stroke::new(1.5_f32, theme::brand_hover());
                        v.widgets.active.bg_fill = theme::bg_active();
                        v.widgets.active.fg_stroke = egui::Stroke::new(1.5_f32, theme::brand());
                        v.widgets.noninteractive.fg_stroke =
                            egui::Stroke::new(1.0_f32, theme::border_strong());
                        v.selection.bg_fill = theme::brand();
                        v.slider_trailing_fill = true;

                        let spacing = &mut ui.spacing_mut();
                        spacing.slider_width = 200.0;
                        spacing.slider_rail_height = 4.0;
                        spacing.interact_size.y = 24.0;

                        ui.add(
                            egui::Slider::new(&mut self.tools.block, 2..=256)
                                .suffix(" px")
                                .clamping(egui::SliderClamping::Always),
                        );
                    });
                });
                ui.add_space(8.0);
                let hint = if blockable {
                    "边长越大，碎块越明显"
                } else {
                    "仅「方块重排」时生效"
                };
                ui.add(egui::Label::new(theme::aux_dim(hint)).truncate());
            });
        }

        // 密码
        ui.add_space(GAP);
        form_row(ui, "密码", |ui| {
            let edit_w = (ui.available_width() - 64.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(edit_w, theme::CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(edit_w);
                    let hint = if seal {
                        "留空 = 只置乱，不加密"
                    } else {
                        "输入加密时用的密码"
                    };
                    let _ = theme::input(ui, &mut self.tools.password, hint, !self.tools.show_pwd);
                },
            );
            let btn = if self.tools.show_pwd { "隐藏" } else { "显示" };
            if ui.add(theme::text_button(btn)).clicked() {
                self.tools.show_pwd = !self.tools.show_pwd;
            }
        });

        // 动作行：运行中「开始处理」变成禁用态 + Spinner + 处理中…，旁边出现「取消」
        ui.add_space(16.0);
        let running = self.tools.job.is_some();
        ui.horizontal(|ui| {
            if running {
                let _ = busy_button(ui, 112.0);
                ui.add_space(8.0);
                if ui
                    .add_sized(egui::vec2(88.0, theme::CONTROL_H), theme::secondary("取消"))
                    .clicked()
                {
                    if let Some(job) = &self.tools.job {
                        job.request_cancel();
                    }
                    self.tools.status = String::from("正在取消…");
                    self.tools.status_err = false;
                }
            } else if ui
                .add_sized(egui::vec2(112.0, theme::CONTROL_H), theme::primary("开始处理"))
                .clicked()
            {
                if self.tools.scope == Scope::Single {
                    self.run_single();
                } else {
                    self.start_tools_job(ctx);
                }
            }
        });

        ui.add_space(GAP);
        ui.label(theme::aux_dim(if seal {
            "输出文件：<原名>.veil.png（尺寸不变，任何看图软件都能打开）"
        } else {
            "输出文件：<原名>.restored.png（与原件逐像素一致）"
        }));
    }

    // ------------------------------------------------------------ 进度区

    fn tools_progress(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(job) = self.tools.job.as_ref() else {
            return;
        };
        progress_block(
            ui,
            width,
            job.ratio(),
            job.done,
            job.total,
            &job.current,
            job.failed,
            job.skipped,
        );
    }

    // ------------------------------------------------------------ 结果区

    fn tools_result(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(rep) = self.tools.last.as_ref() else {
            return;
        };
        let ok = rep.done.saturating_sub(rep.failed + rep.skipped);
        let secs = rep.ms as f64 / 1000.0;
        let failed = rep.failed > 0;

        ui.horizontal(|ui| {
            ui.label(theme::subtitle("处理结果"));
            ui.add_space(8.0);
            if failed {
                theme::tag(ui, "有失败", theme::TagKind::Danger);
            } else {
                theme::tag(ui, "全部成功", theme::TagKind::Success);
            }
            if rep.skipped > 0 {
                ui.add_space(4.0);
                theme::tag(ui, "有跳过", theme::TagKind::Neutral);
            }
        });
        ui.add_space(8.0);

        // 整行色块：全成功绿底，有失败红底 + 最多 5 条错误
        let (fill, fg) = if failed {
            (theme::error_light(), theme::error())
        } else {
            (theme::success_light(), theme::success())
        };
        let summary = if failed {
            format!(
                "成功 {ok} 张 · 跳过 {} 张 · 失败 {} 张，用时 {secs:.1} s",
                rep.skipped, rep.failed
            )
        } else {
            format!("成功 {ok} 张，用时 {secs:.1} s")
        };
        egui::Frame::none()
            .fill(fill)
            .rounding(egui::Rounding::same(theme::RADIUS_SM))
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.set_width((width - 24.0 - 2.0).max(120.0));
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                ui.add(egui::Label::new(
                    egui::RichText::new(summary)
                        .size(theme::FS_BODY)
                        .color(fg),
                ));
                if failed {
                    for (i, err) in rep.errors.iter().take(5).enumerate() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "{}. {}",
                                    i + 1,
                                    theme::ellipsis(err, 52)
                                ))
                                .size(theme::FS_AUX)
                                .color(fg),
                            )
                            .truncate(),
                        );
                    }
                    if rep.errors.len() > 5 {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(
                            egui::RichText::new(format!(
                                "还有 {} 条错误未显示",
                                rep.errors.len() - 5
                            ))
                            .size(theme::FS_AUX)
                            .color(fg),
                        ));
                    }
                }
            });
    }

    // ------------------------------------------------------------ 单文件处理

    /// 单文件模式：`start_tools_job` 只接受目录，所以这里直接走 `veil` 处理这一个文件
    /// （ACC-08 / ACC-09 的「成功 1」与 `<原名>.veil.png` / `<原名>.restored.png` 命名）。
    fn run_single(&mut self) {
        let Some(src) = self.tools.src_file.clone() else {
            self.tools.status = String::from("先选一个文件");
            self.tools.status_err = true;
            return;
        };
        let started = std::time::Instant::now();
        let seal = self.tools.tab == ToolsTab::Seal;
        let name = src
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_owned();
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_owned();
        let out_name = if seal {
            format!("{stem}.veil.png")
        } else {
            format!("{}.restored.png", stem.replace(".veil", ""))
        };
        let dst_dir = self.tools.out_dir.clone().unwrap_or_else(|| {
            src.parent()
                .unwrap_or_else(|| Path::new("."))
                .join(if seal { "veiled" } else { "restored" })
        });

        let raw = match std::fs::read(&src) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.single_failed(&name, format!("读取失败：{e}"), started.elapsed().as_millis());
                return;
            }
        };
        let produced = if seal {
            veil::seal(&raw, self.tools.mode, self.tools.block, &self.tools.password, None)
                .map(|out| out.png)
        } else {
            veil::reveal(&raw, &self.tools.password).map(|(png, _)| png)
        };
        let bytes = match produced {
            Ok(bytes) => bytes,
            Err(e) => {
                self.single_failed(&name, e, started.elapsed().as_millis());
                return;
            }
        };

        let target = dst_dir.join(&out_name);
        let written = std::fs::create_dir_all(&dst_dir).and_then(|_| std::fs::write(&target, &bytes));
        let ms = started.elapsed().as_millis();
        match written {
            Ok(_) => {
                self.tools.status = format!("完成：成功 1 · 跳过 0 · 失败 0（{ms} ms）");
                self.tools.status_err = false;
                self.tools.last = Some(BatchReport {
                    total: 1,
                    done: 1,
                    failed: 0,
                    skipped: 0,
                    errors: Vec::new(),
                    ms,
                });
                self.toast = Some((
                    format!("已输出 {}", short_path(&target.display().to_string(), 60)),
                    false,
                    4.0,
                ));
            }
            Err(e) => self.single_failed(&name, format!("写入失败：{e}"), ms),
        }
    }

    fn single_failed(&mut self, name: &str, err: String, ms: u128) {
        self.tools.status = format!("失败：{err}");
        self.tools.status_err = true;
        self.tools.last = Some(BatchReport {
            total: 1,
            done: 1,
            failed: 1,
            skipped: 0,
            errors: vec![format!("{name}: {err}")],
            ms,
        });
    }
}

// ---------------------------------------------------------------- 预览卡片

/// 一张预览卡片：白底、圆角 6、1px BORDER，左上角 12px 标签，图片等比缩放居中。
fn preview_card(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    label: &str,
    tex: Option<&egui::TextureHandle>,
    empty: &str,
) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let rounding = egui::Rounding::same(theme::RADIUS_MD);
    let painter = ui.painter();
    painter.rect_filled(rect, rounding, theme::bg_container());
    painter.rect_stroke(
        rect,
        rounding,
        egui::Stroke::new(1.0_f32, theme::border()),
    );

    let font = egui::FontId::new(theme::FS_AUX, egui::FontFamily::Proportional);
    painter.text(
        egui::pos2(rect.left() + PREVIEW_PAD, rect.top() + PREVIEW_PAD),
        egui::Align2::LEFT_TOP,
        label,
        font.clone(),
        theme::text_2(),
    );

    // 图片可用区：扣掉内边距 + 左上角标签那一行
    let box_rect = egui::Rect::from_min_max(
        egui::pos2(
            rect.left() + PREVIEW_PAD,
            rect.top() + PREVIEW_PAD + PREVIEW_LABEL_H,
        ),
        egui::pos2(rect.right() - PREVIEW_PAD, rect.bottom() - PREVIEW_PAD),
    );
    if box_rect.width() < 16.0 || box_rect.height() < 16.0 {
        return;
    }

    match tex {
        Some(tex) if tex.size_vec2().x > 0.0 && tex.size_vec2().y > 0.0 => {
            let ts = tex.size_vec2();
            // 等比放进可用区；小图不放大，避免糊成一片
            let scale = (box_rect.width() / ts.x)
                .min(box_rect.height() / ts.y)
                .min(1.0);
            let draw = egui::vec2((ts.x * scale).max(1.0), (ts.y * scale).max(1.0));
            let img_rect = egui::Rect::from_center_size(box_rect.center(), draw);
            painter.image(
                tex.id(),
                img_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                theme::on_brand(),
            );
        }
        _ => {
            painter.text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                empty,
                font,
                theme::text_3(),
            );
        }
    }
}

/// 运行中的「开始处理」：禁用色底 + 小 Spinner + 「处理中…」。
fn busy_button(ui: &mut egui::Ui, width: f32) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, theme::CONTROL_H), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        egui::Rounding::same(theme::RADIUS_SM),
        theme::text_disabled(),
    );
    let spin = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        egui::vec2(12.0, 12.0),
    );
    egui::Spinner::new()
        .size(12.0)
        .color(theme::on_brand())
        .paint_at(ui, spin);
    painter.text(
        egui::pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "处理中…",
        egui::FontId::new(theme::FS_BODY, egui::FontFamily::Proportional),
        theme::on_brand(),
    );
    resp
}

// ---------------------------------------------------------------- 小工具

/// 进度区：当前文件名（上方一行）+ 进度条 + 右侧百分比 + 三色计数。
fn progress_block(
    ui: &mut egui::Ui,
    width: f32,
    ratio: f32,
    done: usize,
    total: usize,
    current: &str,
    failed: usize,
    skipped: usize,
) {
    theme::divider(ui);
    ui.add_space(GAP);

    // 条上方：当前文件名，超过 40 字省略
    let name = if current.is_empty() {
        String::from("准备中…")
    } else {
        theme::ellipsis(current, 40)
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(name)
                .size(theme::FS_AUX)
                .color(theme::text()),
        )
        .truncate(),
    );
    ui.add_space(6.0);

    // 条 + 条右的百分比（theme::progress 只画 6px 高的条，文字自己叠）
    let pct = format!("{}%", (ratio.clamp(0.0, 1.0) * 100.0).round() as i32);
    let pct_w = 40.0;
    let bar_w = (width - pct_w - 8.0).max(80.0);
    let top = ui.cursor().min;
    theme::progress(ui, ratio, bar_w);
    ui.painter().text(
        egui::pos2(top.x + bar_w + 8.0, top.y + 3.0),
        egui::Align2::LEFT_CENTER,
        pct,
        egui::FontId::new(theme::FS_AUX, egui::FontFamily::Proportional),
        theme::text_2(),
    );

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(theme::aux(format!("已完成 {done} / {total}")));
        ui.label(theme::aux_dim("·"));
        tally(ui, "成功", done.saturating_sub(failed + skipped), theme::success());
        ui.label(theme::aux_dim("·"));
        tally(ui, "跳过", skipped, theme::warning());
        ui.label(theme::aux_dim("·"));
        tally(ui, "失败", failed, theme::error());
    });
}

/// 一行表单：左侧固定宽度标签（14px 正文色），右侧控件，行高 32。
fn form_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(LABEL_W, theme::CONTROL_H),
            egui::Sense::hover(),
        );
        ui.painter().text(
            egui::pos2(rect.min.x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::new(theme::FS_BODY, egui::FontFamily::Proportional),
            theme::text(),
        );
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui);
    });
}

/// 值文字：12px，超出宽度自动省略号（ACC-24）。
fn value_label(ui: &mut egui::Ui, text: String, color: egui::Color32) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(theme::FS_AUX)
                .color(color),
        )
        .truncate(),
    );
}

/// 计数（成功 / 跳过 / 失败）：为 0 时降到 TEXT_3，避免零值抢注意力。
fn tally(ui: &mut egui::Ui, label: &str, n: usize, color: egui::Color32) {
    let color = if n == 0 { theme::text_3() } else { color };
    ui.label(
        egui::RichText::new(format!("{label} {n}"))
            .size(theme::FS_AUX)
            .color(color),
    );
}

/// 长路径从左侧省略，保住最能说明问题的文件名（`…\folder\photo.png`）。
fn short_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_owned();
    }
    let keep: String = path.chars().skip(count - max_chars + 1).collect();
    format!("…{keep}")
}
