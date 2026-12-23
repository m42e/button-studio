use crate::{
    app::{property_row as row, slider_row},
    model::{DesignColor, Element, ElementKind, ShapeKind},
};
use eframe::egui;
use serde::{Deserialize, Serialize};

/// Per-element visual refinements. Missing values retain the legacy element style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub fill: Option<DesignColor>,
    pub outline: Option<DesignColor>,
    pub outline_width: f32,
    pub corner_radius: f32,
    pub text_alignment: TextAlignment,
    /// Multiplier applied to the font's natural line height (1.0 is default).
    pub line_spacing: f32,
    /// Extra spacing in pixels at the 100px base font size.
    pub letter_spacing: f32,
    pub image_fit: ImageFit,
    /// Optional image frame aspect ratio (width / height), independent from its source image.
    pub image_frame_aspect: Option<f32>,
    /// Image crop offset, in normalized frame coordinates, clamped to [-1, 1].
    pub crop_pan: [f32; 2],
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            fill: None,
            outline: None,
            outline_width: 0.0,
            corner_radius: 0.0,
            text_alignment: TextAlignment::Center,
            line_spacing: 1.0,
            letter_spacing: 0.0,
            image_fit: ImageFit::Contain,
            image_frame_aspect: None,
            crop_pan: [0.0, 0.0],
        }
    }
}

impl Appearance {
    pub fn normalize(&mut self) {
        self.outline_width = if self.outline_width.is_finite() {
            self.outline_width.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.corner_radius = if self.corner_radius.is_finite() {
            self.corner_radius.clamp(0.0, 0.5)
        } else {
            0.0
        };
        self.line_spacing = if self.line_spacing.is_finite() {
            self.line_spacing.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.letter_spacing = if self.letter_spacing.is_finite() {
            self.letter_spacing.clamp(-50.0, 100.0)
        } else {
            0.0
        };
        for offset in &mut self.crop_pan {
            *offset = if offset.is_finite() {
                offset.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        if let Some(aspect) = &mut self.image_frame_aspect {
            if aspect.is_finite() && *aspect > 0.0 {
                *aspect = aspect.clamp(0.01, 100.0);
            } else {
                self.image_frame_aspect = None;
            }
        }
    }
}

/// `artwork_mm` is the full artwork diameter including bleed.
pub(crate) fn outline_controls(ui: &mut egui::Ui, element: &mut Element, artwork_mm: f32) {
    let appearance = &mut element.appearance;
    let mut outlined = appearance.outline.is_some();
    if ui.checkbox(&mut outlined, "Draw an outline").changed() {
        appearance.outline = outlined.then_some(DesignColor::INK);
        if outlined && appearance.outline_width <= 0.0 {
            appearance.outline_width = 0.5 / artwork_mm.max(1.0);
        } else if !outlined {
            appearance.outline_width = 0.0;
        }
    }
    if let Some(color) = &mut appearance.outline {
        row(ui, "Color", |ui| {
            crate::color::edit_design_color(ui, color);
        });
        let mut width_mm = appearance.outline_width * artwork_mm;
        if slider_row(ui, "Width", &mut width_mm, 0.0..=5.0, 2, " mm") {
            appearance.outline_width = (width_mm / artwork_mm.max(1.0)).clamp(0.0, 0.25);
        }
    }
}

pub(crate) fn corner_controls(ui: &mut egui::Ui, element: &mut Element, artwork_mm: f32) {
    if !matches!(
        element.kind,
        ElementKind::Shape {
            shape: ShapeKind::Rectangle,
            ..
        }
    ) {
        return;
    }
    let mut corner_mm = element.appearance.corner_radius * artwork_mm;
    let range = 0.0..=artwork_mm.min(30.0);
    if slider_row(ui, "Corners", &mut corner_mm, range, 1, " mm") {
        element.appearance.corner_radius = (corner_mm / artwork_mm.max(1.0)).clamp(0.0, 0.5);
    }
}

/// Alignment and spacing. They only apply to straight text.
pub(crate) fn text_controls(ui: &mut egui::Ui, element: &mut Element) {
    let ElementKind::Text {
        text, curvature, ..
    } = &element.kind
    else {
        return;
    };
    if curvature.abs() > f32::EPSILON {
        return;
    }
    let multiline = text.contains('\n');
    let appearance = &mut element.appearance;
    if multiline {
        row(ui, "Align", |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (alignment, label) in [
                (TextAlignment::Start, "Left"),
                (TextAlignment::Center, "Center"),
                (TextAlignment::End, "Right"),
            ] {
                let selected = appearance.text_alignment == alignment;
                let button = egui::Button::selectable(selected, label).frame_when_inactive(true);
                if ui.add(button).clicked() {
                    appearance.text_alignment = alignment;
                }
            }
        });
        slider_row(
            ui,
            "Lines",
            &mut appearance.line_spacing,
            0.5..=2.0,
            2,
            " ×",
        );
    }
    slider_row(
        ui,
        "Letters",
        &mut appearance.letter_spacing,
        -20.0..=50.0,
        1,
        "",
    );
}

pub(crate) fn image_controls(ui: &mut egui::Ui, element: &mut Element) {
    let appearance = &mut element.appearance;
    row(ui, "Fit", |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (fit, label, hint) in [
            (ImageFit::Contain, "Whole image", "Show all of the image"),
            (
                ImageFit::Cover,
                "Crop to frame",
                "Fill the frame and cut off the rest",
            ),
        ] {
            let selected = appearance.image_fit == fit;
            let button = egui::Button::selectable(selected, label).frame_when_inactive(true);
            if ui.add(button).on_hover_text(hint).clicked() {
                appearance.image_fit = fit;
            }
        }
    });
    let mut custom_frame = appearance.image_frame_aspect.is_some();
    if ui
        .checkbox(&mut custom_frame, "Custom frame shape")
        .changed()
    {
        appearance.image_frame_aspect = custom_frame.then_some(1.0);
    }
    if let Some(aspect) = &mut appearance.image_frame_aspect {
        slider_row(ui, "Ratio", aspect, 0.25..=4.0, 2, "");
    }
    if appearance.image_fit == ImageFit::Cover {
        slider_row(ui, "Crop X", &mut appearance.crop_pan[0], -1.0..=1.0, 2, "");
        slider_row(ui, "Crop Y", &mut appearance.crop_pan[1], -1.0..=1.0, 2, "");
        if appearance.crop_pan != [0.0, 0.0] && ui.button("Reset crop").clicked() {
            appearance.crop_pan = [0.0, 0.0];
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextAlignment {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFit {
    #[default]
    Contain,
    Cover,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Design;

    /// Whether merely showing the controls altered the element.
    fn render_expanded_controls(element: crate::model::Element) -> bool {
        let context = eframe::egui::Context::default();
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(480.0, 720.0),
            )),
            ..Default::default()
        };
        let mut changed = false;
        let _ = context.run_ui(input, |ui| {
            let mut edited = element.clone();
            outline_controls(ui, &mut edited, 59.0);
            corner_controls(ui, &mut edited, 59.0);
            text_controls(ui, &mut edited);
            image_controls(ui, &mut edited);
            changed = edited != element;
        });
        changed
    }

    #[test]
    fn normalize_clamps_finite_values_and_resets_non_finite_values() {
        let mut appearance = Appearance {
            outline_width: 0.5,
            corner_radius: 0.8,
            line_spacing: 0.1,
            letter_spacing: 101.0,
            image_frame_aspect: Some(200.0),
            crop_pan: [-2.0, 0.5],
            ..Default::default()
        };
        appearance.normalize();
        assert_eq!(appearance.outline_width, 0.25);
        assert_eq!(appearance.corner_radius, 0.5);
        assert_eq!(appearance.line_spacing, 0.25);
        assert_eq!(appearance.letter_spacing, 100.0);
        assert_eq!(appearance.image_frame_aspect, Some(100.0));
        assert_eq!(appearance.crop_pan, [-1.0, 0.5]);

        appearance.outline_width = f32::NAN;
        appearance.corner_radius = f32::INFINITY;
        appearance.line_spacing = f32::NEG_INFINITY;
        appearance.letter_spacing = f32::NAN;
        appearance.image_frame_aspect = Some(f32::NAN);
        appearance.crop_pan = [f32::INFINITY, f32::NAN];
        appearance.normalize();
        assert_eq!(appearance.outline_width, 0.0);
        assert_eq!(appearance.corner_radius, 0.0);
        assert_eq!(appearance.line_spacing, 1.0);
        assert_eq!(appearance.letter_spacing, 0.0);
        assert_eq!(appearance.image_frame_aspect, None);
        assert_eq!(appearance.crop_pan, [0.0, 0.0]);
    }

    #[test]
    fn expanded_controls_render_for_text_rectangle_and_cover_image() {
        let mut design = Design::default();
        let text = design.elements[1].clone();
        assert!(!render_expanded_controls(text));

        let rectangle_id = design.add_shape(ShapeKind::Rectangle);
        let rectangle = design.element(rectangle_id).unwrap().clone();
        assert!(!render_expanded_controls(rectangle));

        let image_id = design.insert_element(crate::model::Element {
            id: 0,
            name_override: None,
            locked: false,
            group_id: None,
            flip_x: false,
            flip_y: false,
            appearance: Appearance {
                image_fit: ImageFit::Cover,
                image_frame_aspect: Some(1.5),
                outline: Some(DesignColor::INK),
                outline_width: 0.01,
                ..Default::default()
            },
            position: [0.0, 0.0],
            rotation: 0.0,
            color: DesignColor::WHITE,
            opacity: 255,
            visible: true,
            kind: ElementKind::Image {
                asset_id: "asset".into(),
                width: 0.5,
                aspect_ratio: 1.0,
                bleed_to_square: false,
            },
        });
        assert!(!render_expanded_controls(
            design.element(image_id).unwrap().clone()
        ));
    }
}
