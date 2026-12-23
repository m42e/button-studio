//! The right-hand panel: properties of whatever is selected, and the layer list.

use super::*;
use crate::theme::SELECTION;

const LABEL_WIDTH: f32 = 60.0;
/// Room a slider leaves for its number field.
const SLIDER_VALUE_WIDTH: f32 = 82.0;
const POINTS_PER_MM: f32 = 72.0 / 25.4;

impl ButtonStudio {
    pub(super) fn right_panel(&mut self, root: &mut Ui) {
        egui::Panel::right("inspector")
            .exact_size(312.0)
            .resizable(false)
            .show_separator_line(true)
            .frame(Frame::new().fill(SURFACE))
            .show(root, |ui| {
                egui::Panel::bottom("layers")
                    .resizable(true)
                    .default_size((ui.available_height() * 0.28).clamp(150.0, 224.0))
                    .size_range(120.0..=420.0)
                    .frame(
                        Frame::new()
                            .fill(SURFACE)
                            .inner_margin(egui::Margin::symmetric(12, 8)),
                    )
                    .show(ui, |ui| self.layer_panel(ui));
                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(SURFACE)
                            .inner_margin(egui::Margin::symmetric(14, 10)),
                    )
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Keep controls clear of the floating scroll bar.
                                ui.set_max_width(ui.available_width() - 6.0);
                                self.inspector(ui);
                            });
                    });
            });
    }

    fn inspector(&mut self, ui: &mut Ui) {
        if self.selected_ids.len() > 1 {
            self.multi_selection_controls(ui);
        } else if self.selected.is_some() {
            self.selection_controls(ui);
        } else {
            self.document_controls(ui);
        }
    }

    /// Shown when nothing is selected: the button itself.
    fn document_controls(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Your button").font(display_font(15.0)));
        ui.add_space(4.0);
        row(ui, "Size", |ui| self.button_size_picker(ui));
        let pixels = export_pixel_size(&self.design);
        ui.label(
            RichText::new(format!(
                "{:.1} mm with bleed · {pixels} × {pixels} px at 300 DPI",
                self.design.artwork_diameter_mm()
            ))
            .size(11.5)
            .color(MUTED),
        );
        section(ui, "Backdrop", true, |ui| self.background_controls(ui));
        section(ui, "Print guides", true, |ui| {
            ui.checkbox(&mut self.show_guides, "Show guides on the canvas");
            let finished = format!("Finished edge, {} mm", self.design.diameter_mm);
            for (color, text) in [
                (BLEED_GUIDE, "Bleed: wraps around the back"),
                (Color32::from_gray(190), finished.as_str()),
                (SAFE_GUIDE, "Safe area: keep text inside"),
            ] {
                ui.horizontal(|ui| {
                    let (swatch, _) = ui.allocate_exact_size(vec2(18.0, 14.0), Sense::hover());
                    ui.painter().hline(
                        swatch.x_range(),
                        swatch.center().y,
                        Stroke::new(3.0, color),
                    );
                    ui.label(RichText::new(text).size(12.0));
                });
            }
        });
    }

    fn multi_selection_controls(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(format!("{} objects selected", self.selected_ids.len()))
                .font(display_font(15.0)),
        );
        ui.label(
            RichText::new("Changes here apply to all of them.")
                .size(12.0)
                .color(MUTED),
        );
        let Some(first) = self
            .selected_ids
            .iter()
            .filter_map(|id| self.design.element(*id))
            .find(|element| !element.locked)
            .cloned()
        else {
            ui.label("All of them are locked.");
            return;
        };
        let previous = self.design.clone();
        section(ui, "Color", true, |ui| {
            let mut color = first.appearance.fill.unwrap_or(first.color);
            let mut opacity = first.opacity;
            let mut recolored = false;
            row(ui, "Fill", |ui| {
                recolored = self.color_picker(ui, &mut color)
            });
            let faded = opacity_slider(ui, &mut opacity);
            for id in &self.selected_ids {
                let Some(element) = self.design.element_mut(*id).filter(|e| !e.locked) else {
                    continue;
                };
                if recolored && !matches!(element.kind, ElementKind::Image { .. }) {
                    set_fill(element, color);
                }
                if faded {
                    element.opacity = opacity;
                }
            }
        });
        if self.design != previous {
            self.record_edit(previous);
        }
        section(ui, "Transform", true, |ui| {
            for (label, rotate, buttons) in [
                (
                    "Scale",
                    false,
                    [
                        ("minus", "Shrink 10%", false),
                        ("plus", "Enlarge 10%", true),
                    ],
                ),
                (
                    "Rotate",
                    true,
                    [
                        ("rotate-ccw", "Rotate 15° left", false),
                        ("rotate-cw", "Rotate 15° right", true),
                    ],
                ),
            ] {
                row(ui, label, |ui| {
                    for (icon_name, tooltip, positive) in buttons {
                        if icon_button(ui, icon_name, tooltip, true).clicked() {
                            self.bulk_transform(rotate, positive);
                        }
                    }
                });
            }
        });
    }

    fn selection_controls(&mut self, ui: &mut Ui) {
        let Some(original) = self
            .selected
            .and_then(|id| self.design.element(id))
            .cloned()
        else {
            return;
        };
        let mut element = original.clone();
        let artwork_mm = self.design.artwork_diameter_mm();
        let mut open_font_browser = false;

        ui.horizontal(|ui| {
            ui.label(RichText::new(icon(kind_icon(&element.kind))).size(17.0));
            let mut name = element
                .name_override
                .clone()
                .unwrap_or_else(|| element.name().replace('\n', " "));
            let field = egui::TextEdit::singleline(&mut name)
                .desired_width(ui.available_width() - 76.0)
                .margin(FIELD_MARGIN)
                .font(egui::FontId::proportional(14.0));
            if ui.add(field).on_hover_text("Layer name").changed() {
                element.name_override = (!name.trim().is_empty()).then_some(name);
            }
            layer_toggles(ui, &mut element);
        });

        if element.locked {
            ui.add_space(4.0);
            ui.label(RichText::new("This object is locked.").color(MUTED));
            if ui
                .button(icon_text("lock-open", "Unlock to edit"))
                .clicked()
            {
                element.locked = false;
            }
        } else {
            match &element.kind {
                ElementKind::Text { .. } => section(ui, "Text", true, |ui| {
                    open_font_browser = self.text_properties(ui, &mut element, artwork_mm);
                }),
                ElementKind::QrCode { .. } => section(ui, "QR code", true, |ui| {
                    self.qr_properties(ui, &mut element)
                }),
                ElementKind::Image { .. } => section(ui, "Image", true, |ui| {
                    if let ElementKind::Image {
                        bleed_to_square, ..
                    } = &mut element.kind
                    {
                        ui.checkbox(bleed_to_square, "Extend edges to a square")
                            .on_hover_text("Stretches the outermost pixels to fill the bleed");
                    }
                    crate::appearance::image_controls(ui, &mut element);
                }),
                ElementKind::Shape { .. } => {}
            }
            section(ui, "Position and size", true, |ui| {
                self.transform_properties(ui, &mut element, artwork_mm)
            });
            section(ui, "Color", true, |ui| {
                if !matches!(element.kind, ElementKind::Image { .. }) {
                    let mut color = element.appearance.fill.unwrap_or(element.color);
                    row(ui, "Fill", |ui| {
                        if self.color_picker(ui, &mut color) {
                            set_fill(&mut element, color);
                        }
                    });
                }
                opacity_slider(ui, &mut element.opacity);
            });
            if !matches!(element.kind, ElementKind::QrCode { .. }) {
                let outlined = element.appearance.outline.is_some();
                section(ui, "Outline", outlined, |ui| {
                    crate::appearance::outline_controls(ui, &mut element, artwork_mm);
                });
            }
        }

        if element != original {
            let previous = self.design.clone();
            if let Some(target) = self.design.element_mut(original.id) {
                *target = element;
                self.record_edit(previous);
            }
        }
        if open_font_browser {
            self.show_font_browser(original.id);
        }
    }

    /// Returns whether the font browser was requested.
    fn text_properties(&mut self, ui: &mut Ui, element: &mut Element, artwork_mm: f32) -> bool {
        let mut open_font_browser = false;
        if let ElementKind::Text {
            text,
            font,
            font_size,
            curvature,
        } = &mut element.kind
        {
            let response = ui.add(
                egui::TextEdit::multiline(text)
                    .id(egui::Id::new("text-content"))
                    .margin(FIELD_MARGIN)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type your text"),
            );
            self.take_content_focus(ui, &response, text.chars().count());
            row(ui, "Font", |ui| {
                open_font_browser = font_picker_button(ui, font, &self.font_catalog.available);
            });
            row(ui, "Size", |ui| {
                let to_points = artwork_mm * POINTS_PER_MM;
                let mut points = *font_size * to_points;
                let field = egui::DragValue::new(&mut points)
                    .range(0.025 * to_points..=0.24 * to_points)
                    .clamp_existing_to_range(false)
                    .speed(0.2)
                    .max_decimals(1)
                    .suffix(" pt");
                if ui.add(field).changed() {
                    *font_size = points / to_points;
                }
            });
            text_arc_controls(ui, curvature);
        }
        crate::appearance::text_controls(ui, element);
        open_font_browser
    }

    fn qr_properties(&mut self, ui: &mut Ui, element: &mut Element) {
        let ElementKind::QrCode {
            content,
            background,
            transparent_background,
            ..
        } = &mut element.kind
        else {
            return;
        };
        let response = ui.add(
            egui::TextEdit::multiline(content)
                .margin(FIELD_MARGIN)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Link or text"),
        );
        self.take_content_focus(ui, &response, content.chars().count());
        ui.checkbox(transparent_background, "Transparent background");
        if !*transparent_background {
            row(ui, "Behind", |ui| {
                self.color_picker(ui, background);
            });
        }
    }

    /// Moves the keyboard to the content field and selects its text, so that typing
    /// right after adding or double-clicking an object replaces it.
    fn take_content_focus(&mut self, ui: &Ui, response: &egui::Response, length: usize) {
        if !std::mem::take(&mut self.focus_content) {
            return;
        }
        response.request_focus();
        let mut state =
            egui::text_edit::TextEditState::load(ui.ctx(), response.id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(length),
            )));
        state.store(ui.ctx(), response.id);
    }

    fn transform_properties(&mut self, ui: &mut Ui, element: &mut Element, artwork_mm: f32) {
        let field = |ui: &mut Ui, label: &str, value: &mut f32, range, hint: &str| {
            ui.label(RichText::new(label).color(MUTED));
            ui.add_sized(
                [104.0, 26.0],
                egui::DragValue::new(value)
                    .range(range)
                    .clamp_existing_to_range(false)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" mm"),
            )
            .on_hover_text(hint)
            .changed()
        };
        let half = artwork_mm / 2.0;
        egui::Grid::new("transform-grid")
            .num_columns(4)
            .min_col_width(12.0)
            .spacing(vec2(8.0, 6.0))
            .show(ui, |ui| {
                let mut x = element.position[0] * half;
                let mut y = element.position[1] * half;
                let hint = "Distance from the middle of the button";
                if field(ui, "X", &mut x, -half..=half, hint) {
                    element.position[0] = x / half;
                }
                if field(ui, "Y", &mut y, -half..=half, hint) {
                    element.position[1] = y / half;
                }
                ui.end_row();

                let (w, h) = crate::editor::element_dimensions_ratio(element);
                let (mut width, mut height) = (w * artwork_mm, h * artwork_mm);
                let range = 0.5..=artwork_mm * 3.0;
                let changed = field(ui, "W", &mut width, range.clone(), "Width")
                    | field(ui, "H", &mut height, range, "Height");
                if changed {
                    crate::editor::set_element_dimensions(
                        element,
                        width / artwork_mm,
                        height / artwork_mm,
                        self.keep_proportions,
                    );
                }
                ui.end_row();
            });
        if matches!(
            element.kind,
            ElementKind::Shape { .. } | ElementKind::Image { .. }
        ) {
            ui.checkbox(&mut self.keep_proportions, "Keep proportions")
                .on_hover_text("Changes width and height together");
        }
        slider_row(
            ui,
            "Rotation",
            &mut element.rotation,
            -180.0..=180.0,
            1,
            "°",
        );
        crate::appearance::corner_controls(ui, element, artwork_mm);
    }

    /// A color button followed by quick swatches. Returns whether the color changed.
    fn color_picker(&self, ui: &mut Ui, color: &mut DesignColor) -> bool {
        let mut changed = crate::color::edit_design_color(ui, color);
        let swatches = self
            .saved_palette
            .as_ref()
            .map(|palette| palette.colors.clone())
            .unwrap_or_else(|| palette().to_vec());
        ui.spacing_mut().item_spacing.x = 2.0;
        for swatch in swatches.into_iter().take(8) {
            let (rect, response) = ui.allocate_exact_size(vec2(17.0, 26.0), Sense::click());
            let radius = if response.hovered() { 8.5 } else { 7.5 };
            ui.painter().circle(
                rect.center(),
                radius,
                Color32::from(swatch),
                Stroke::new(1.0, Color32::from_black_alpha(60)),
            );
            if response.on_hover_text("Use this color").clicked() && *color != swatch {
                *color = swatch;
                changed = true;
            }
        }
        changed
    }

    fn background_controls(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        let previous = self.design.clone();
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.horizontal_wrapped(|ui| {
            for style in BackgroundStyle::ALL {
                let selected =
                    self.design.background_style == style && self.design.background_image.is_none();
                if ui
                    .add(Button::selectable(selected, style.label()).frame_when_inactive(true))
                    .clicked()
                {
                    self.design.background_style = style;
                    // A photo covers every pattern, so choosing one replaces it.
                    self.design.background_image = None;
                }
            }
        });
        let mut color = self.design.background;
        row(ui, "Color", |ui| {
            if self.color_picker(ui, &mut color) {
                self.design.background = color;
            }
        });
        if self.design != previous {
            self.record_edit(previous);
        }

        let photo = self.design.background_image.as_ref().map(|image| {
            self.design
                .assets
                .get(&image.asset_id)
                .and_then(|asset| asset.source_path.as_deref())
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Photo")
                .to_owned()
        });
        row(ui, "Photo", |ui| {
            let label = photo
                .as_deref()
                .map_or_else(|| "Choose photo…".to_owned(), |name| truncate(name, 18));
            if ui.button(icon_text("image-up", &label)).clicked() {
                self.import_background_image(&context);
            }
            if photo.is_some() && icon_button(ui, "trash-2", "Remove photo", true).clicked() {
                self.history.record(self.design.clone());
                self.design.background_image = None;
                self.set_status("Backdrop photo removed", false);
            }
        });
    }

    pub(super) fn layer_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Layers").font(display_font(12.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("front to back · drag to reorder")
                        .size(11.0)
                        .color(MUTED),
                );
            });
        });
        let rows = self
            .design
            .elements
            .iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut drop_target = None;
                for element in &rows {
                    if let Some(target) = self.layer_row(ui, element) {
                        drop_target = Some(target);
                    }
                }
                if ui.input(|input| input.pointer.any_released())
                    && let Some(source) = self.layer_drag_source.take()
                    && let Some(target) = drop_target
                {
                    let previous = self.design.clone();
                    if self.design.reorder_layer(source, target) {
                        self.history.record(previous);
                        self.set_status("Layer order updated", false);
                    }
                }
                self.backdrop_row(ui);
            });
        if !ui.input(|input| input.pointer.any_down()) {
            self.layer_drag_source = None;
        }
    }

    /// Returns the layer's id while another layer is dragged over it.
    fn layer_row(&mut self, ui: &mut Ui, element: &Element) -> Option<u64> {
        let id = element.id;
        let selected = self.selected_ids.contains(&id);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let response = ui.interact(rect, ui.id().with(("layer", id)), Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                format!("Layer {}", element.name()),
            )
        });
        let hovered = response.hovered();
        let painter = ui.painter_at(rect);
        if selected {
            painter.rect_filled(rect, 5.0, SELECTION.gamma_multiply(0.16));
        } else if hovered {
            painter.rect_filled(rect, 5.0, Color32::from_rgb(240, 239, 234));
        }
        let indent = if element.group_id.is_some() {
            12.0
        } else {
            0.0
        };
        if element.group_id.is_some() {
            painter.vline(
                rect.left() + 8.0,
                rect.y_range(),
                Stroke::new(2.0, SELECTION.gamma_multiply(0.6)),
            );
        }
        let ink = if element.visible {
            INK
        } else {
            Color32::from_gray(165)
        };
        let middle = rect.left_center() + vec2(indent + 8.0, 0.0);
        painter.text(
            middle,
            egui::Align2::LEFT_CENTER,
            icon(kind_icon(&element.kind)),
            egui::FontId::proportional(14.0),
            ink,
        );
        painter.text(
            middle + vec2(24.0, 0.0),
            egui::Align2::LEFT_CENTER,
            truncate(&element.name().replace('\n', " "), 24),
            egui::FontId::proportional(13.0),
            ink,
        );

        let mut toggled = element.clone();
        // Unlocked and visible is the normal state; only show its icons on hover.
        let near = ui.rect_contains_pointer(rect);
        for (index, on, names, tooltips) in [
            (0.0, element.visible, ["eye", "eye-off"], ["Hide", "Show"]),
            (
                1.0,
                !element.locked,
                ["lock-open", "lock"],
                ["Lock", "Unlock"],
            ),
        ] {
            if on && !near && !selected {
                continue;
            }
            let state = usize::from(!on);
            let place = egui::Rect::from_center_size(
                rect.right_center() - vec2(16.0 + index * 26.0, 0.0),
                Vec2::splat(24.0),
            );
            let button =
                Button::new(RichText::new(icon(names[state])).size(14.0).color(ink)).frame(false);
            let toggle = ui.put(place, button);
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("{} {}", tooltips[state], element.name()),
                )
            });
            if toggle.on_hover_text(tooltips[state]).clicked() {
                if index == 0.0 {
                    toggled.visible = !toggled.visible;
                } else {
                    toggled.locked = !toggled.locked;
                }
            }
        }
        if toggled != *element {
            self.history.record(self.design.clone());
            if let Some(target) = self.design.element_mut(id) {
                *target = toggled;
            }
        }

        if response.clicked() {
            self.select_hit(Some(id), ui.input(|input| input.modifiers.shift));
            self.tool = Tool::Select;
        }
        if response.double_clicked() {
            self.focus_content = matches!(
                element.kind,
                ElementKind::Text { .. } | ElementKind::QrCode { .. }
            );
        }
        if response.secondary_clicked() && !selected {
            self.select_hit(Some(id), false);
        }
        response.context_menu(|ui| self.object_menu(ui));
        if response.drag_started() {
            self.layer_drag_source = Some(id);
        }

        let source = self.layer_drag_source.filter(|source| *source != id)?;
        let over = ui
            .input(|input| input.pointer.interact_pos())
            .is_some_and(|pointer| rect.y_range().contains(pointer.y));
        if !over {
            return None;
        }
        // The dragged layer takes this row's place, so mark the edge it lands on.
        let index = |id| self.design.elements.iter().position(|e| e.id == id);
        let edge = if index(source) < index(id) {
            rect.top() + 1.0
        } else {
            rect.bottom() - 1.0
        };
        ui.painter()
            .hline(rect.x_range(), edge, Stroke::new(2.0, SELECTION));
        Some(id)
    }

    fn backdrop_row(&mut self, ui: &mut Ui) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Backdrop layer")
        });
        let painter = ui.painter();
        if self.tool == Tool::Background {
            painter.rect_filled(rect, 5.0, SELECTION.gamma_multiply(0.16));
        } else if response.hovered() {
            painter.rect_filled(rect, 5.0, Color32::from_rgb(240, 239, 234));
        }
        painter.circle(
            rect.left_center() + vec2(15.0, 0.0),
            7.0,
            Color32::from(self.design.background),
            Stroke::new(1.0, Color32::from_black_alpha(60)),
        );
        painter.text(
            rect.left_center() + vec2(32.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "Backdrop",
            egui::FontId::proportional(13.0),
            INK,
        );
        if response
            .on_hover_text("Change the color, pattern, or photo behind everything")
            .clicked()
        {
            self.edit_backdrop();
        }
    }
}

fn layer_toggles(ui: &mut Ui, element: &mut Element) {
    ui.spacing_mut().item_spacing.x = 0.0;
    let (icon_name, tooltip) = if element.visible {
        ("eye", "Hide object")
    } else {
        ("eye-off", "Show object")
    };
    if icon_button(ui, icon_name, tooltip, true).clicked() {
        element.visible = !element.visible;
    }
    let (icon_name, tooltip) = if element.locked {
        ("lock", "Unlock object")
    } else {
        (
            "lock-open",
            "Lock object so it cannot be changed by accident",
        )
    };
    if icon_button(ui, icon_name, tooltip, true).clicked() {
        element.locked = !element.locked;
    }
}

/// `fill` wins over `color` when both are present, so keep them in step.
fn set_fill(element: &mut Element, color: DesignColor) {
    element.color = color;
    if element.appearance.fill.is_some() {
        element.appearance.fill = Some(color);
    }
}

fn opacity_slider(ui: &mut Ui, opacity: &mut u8) -> bool {
    let mut percent = *opacity as f32 / 2.55;
    let changed = slider_row(ui, "Opacity", &mut percent, 10.0..=100.0, 0, "%");
    if changed {
        *opacity = (percent * 2.55).round() as u8;
    }
    changed
}

fn kind_icon(kind: &ElementKind) -> &'static str {
    match kind {
        ElementKind::Text { .. } => "type",
        ElementKind::Shape { shape, .. } => shape_icon(*shape),
        ElementKind::Image { .. } => "image",
        ElementKind::QrCode { .. } => "qr-code",
    }
}

/// A titled, collapsible group of properties.
fn section(ui: &mut Ui, title: &str, open: bool, add_contents: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    ui.separator();
    egui::CollapsingHeader::new(RichText::new(title).font(display_font(12.0)))
        .default_open(open)
        .show_unindented(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            add_contents(ui);
        });
}

/// A property line: a label in a fixed column, then its control.
pub(crate) fn row(ui: &mut Ui, label: &str, add_control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, 26.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.label(RichText::new(label).color(MUTED));
            },
        );
        add_control(ui);
    });
}

/// A property line with a slider and a number field. Values outside the range or
/// finer than `decimals` are only adjusted when edited: showing an object must
/// never change it. Returns whether the value was edited.
pub(crate) fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    suffix: &str,
) -> bool {
    let mut changed = false;
    row(ui, label, |ui| {
        ui.spacing_mut().slider_width = ui.available_width() - SLIDER_VALUE_WIDTH;
        changed = ui
            .add(
                egui::Slider::new(value, range)
                    .clamping(egui::SliderClamping::Edits)
                    .max_decimals(decimals)
                    .suffix(suffix),
            )
            .changed();
    });
    changed
}
