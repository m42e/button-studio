use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use iconflow::{Pack, Size, Style as IconStyle, fonts, try_icon};
use std::sync::Arc;

pub const INK: Color32 = Color32::from_rgb(29, 31, 36);
/// Desk behind the artwork; neutral so it does not tint how colors look.
pub const CANVAS: Color32 = Color32::from_rgb(221, 221, 219);
pub const HAIRLINE: Color32 = Color32::from_rgb(214, 212, 205);
/// Outlines and handles of selected objects, distinct from artwork and interface colors.
pub const SELECTION: Color32 = Color32::from_rgb(20, 115, 230);
pub const SURFACE: Color32 = Color32::from_rgb(255, 255, 252);
pub const ACCENT: Color32 = Color32::from_rgb(225, 75, 52);
pub const MINT: Color32 = Color32::from_rgb(37, 128, 113);
pub const MUTED: Color32 = Color32::from_rgb(112, 112, 108);
pub const DISPLAY_FAMILY: &str = "Archivo Black";

const DISPLAY_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/ArchivoBlack-Regular.ttf");

pub fn install(context: &egui::Context) {
    context.set_fonts(base_font_definitions());

    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    let visuals = &mut style.visuals;
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0, HAIRLINE);
    visuals.extreme_bg_color = Color32::from_rgb(241, 240, 235);
    visuals.faint_bg_color = Color32::from_rgb(248, 247, 243);
    visuals.selection.bg_fill = Color32::from_rgb(250, 219, 211);
    visuals.selection.stroke = Stroke::new(1.0, Color32::from_rgb(168, 44, 25));
    visuals.slider_trailing_fill = true;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, HAIRLINE);
    for (widget, fill, border) in [
        (
            &mut visuals.widgets.inactive,
            (239, 238, 233),
            (222, 220, 213),
        ),
        (
            &mut visuals.widgets.hovered,
            (228, 226, 219),
            (196, 193, 184),
        ),
        (
            &mut visuals.widgets.active,
            (214, 211, 202),
            (168, 164, 154),
        ),
        (&mut visuals.widgets.open, (228, 226, 219), (196, 193, 184)),
    ] {
        widget.bg_fill = Color32::from_rgb(fill.0, fill.1, fill.2);
        widget.weak_bg_fill = widget.bg_fill;
        widget.bg_stroke = Stroke::new(1.0, Color32::from_rgb(border.0, border.1, border.2));
        widget.fg_stroke = Stroke::new(1.0, INK);
        widget.corner_radius = egui::CornerRadius::same(5);
        widget.expansion = 0.0;
    }
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.icon_width = 17.0;
    style.spacing.interact_size.y = 26.0;
    style.interaction.selectable_labels = false;
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(16.0, FontFamily::Name(Arc::from(DISPLAY_FAMILY))),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(11.0));
    context.set_global_style(style);
    // Cmd/Ctrl with +, -, and 0 zoom the artwork, not the interface.
    context.options_mut(|options| options.zoom_with_keyboard = false);
}

pub fn icon(name: &str) -> String {
    try_icon(Pack::Lucide, name, IconStyle::Regular, Size::Regular)
        .ok()
        .and_then(|icon| char::from_u32(icon.codepoint))
        .unwrap_or('•')
        .to_string()
}

pub fn icon_text(name: &str, label: &str) -> String {
    format!("{}  {label}", icon(name))
}

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(DISPLAY_FAMILY)))
}

pub fn base_font_definitions() -> FontDefinitions {
    let mut definitions = FontDefinitions::default();
    let fallback_fonts = definitions.font_data.keys().cloned().collect::<Vec<_>>();

    definitions.font_data.insert(
        DISPLAY_FAMILY.to_owned(),
        Arc::new(FontData::from_static(DISPLAY_FONT_BYTES)),
    );
    let display_family = definitions
        .families
        .entry(FontFamily::Name(Arc::from(DISPLAY_FAMILY)))
        .or_default();
    display_family.push(DISPLAY_FAMILY.to_owned());
    display_family.extend(fallback_fonts.iter().cloned());

    for font in fonts() {
        definitions.font_data.insert(
            font.family.to_owned(),
            Arc::new(FontData::from_static(font.bytes)),
        );
        let family = definitions
            .families
            .entry(FontFamily::Name(Arc::from(font.family)))
            .or_default();
        family.push(font.family.to_owned());
        family.extend(fallback_fonts.iter().cloned());

        if let Some(proportional) = definitions.families.get_mut(&FontFamily::Proportional) {
            proportional.insert(0, font.family.to_owned());
        }
    }

    definitions
}
