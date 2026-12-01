//! 图库（主界面）：左侧缩略图栏 + 右侧大图查看器。
//!
//! 覆盖 `docs/ACCEPTANCE.md` ACC-01 ~ ACC-07 里属于内容区的部分：
//!   ACC-01 载入后出现缩略图列表（数量由 `load_dir` 决定，这里只负责画）
//!   ACC-02 缩略图列表（65 行高、选中态 `BRAND_LIGHT` + 2px `BRAND` 左边条）
//!   ACC-03 点击切换大图（翻页按钮 / ←→ 在 `main.rs`，这里保证切换后状态重置）
//!   ACC-04 滚轮缩放 0.1~8.0（Ctrl+滚轮同效）、拖拽平移、双击切换 适应/100%
//!   ACC-05 `0` 适应、`1` 100%、`+`/`-` 缩放、`Esc` 清除提示
//!   ACC-06 状态栏信息由 `main.rs` 渲染，这里维护 `dims` / `viewer` 状态
//!   ACC-07 加密图的锁定浮层与解锁
//!
//! 左栏可折叠：`app.sidebar_open`（顶栏 ☰ 切换）为 false 时宽度收到 0，
//! 大图区拿到整幅宽度；中间的过渡由 `ctx.animate_bool` 补间。
//!
//! 颜色、字号、间距一律取自 `theme`，不写死色值（ACC-20/21/22/23）。

use eframe::egui;

use crate::state::{App, Lock};
use crate::theme;

// ---------------------------------------------------------------- 常量

/// 缩略图行高（缩略图 56 + 上下各 4）。
const ROW_H: f32 = 64.0;
/// 缩略图边长。
const THUMB: f32 = 56.0;
/// 行内边距。
const PAD: f32 = 8.0;
/// 大图区四周留白。
const CANVAS_PAD: f32 = 24.0;
/// 锁定卡片宽度。
const CARD_W: f32 = 360.0;
/// 缩放范围。
const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 8.0;
/// 滚轮灵敏度：缩放因子 = exp(滚动量 × 该值)。
/// egui 里一格滚轮 ≈ 50 pt，即每格约 1.16×，从适应（≈0.3）滚到 8× 约 22 格。
const WHEEL_SENS: f32 = 0.003;
/// 每帧最多补几张缩略图。
const THUMB_BUDGET: usize = 8;

const ID_SCROLL: &str = "iveil-lib-scroll-y";
const ID_SELECTED: &str = "iveil-lib-selected";
const ID_THUMB_MISSING: &str = "iveil-lib-thumb-missing";
const ID_THUMB_STALL: &str = "iveil-lib-thumb-stall";
const ID_CARD_H: &str = "iveil-lib-card-h";

// ---------------------------------------------------------------- 入口

impl App {
    pub fn ui_library(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let area = ui.max_rect();
        if area.width() < 2.0 || area.height() < 2.0 {
            return;
        }

        // ---- 侧栏折叠：t = 0 收起 / 1 展开（animate_bool 自己补间，动画期间会持续重绘） ----
        let t = ctx
            .animate_bool(egui::Id::new("sidebar"), self.sidebar_open)
            .clamp(0.0, 1.0);
        let open_w = theme::SIDEBAR_W.min((area.width() * 0.5).max(160.0));
        // 完全展开时用整宽，免得 1px 分割线落在半像素上
        let side_w = if t >= 0.999 {
            open_w
        } else {
            (open_w * t).max(0.0)
        };
        let show_side = side_w > 0.5;

        // 栏内内容始终按「展开宽度」排版，动画中只裁切不重排（文字不会跟着抖）；
        // 可见的只有 side_w 宽那一截。收起时 side_w = 0，什么都不画。
        let content = egui::Rect::from_min_size(area.min, egui::vec2(open_w, area.height()));
        let side = egui::Rect::from_min_size(area.min, egui::vec2(side_w, area.height()));
        // 大图区紧贴左栏右边；收起时 side.max.x == area.min.x，即占满整幅宽度
        let view = egui::Rect::from_min_max(egui::pos2(side.max.x, area.min.y), area.max);

        let painter = ui.painter();
        painter.rect_filled(view, 0.0, theme::bg_page());
        if show_side {
            // 左 白底 + 右侧 1px 分割
            painter.rect_filled(side, 0.0, theme::bg_container());
            if side_w >= 2.0 {
                painter.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(side.max.x - 1.0, side.min.y), side.max),
                    0.0,
                    theme::border(),
                );
            }
        }

        self.viewer_keys(ctx);
        // 折叠时照样补缩略图：重新展开不用等，`pending_thumbs` 也能正常收尾（截图模式靠它判断能否落盘）
        self.fill_thumbs(ctx, area.height());
        if show_side {
            // 侧栏头：图片数 + 折叠按钮（按钮贴着它收缩的对象，不占顶栏的品牌位）
            let head_h = 36.0_f32;
            let head = egui::Rect::from_min_size(side.min, egui::vec2(side_w, head_h));
            {
                let painter = ui.painter();
                painter.text(
                    egui::pos2(side.min.x + 12.0, head.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("图片 {}", self.lib.items.len()),
                    egui::FontId::new(theme::FS_AUX, egui::FontFamily::Proportional),
                    theme::text_2(),
                );
            }
            if side_w > 70.0 {
                let btn = egui::Rect::from_min_size(
                    egui::pos2(side.max.x - 34.0, head.center().y - 12.0),
                    egui::vec2(24.0, 24.0),
                );
                let resp = ui.interact(
                    btn,
                    egui::Id::new("veil-collapse"),
                    egui::Sense::click(),
                );
                if resp.hovered() {
                    ui.painter().rect_filled(btn, theme::RADIUS_SM, theme::bg_hover());
                }
                ui.painter().text(
                    btn.center(),
                    egui::Align2::CENTER_CENTER,
                    "‹",
                    egui::FontId::new(theme::FS_SUBTITLE, egui::FontFamily::Proportional),
                    if resp.hovered() {
                        theme::brand()
                    } else {
                        theme::text_2()
                    },
                );
                if resp.clicked() {
                    self.sidebar_open = false;
                }
            }
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(side.min.x, head.max.y - 1.0),
                    egui::pos2(side.max.x, head.max.y),
                ),
                0.0,
                theme::border(),
            );
            let body = egui::Rect::from_min_max(
                egui::pos2(content.min.x, content.min.y + head_h),
                content.max,
            );
            self.ui_thumb_list(ui, ctx, body, side);
        } else {
            // 收起态：图片区左上角留一个展开按钮
            let btn = egui::Rect::from_min_size(
                egui::pos2(view.min.x + 8.0, view.min.y + 8.0),
                egui::vec2(26.0, 26.0),
            );
            let resp = ui.interact(btn, egui::Id::new("veil-expand"), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(btn, theme::RADIUS_SM, theme::bg_hover());
            }
            ui.painter().text(
                btn.center(),
                egui::Align2::CENTER_CENTER,
                "›",
                egui::FontId::new(theme::FS_SUBTITLE, egui::FontFamily::Proportional),
                if resp.hovered() {
                    theme::brand()
                } else {
                    theme::text_3()
                },
            );
            if resp.clicked() {
                self.sidebar_open = true;
            }
        }
        self.ui_canvas(ui, ctx, view);
    }

    // ------------------------------------------------------------ 键盘

    /// 查看器快捷键（←/→ 翻页由 `main.rs` 处理，这里只做缩放/复位）。
    fn viewer_keys(&mut self, ctx: &egui::Context) {
        if self.lib.items.is_empty() {
            return;
        }
        // 正在输入密码时不吃按键
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        // Ctrl/⌘ 组合留给 egui 自己的整窗缩放
        if ctx.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            return;
        }
        let (fit, one, zoom_in, zoom_out, esc) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Num0),
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if fit {
            self.viewer.fit = true;
            self.viewer.zoom = 1.0;
            self.viewer.offset = egui::Vec2::ZERO;
        }
        if one {
            self.viewer.fit = false;
            self.viewer.zoom = 1.0;
            self.viewer.offset = egui::Vec2::ZERO;
        }
        if zoom_in {
            self.viewer.fit = false;
            self.viewer.zoom = (self.viewer.zoom * 1.25).clamp(ZOOM_MIN, ZOOM_MAX);
        }
        if zoom_out {
            self.viewer.fit = false;
            self.viewer.zoom = (self.viewer.zoom / 1.25).clamp(ZOOM_MIN, ZOOM_MAX);
        }
        if esc {
            if let Some(item) = self.lib.items.get_mut(self.lib.selected) {
                if item.is_veil && item.lock != Lock::Unlocked {
                    item.note.clear();
                }
            }
        }
    }

    // ------------------------------------------------------------ 缩略图生成

    /// 给「当前可见的、还没有缩略图」的条目补生成，每帧最多 `THUMB_BUDGET` 张。
    fn fill_thumbs(&mut self, ctx: &egui::Context, view_h: f32) {
        let n = self.lib.items.len();
        if n == 0 {
            self.lib.pending_thumbs = false;
            return;
        }

        let offset = ctx
            .memory(|m| m.data.get_temp::<f32>(egui::Id::new(ID_SCROLL)))
            .unwrap_or(0.0);
        let first = ((offset / ROW_H).floor().max(0.0) as usize).min(n - 1);
        let span = (view_h / ROW_H).ceil().max(1.0) as usize + 2;
        let last = (first + span).min(n);

        let missing_here: Vec<usize> = (first..last)
            .filter(|i| self.lib.items[*i].thumb.is_none())
            .take(THUMB_BUDGET)
            .collect();

        let mut progressed = false;
        for i in missing_here {
            self.ensure_thumb(ctx, i);
            if self.lib.items[i].thumb.is_some() {
                progressed = true;
            }
        }

        // 可见行的尺寸小字：混淆图取 meta（不用解密），普通图只读文件头
        for i in first..last {
            if self.lib.items[i].dims.is_some() {
                continue;
            }
            let from_meta = self.lib.items[i].meta.as_ref().map(|m| (m.w, m.h));
            let dims = match from_meta {
                Some(d) if d.0 > 0 && d.1 > 0 => Some(d),
                _ => image::image_dimensions(&self.lib.items[i].path).ok(),
            };
            if let Some(d) = dims {
                self.lib.items[i].dims = Some(d);
            }
        }

        if !self.lib.pending_thumbs {
            return;
        }

        let missing = self.lib.items.iter().filter(|it| it.thumb.is_none()).count();
        if missing == 0 {
            self.lib.pending_thumbs = false;
            ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new(ID_THUMB_MISSING), 0usize));
            return;
        }

        let prev = ctx
            .memory(|m| m.data.get_temp::<usize>(egui::Id::new(ID_THUMB_MISSING)))
            .unwrap_or(usize::MAX);
        ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new(ID_THUMB_MISSING), missing));

        if progressed || prev != missing {
            ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new(ID_THUMB_STALL), 0u32));
        } else {
            // 连续几帧毫无进展（例如解码失败的坏图）：停止等待，避免一直挂着“生成中”
            let stall = ctx
                .memory(|m| m.data.get_temp::<u32>(egui::Id::new(ID_THUMB_STALL)))
                .unwrap_or(0)
                + 1;
            ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new(ID_THUMB_STALL), stall));
            if stall >= 3 {
                self.lib.pending_thumbs = false;
            }
        }
        if self.lib.pending_thumbs {
            ctx.request_repaint();
        }
    }

    // ------------------------------------------------------------ 缩略图栏

    fn ui_thumb_list(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        content: egui::Rect,
        visible: egui::Rect,
    ) {
        let mut list = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("iveil-list")
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        // 内容按展开宽度排好，只把折叠动画的可见部分裁出来
        list.set_clip_rect(visible);

        if self.lib.items.is_empty() {
            list.painter().text(
                visible.center(),
                egui::Align2::CENTER_CENTER,
                "还没有打开文件夹",
                egui::FontId::new(theme::FS_AUX, egui::FontFamily::Proportional),
                theme::text_3(),
            );
            return;
        }

        let prev_sel = ctx.memory(|m| m.data.get_temp::<usize>(egui::Id::new(ID_SELECTED)));
        let reveal = prev_sel != Some(self.lib.selected);

        let mut clicked: Option<usize> = None;
        let out = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_w = ui.available_width();
                for idx in 0..self.lib.items.len() {
                    if let Some(hit) = self.ui_thumb_row(ui, idx, row_w, reveal && idx == self.lib.selected) {
                        clicked = Some(hit);
                    }
                }
            });

        ctx.memory_mut(|m| {
            m.data.insert_temp(egui::Id::new(ID_SCROLL), out.state.offset.y);
            m.data.insert_temp(egui::Id::new(ID_SELECTED), self.lib.selected);
        });

        if let Some(i) = clicked {
            self.select_item(ctx, i);
        }
    }

    /// 画一行：56×56 缩略图 + 文件名 + 尺寸（可带加密标签）。
    fn ui_thumb_row(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        width: f32,
        reveal: bool,
    ) -> Option<usize> {
        let item = self.lib.items.get(idx)?;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, ROW_H), egui::Sense::click());
        if reveal {
            // 选中项变了就把它滚进视野（即使这一行当前不在可见范围内）
            resp.scroll_to_me(Some(egui::Align::Center));
        }
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let selected = idx == self.lib.selected;
        let painter = ui.painter().clone();

        if selected {
            painter.rect_filled(rect, 0.0, theme::brand_light());
            painter.rect_filled(
                egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())),
                0.0,
                theme::brand(),
            );
        } else if resp.hovered() {
            painter.rect_filled(rect, 0.0, theme::bg_hover());
        }

        let thumb_rect = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + PAD + THUMB * 0.5, rect.center().y),
            egui::vec2(THUMB, THUMB),
        );
        match &item.thumb {
            Some(tex) => {
                // 纹理矩形不能带 stroke（epaint 会把描边顶点塞进带纹理的 mesh），
                // 所以填充和 1px 边框分开画。
                painter.add(egui::Shape::Rect(egui::epaint::RectShape {
                    rect: thumb_rect,
                    rounding: egui::Rounding::same(theme::RADIUS_MD),
                    fill: theme::on_brand(),
                    stroke: egui::Stroke::NONE,
                    blur_width: 0.0,
                    fill_texture_id: tex.id(),
                    uv: cover_uv(tex.size_vec2(), THUMB),
                }));
                painter.rect_stroke(
                    thumb_rect,
                    theme::RADIUS_MD,
                    egui::Stroke::new(1.0_f32, theme::border()),
                );
            }
            None => {
                painter.rect_filled(thumb_rect, theme::RADIUS_MD, theme::bg_sunken());
            }
        }

        // 未解锁的混淆图不预览内容（缩略图是占位块）：盖一个小锁，和普通图区分开
        if item.is_veil && item.lock != Lock::Unlocked {
            draw_lock(
                &painter,
                egui::Rect::from_center_size(thumb_rect.center(), egui::vec2(24.0, 24.0)),
                theme::text_3(),
                theme::bg_sunken(),
            );
        }

        // 文字列：文件名 + 尺寸（+ 加密标签）
        let text_rect = egui::Rect::from_min_max(
            egui::pos2(thumb_rect.max.x + PAD, rect.min.y),
            egui::pos2(rect.max.x - PAD, rect.max.y),
        );
        let mut tui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("iveil-row", idx))
                .max_rect(text_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        tui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
        tui.spacing_mut().item_spacing.y = 4.0;
        let line_body = tui.text_style_height(&egui::TextStyle::Body);
        let line_aux = tui.text_style_height(&egui::TextStyle::Small);
        let block_h = line_body + 4.0 + line_aux.max(20.0);
        tui.add_space(((ROW_H - block_h) * 0.5).max(0.0));

        tui.add(
            egui::Label::new(
                egui::RichText::new(theme::ellipsis(&item.name, 18))
                    .size(theme::FS_BODY)
                    .color(theme::text()),
            )
            .truncate()
            .selectable(false),
        );
        tui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(item.display_size())
                        .size(theme::FS_AUX)
                        .color(theme::text_3()),
                )
                .selectable(false),
            );
            if item.is_veil {
                let unlocked = item.lock == Lock::Unlocked;
                theme::tag(
                    ui,
                    if unlocked { "已还原" } else { "加密" },
                    if unlocked {
                        theme::TagKind::Success
                    } else {
                        theme::TagKind::Danger
                    },
                );
            }
        });

        let hit = resp.clicked();
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if hit {
            Some(idx)
        } else {
            None
        }
    }

    // ------------------------------------------------------------ 大图区

    fn ui_canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: egui::Rect) {
        let mut canvas = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("iveil-canvas")
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        canvas.set_clip_rect(rect);

        if self.lib.items.is_empty() {
            self.ui_canvas_empty(&mut canvas, ctx, rect);
            return;
        }

        let idx = self.lib.selected;
        let (locked, tex, has_item) = match self.lib.items.get(idx) {
            Some(it) => (
                it.is_veil && it.lock != Lock::Unlocked,
                it.image.clone(),
                true,
            ),
            None => (false, None, false),
        };
        if !has_item {
            return;
        }

        if locked {
            self.ui_lock_card(&mut canvas, ctx, rect, idx);
            return;
        }

        match tex {
            Some(tex) => self.ui_image(&mut canvas, rect, tex),
            None => {
                canvas.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "无法显示这张图片",
                    egui::FontId::new(theme::FS_BODY, egui::FontFamily::Proportional),
                    theme::text_3(),
                );
            }
        }
    }

    /// 空态：提示 + 「打开文件夹」。
    fn ui_canvas_empty(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: egui::Rect) {
        let msg = if self.lib.dir.is_some() {
            "这个目录里没有图片"
        } else {
            "打开一个文件夹开始浏览"
        };
        let block_h = 20.0 + 12.0 + theme::CONTROL_H;
        let top = (rect.center().y - block_h * 0.5).max(rect.min.y + CANVAS_PAD);
        let block = egui::Rect::from_min_size(
            egui::pos2(rect.min.x, top),
            egui::vec2(rect.width(), block_h),
        );
        let mut eui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("iveil-empty")
                .max_rect(block)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        eui.spacing_mut().item_spacing.y = 12.0;
        eui.label(
            egui::RichText::new(msg)
                .size(theme::FS_BODY)
                .color(theme::text_2()),
        );
        if eui.add(theme::primary("打开文件夹")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                self.load_dir(ctx, &dir);
            }
        }
    }

    /// 大图：适应/缩放 + 滚轮缩放 + 拖拽平移 + 双击切换。
    fn ui_image(&mut self, ui: &mut egui::Ui, rect: egui::Rect, tex: egui::TextureHandle) {
        let tsize = tex.size_vec2();
        if tsize.x <= 0.0 || tsize.y <= 0.0 {
            return;
        }
        // 适应比例每帧按当前画布重算：侧栏一收，view 变宽，适应立刻跟着放大
        let avail = rect.shrink(CANVAS_PAD);
        let fit_scale = (avail.width() / tsize.x).min(avail.height() / tsize.y);

        let mut zoom = if self.viewer.fit {
            self.viewer.offset = egui::Vec2::ZERO;
            // 让状态栏的百分比等于实际显示比例（main.rs 直接读 viewer.zoom）
            self.viewer.zoom = fit_scale.clamp(ZOOM_MIN, ZOOM_MAX);
            fit_scale
        } else {
            self.viewer.zoom.clamp(ZOOM_MIN, ZOOM_MAX)
        };

        let resp = ui.interact(
            rect,
            egui::Id::new("iveil-canvas-interact"),
            egui::Sense::click_and_drag(),
        );

        // 滚轮缩放：普通滚轮和 Ctrl+滚轮一样（照片查看器的习惯），以指针为锚点
        if resp.hovered() {
            let (scroll, pos) = ui.input(|i| (i.raw_scroll_delta.y, i.pointer.hover_pos()));
            if scroll.abs() > 0.5 {
                // 这一帧的滚动由画布吃掉：外层（缩略图列表 / 以后的 ScrollArea）不会跟着滚
                ui.input_mut(|i| {
                    i.raw_scroll_delta = egui::Vec2::ZERO;
                    i.smooth_scroll_delta = egui::Vec2::ZERO;
                });

                let center = rect.center();
                let p = pos.unwrap_or(center);
                // 先夹进 0.1~8.0 再算偏移：到边界时 new_zoom == zoom，偏移一个像素都不动，不会抖
                let factor = (scroll * WHEEL_SENS).exp();
                let new_zoom = (zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
                if (new_zoom - zoom).abs() > 1e-4 {
                    // 指针下那一点在纹理坐标里的位置，缩放后尽量钉在原地
                    let anchor = (p - center - self.viewer.offset) / zoom;
                    self.viewer.fit = false;
                    self.viewer.zoom = new_zoom;
                    // 图比画布小节拍的那一轴直接夹回居中，避免把图拖出一片空白
                    let max_off = max_offset(tsize * new_zoom, rect);
                    self.viewer.offset = egui::vec2(
                        (p.x - center.x - anchor.x * new_zoom).clamp(-max_off.x, max_off.x),
                        (p.y - center.y - anchor.y * new_zoom).clamp(-max_off.y, max_off.y),
                    );
                }
            }
        }

        // 拖拽平移（图片装得下时偏移会被夹回 0）
        if !self.viewer.fit && resp.dragged_by(egui::PointerButton::Primary) {
            self.viewer.offset += resp.drag_delta();
        }

        // 双击：适应 <-> 100%
        if resp.double_clicked() {
            if self.viewer.fit {
                self.viewer.fit = false;
                self.viewer.zoom = 1.0;
            } else {
                self.viewer.fit = true;
            }
            self.viewer.offset = egui::Vec2::ZERO;
        }

        zoom = if self.viewer.fit {
            fit_scale
        } else {
            self.viewer.zoom.clamp(ZOOM_MIN, ZOOM_MAX)
        };
        let draw = tsize * zoom;

        // 不做滚动条：偏移夹在画布内
        let max_off = max_offset(draw, rect);
        if self.viewer.fit {
            self.viewer.offset = egui::Vec2::ZERO;
        } else {
            self.viewer.offset = egui::vec2(
                self.viewer.offset.x.clamp(-max_off.x, max_off.x),
                self.viewer.offset.y.clamp(-max_off.y, max_off.y),
            );
        }

        let img_rect = egui::Rect::from_center_size(rect.center() + self.viewer.offset, draw);
        ui.painter().image(
            tex.id(),
            img_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            theme::on_brand(),
        );

        if !self.viewer.fit && max_off.x + max_off.y > 0.0 {
            let icon = if resp.dragged_by(egui::PointerButton::Primary) {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            };
            resp.on_hover_cursor(icon);
        }
    }

    // ------------------------------------------------------------ 解锁浮层

    fn ui_lock_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: egui::Rect, idx: usize) {
        let Some(item) = self.lib.items.get(idx) else { return };
        let note = item.note.clone();
        let meta = item
            .meta
            .as_ref()
            .map(|m| format!("{} · 块 {} · {} × {}", mode_cn(&m.mode), m.block, m.w, m.h))
            .unwrap_or_default();
        let mut pwd = item.password.clone();

        // 高度用上一帧量到的高度（首帧用估算值），居中对齐不会跳
        let card_h = ctx
            .memory(|m| m.data.get_temp::<f32>(egui::Id::new(ID_CARD_H)))
            .unwrap_or(248.0);
        let card_w = CARD_W.min((rect.width() - 2.0 * CANVAS_PAD).max(240.0));
        let top = (rect.center().y - card_h * 0.5).max(rect.min.y + CANVAS_PAD);
        let card_rect = egui::Rect::from_min_size(
            egui::pos2(rect.center().x - card_w * 0.5, top),
            egui::vec2(card_w, card_h),
        );

        let mut cui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("iveil-lock")
                .max_rect(card_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        cui.spacing_mut().item_spacing.y = 0.0;

        let mut submit = false;
        let mut changed = false;
        let frame = egui::Frame::none()
            .fill(theme::bg_container())
            .stroke(egui::Stroke::new(1.0_f32, theme::border()))
            .rounding(egui::Rounding::same(theme::RADIUS_MD))
            .inner_margin(egui::Margin::same(24.0))
            .show(&mut cui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;

                // 锁图标（手绘路径，不用 emoji）
                paint_lock_icon(ui);
                ui.add_space(8.0);

                ui.add(
                    egui::Label::new(
                        egui::RichText::new("这张图已加密")
                            .size(theme::FS_SUBTITLE)
                            .color(theme::text()),
                    )
                    .selectable(false),
                );
                ui.add_space(8.0);
                if !meta.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(meta)
                                .size(theme::FS_AUX)
                                .color(theme::text_3()),
                        )
                        .selectable(false),
                    );
                }
                ui.add_space(12.0);

                let resp = theme::input(ui, &mut pwd, "输入密码", true);
                changed = resp.changed();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }

                if !note.is_empty() {
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&note)
                                .size(theme::FS_AUX)
                                .color(theme::error()),
                        )
                        .selectable(false),
                    );
                }
                ui.add_space(12.0);

                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), theme::CONTROL_H),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui.add(theme::primary("解锁")).clicked() {
                            submit = true;
                        }
                    },
                );
            });

        ctx.memory_mut(|m| {
            m.data
                .insert_temp(egui::Id::new(ID_CARD_H), frame.response.rect.height());
        });

        if submit {
            if let Some(item) = self.lib.items.get_mut(idx) {
                item.password = pwd;
            }
            self.unlock(ctx, idx);
        } else if changed {
            if let Some(item) = self.lib.items.get_mut(idx) {
                item.password = pwd;
            }
        }
    }
}

// ---------------------------------------------------------------- 小工具

/// 画布内允许的最大平移量：图比画布小的那一轴为 0（居中、拖不动）。
fn max_offset(draw: egui::Vec2, rect: egui::Rect) -> egui::Vec2 {
    egui::vec2(
        ((draw.x - rect.width()) * 0.5).max(0.0),
        ((draw.y - rect.height()) * 0.5).max(0.0),
    )
}

/// 让缩略图「填满」正方形时的 UV 裁剪（比例不同就居中裁切）。
fn cover_uv(size: egui::Vec2, target: f32) -> egui::Rect {
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    if size.x <= 0.0 || size.y <= 0.0 {
        return full;
    }
    let scale = (target / size.x).max(target / size.y);
    let w = (target / scale) / size.x;
    let h = (target / scale) / size.y;
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(w.min(1.0), h.min(1.0)))
}

/// 32×32 比例设计、按 rect 等比缩放的锁图标：圆角锁身 + 半圆锁梁 + 锁孔。
fn draw_lock(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32, hole: egui::Color32) {
    let s = (rect.width() / 32.0).max(0.05);
    let body = egui::Rect::from_min_size(
        egui::pos2(rect.min.x + 6.0 * s, rect.min.y + 15.0 * s),
        egui::vec2(20.0 * s, 14.0 * s),
    );
    painter.rect_filled(body, theme::RADIUS_SM * s, color);
    painter.circle_filled(
        egui::pos2(body.center().x, body.center().y - s),
        2.5 * s,
        hole,
    );

    let c = egui::pos2(rect.center().x, rect.min.y + 15.0 * s);
    let mut pts = Vec::with_capacity(19);
    for i in 0..=16 {
        let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 16.0);
        pts.push(egui::pos2(c.x + 8.0 * s * a.cos(), c.y + 8.0 * s * a.sin()));
    }
    painter.add(egui::Shape::line(
        pts,
        egui::Stroke::new((2.0 * s).max(1.0), color),
    ));
}

/// 卡片顶部的 32×32 锁图标（占好位置）。
fn paint_lock_icon(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    draw_lock(ui.painter(), rect, theme::brand(), theme::bg_container());
}

/// 混淆方式的中文名。
fn mode_cn(mode: &str) -> &'static str {
    match mode {
        "combo" => "组合",
        "block" => "分块",
        "pixel" => "像素",
        "hilbert" => "希尔伯特",
        "morton" => "莫顿",
        _ => "混淆",
    }
}