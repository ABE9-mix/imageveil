//! 设计令牌与基础组件（TDesign 风格，浅色 / 深色两套）。
//!
//! 颜色一律走这里的函数，不要在界面代码里写死色值——
//! 这样 `docs/DESIGN.md` 和实际渲染才对得上（验收 ACC-20/21/22/23），
//! 深色模式也只需要在这里换一套值。

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

static DARK: AtomicBool = AtomicBool::new(false);
static FONTS_READY: AtomicBool = AtomicBool::new(false);

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

#[inline]
fn pick(light: egui::Color32, dark: egui::Color32) -> egui::Color32 {
    if is_dark() {
        dark
    } else {
        light
    }
}

// ---------------------------------------------------------------- 色彩

pub fn brand() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x00, 0x52, 0xd9),
        egui::Color32::from_rgb(0x36, 0x6e, 0xf4),
    )
}

pub fn brand_hover() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x36, 0x6e, 0xf4),
        egui::Color32::from_rgb(0x61, 0x8d, 0xff),
    )
}

pub fn brand_light() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xf2, 0xf3, 0xff),
        egui::Color32::from_rgb(0x1a, 0x25, 0x40),
    )
}

pub fn brand_border() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xd9, 0xe1, 0xff),
        egui::Color32::from_rgb(0x2b, 0x3d, 0x66),
    )
}

pub fn success() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x2b, 0xa4, 0x71),
        egui::Color32::from_rgb(0x56, 0xc0, 0x8d),
    )
}

pub fn warning() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xe3, 0x73, 0x18),
        egui::Color32::from_rgb(0xfa, 0x95, 0x50),
    )
}

pub fn error() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xd5, 0x49, 0x41),
        egui::Color32::from_rgb(0xf6, 0x68, 0x5d),
    )
}

pub fn error_light() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xff, 0xf0, 0xed),
        egui::Color32::from_rgb(0x3a, 0x1f, 0x1d),
    )
}

pub fn success_light() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xe3, 0xf9, 0xe9),
        egui::Color32::from_rgb(0x16, 0x30, 0x1f),
    )
}

pub fn bg_page() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xf3, 0xf3, 0xf3),
        egui::Color32::from_rgb(0x18, 0x18, 0x18),
    )
}

pub fn bg_container() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xff, 0xff, 0xff),
        egui::Color32::from_rgb(0x24, 0x24, 0x24),
    )
}

pub fn bg_hover() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xf3, 0xf3, 0xf3),
        egui::Color32::from_rgb(0x2c, 0x2c, 0x2c),
    )
}

pub fn bg_active() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xe8, 0xe8, 0xe8),
        egui::Color32::from_rgb(0x39, 0x39, 0x39),
    )
}

pub fn bg_sunken() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xee, 0xee, 0xee),
        egui::Color32::from_rgb(0x1f, 0x1f, 0x1f),
    )
}

pub fn border() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xe8, 0xe8, 0xe8),
        egui::Color32::from_rgb(0x33, 0x33, 0x33),
    )
}

pub fn border_strong() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xdd, 0xdd, 0xdd),
        egui::Color32::from_rgb(0x4b, 0x4b, 0x4b),
    )
}

pub fn text() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x1a, 0x1a, 0x1a),
        egui::Color32::from_rgb(0xe8, 0xe8, 0xe8),
    )
}

pub fn text_2() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x66, 0x66, 0x66),
        egui::Color32::from_rgb(0xa0, 0xa0, 0xa0),
    )
}

pub fn text_3() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0x99, 0x99, 0x99),
        egui::Color32::from_rgb(0x75, 0x75, 0x75),
    )
}

pub fn text_disabled() -> egui::Color32 {
    pick(
        egui::Color32::from_rgb(0xc6, 0xc6, 0xc6),
        egui::Color32::from_rgb(0x5a, 0x5a, 0x5a),
    )
}

/// 品牌色底上的文字（恒白）。
pub fn on_brand() -> egui::Color32 {
    egui::Color32::from_rgb(0xff, 0xff, 0xff)
}

// ---------------------------------------------------------------- 尺寸

pub const TOPBAR_H: f32 = 36.0;
pub const STATUSBAR_H: f32 = 36.0;
pub const SIDEBAR_W: f32 = 240.0;
pub const CONTROL_H: f32 = 32.0;
pub const RADIUS_SM: f32 = 3.0;
pub const RADIUS_MD: f32 = 6.0;

pub const FS_TITLE: f32 = 20.0;
pub const FS_SUBTITLE: f32 = 16.0;
pub const FS_BODY: f32 = 14.0;
pub const FS_AUX: f32 = 12.0;

// ---------------------------------------------------------------- 字体

pub fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/msyhl.ttc",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/Deng.ttf",
    ];
    for path in candidates {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let mut fonts = egui::FontDefinitions::default();
        let mut data = egui::FontData::from_owned(bytes);
        data.index = 0;
        fonts.font_data.insert(String::from("cjk"), data);
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            f.insert(0, String::from("cjk"));
        }
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            f.push(String::from("cjk"));
        }
        ctx.set_fonts(fonts);
        return;
    }
}

// ---------------------------------------------------------------- 主题

/// 应用当前（浅/深）主题。切换模式后调用一次即可。
pub fn apply(ctx: &egui::Context) {
    // 字体只装一次：切换主题时重装 18MB 中文字体会卡 150ms
    if !FONTS_READY.swap(true, Ordering::Relaxed) {
        install_fonts(ctx);
    }
    let dark = is_dark();

    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = bg_page();
    v.window_fill = bg_container();
    v.extreme_bg_color = bg_container();
    v.faint_bg_color = bg_hover();
    v.override_text_color = Some(text());

    v.widgets.noninteractive.bg_fill = bg_container();
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    v.widgets.inactive.bg_fill = bg_container();
    v.widgets.inactive.weak_bg_fill = bg_container();
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border_strong());
    v.widgets.hovered.bg_fill = bg_hover();
    v.widgets.hovered.weak_bg_fill = bg_hover();
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, brand());
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, brand());
    v.widgets.active.bg_fill = bg_active();
    v.widgets.active.weak_bg_fill = bg_active();
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, brand_hover());
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, brand());

    v.selection.bg_fill = brand_light();
    v.selection.stroke = egui::Stroke::new(1.0_f32, brand());
    v.window_stroke = egui::Stroke::new(1.0_f32, border());
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = CONTROL_H;
    style.spacing.slider_width = 180.0;
    style.spacing.indent = 16.0;
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(RADIUS_SM);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(RADIUS_SM);
    style.visuals.widgets.active.rounding = egui::Rounding::same(RADIUS_SM);
    style.visuals.widgets.noninteractive.rounding = egui::Rounding::same(RADIUS_SM);

    let mut text_styles = std::collections::BTreeMap::new();
    text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(FS_TITLE, egui::FontFamily::Proportional),
    );
    text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(FS_BODY, egui::FontFamily::Proportional),
    );
    text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(FS_BODY, egui::FontFamily::Proportional),
    );
    text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(FS_AUX, egui::FontFamily::Proportional),
    );
    text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(FS_AUX, egui::FontFamily::Monospace),
    );
    style.text_styles = text_styles;
    ctx.set_style(style);
}

// ---------------------------------------------------------------- 文本

pub fn title(text_: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text_.into()).size(FS_TITLE).color(text())
}

pub fn subtitle(text_: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text_.into()).size(FS_SUBTITLE).color(text())
}

pub fn body(text_: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text_.into()).size(FS_BODY).color(text())
}

pub fn aux(text_: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text_.into()).size(FS_AUX).color(text_2())
}

pub fn aux_dim(text_: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text_.into()).size(FS_AUX).color(text_3())
}

// ---------------------------------------------------------------- 控件

/// 主按钮：品牌色底、白字、高 32。
pub fn primary(text_: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text_.into())
            .size(FS_BODY)
            .color(on_brand()),
    )
    .fill(brand())
    .stroke(egui::Stroke::NONE)
    .rounding(egui::Rounding::same(RADIUS_SM))
    .min_size(egui::vec2(0.0, CONTROL_H))
}

/// 次按钮：容器底、细边框。
pub fn secondary(text_: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text_.into()).size(FS_BODY).color(text()))
        .fill(bg_container())
        .stroke(egui::Stroke::new(1.0_f32, border_strong()))
        .rounding(egui::Rounding::same(RADIUS_SM))
        .min_size(egui::vec2(0.0, CONTROL_H))
}

/// 文本按钮：无底色，品牌色字。
pub fn text_button(text_: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text_.into())
            .size(FS_BODY)
            .color(brand()),
    )
    .fill(egui::Color32::TRANSPARENT)
    .stroke(egui::Stroke::NONE)
    .rounding(egui::Rounding::same(RADIUS_SM))
    .min_size(egui::vec2(0.0, CONTROL_H))
}

#[derive(Clone, Copy, PartialEq)]
pub enum TagKind {
    Neutral,
    Brand,
    Danger,
    Success,
}

/// 小标签：高 20、圆角 3、12 号字。
pub fn tag(ui: &mut egui::Ui, text_: &str, kind: TagKind) {
    let (bg, fg) = match kind {
        TagKind::Neutral => (bg_hover(), text_2()),
        TagKind::Brand => (brand_light(), brand()),
        TagKind::Danger => (error_light(), error()),
        TagKind::Success => (success_light(), success()),
    };
    let galley = ui.painter().layout_no_wrap(
        text_.to_owned(),
        egui::FontId::new(FS_AUX, egui::FontFamily::Proportional),
        fg,
    );
    let pad = egui::vec2(6.0, 2.0);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size.x, 20.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, RADIUS_SM, bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

/// 一行 1px 分割线。
pub fn divider(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, border());
}

/// 垂直分割线（顶栏用）。
pub fn vline(ui: &mut egui::Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, height), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, border());
}

/// 带占位符的输入框。
pub fn input(ui: &mut egui::Ui, text_: &mut String, hint: &str, password: bool) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text_)
            .password(password)
            .hint_text(egui::RichText::new(hint).size(FS_BODY).color(text_3()))
            .font(egui::FontId::new(FS_BODY, egui::FontFamily::Proportional))
            .desired_width(f32::INFINITY)
            .margin(egui::vec2(8.0, 6.0)),
    )
}

/// 进度条：槽 border 色，值品牌色，高 6。
pub fn progress(ui: &mut egui::Ui, ratio: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, bg_active());
    let filled = egui::Rect::from_min_size(
        rect.min,
        egui::vec2(rect.width() * ratio.clamp(0.0, 1.0), rect.height()),
    );
    ui.painter().rect_filled(filled, 3.0, brand());
}

/// 把长文本截断成「前 N 字符…」。
pub fn ellipsis(text_: &str, max_chars: usize) -> String {
    let count = text_.chars().count();
    if count <= max_chars {
        return text_.to_owned();
    }
    let mut out: String = text_.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 字节数转可读大小。
pub fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
