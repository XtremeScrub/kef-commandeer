use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(13, 15, 19);
pub const CARD: Color32 = Color32::from_rgb(24, 28, 34);
pub const CARD_HI: Color32 = Color32::from_rgb(33, 38, 46);
pub const CARD_HOVER: Color32 = Color32::from_rgb(42, 48, 58);
pub const CARD_DARK: Color32 = Color32::from_rgb(17, 20, 24);
pub const BORDER: Color32 = Color32::from_rgb(43, 49, 59);
pub const TRACK: Color32 = Color32::from_rgb(41, 47, 57);
pub const TEXT: Color32 = Color32::from_rgb(233, 236, 240);
pub const MUTED: Color32 = Color32::from_rgb(139, 148, 160);
pub const DIM: Color32 = Color32::from_rgb(92, 100, 112);
pub const ACCENT: Color32 = Color32::from_rgb(226, 138, 62);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(247, 196, 140);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(62, 43, 25);
pub const GOOD: Color32 = Color32::from_rgb(80, 196, 140);
pub const BAD: Color32 = Color32::from_rgb(232, 92, 84);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);

    // Use the OS UI font when present (Segoe UI on Windows; DejaVu for Linux dev runs).
    let candidates = [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    let mut fonts = egui::FontDefinitions::default();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.len() > 1024 {
                fonts.font_data.insert(
                    "ui".to_string(),
                    std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                );
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "ui".to_string());
                break;
            }
        }
    }
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.visuals = egui::Visuals::dark();
        let v = &mut style.visuals;
        v.override_text_color = Some(TEXT);
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.faint_bg_color = CARD;
        v.extreme_bg_color = CARD_DARK;
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.hyperlink_color = ACCENT;
        v.error_fg_color = BAD;
        v.warn_fg_color = ACCENT;
        v.slider_trailing_fill = true;

        let r = CornerRadius::same(9);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_fill = CARD;
        v.widgets.noninteractive.weak_bg_fill = CARD;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        v.widgets.inactive.bg_fill = CARD_HI;
        v.widgets.inactive.weak_bg_fill = CARD_HI;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.bg_fill = CARD_HOVER;
        v.widgets.hovered.weak_bg_fill = CARD_HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(72, 82, 96));
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.active.bg_fill = ACCENT_SOFT;
        v.widgets.active.weak_bg_fill = ACCENT_SOFT;
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.open.bg_fill = CARD_HI;
        v.widgets.open.weak_bg_fill = CARD_HI;
        v.widgets.open.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);

        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(12.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(15.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(15.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(21.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        );
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.slider_width = 180.0;
    });
}
