//! Everything around the canvas: menus, the arrange bar, the tool rail, and the status bar.

use super::*;

const BUTTON_SIZES_MM: [u32; 6] = [25, 32, 38, 50, 59, 75];

impl ButtonStudio {
    pub(super) fn menu_bar(&mut self, root: &mut Ui) {
        egui::Panel::top("menu_bar")
            .exact_size(44.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(root, |ui| {
                let context = ui.ctx().clone();
                let bar = ui.max_rect();
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("BUTTON DESIGNER")
                            .font(display_font(14.0))
                            .color(Color32::WHITE),
                    );
                    ui.add_space(12.0);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    bar_menu(ui, "File", |ui| self.file_menu(ui));
                    bar_menu(ui, "Edit", |ui| self.edit_menu(ui));
                    bar_menu(ui, "Insert", |ui| self.insert_menu(ui));
                    bar_menu(ui, "Arrange", |ui| self.arrange_menu(ui));
                    bar_menu(ui, "View", |ui| self.view_menu(ui));
                    bar_menu(ui, "Help", |ui| {
                        if menu_item(ui, "Shortcuts and tips", "F1", true) {
                            self.help_open = true;
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let export = Button::new(
                            RichText::new(icon_text("download", "Export"))
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(ACCENT)
                        .min_size(vec2(96.0, 30.0));
                        if ui
                            .add(export)
                            .on_hover_text(format!(
                                "Check the design and save it for printing ({})",
                                keys(true, false, "E")
                            ))
                            .clicked()
                        {
                            self.open_export_review();
                        }
                        let save = format!("Save project ({})", keys(true, false, "S"));
                        if top_icon_button(ui, "save", "Save", &save).clicked() {
                            self.save_project();
                        }
                        let open = format!("Open project ({})", keys(true, false, "O"));
                        if top_icon_button(ui, "folder-open", "Open", &open).clicked() {
                            self.open_project(&context);
                        }
                    });
                });

                let name = self
                    .project_path
                    .as_deref()
                    .and_then(|path| path.file_stem())
                    .and_then(|name| name.to_str())
                    .unwrap_or("Untitled button");
                let suffix = if self.design == self.saved_design {
                    ""
                } else {
                    "  •  edited"
                };
                ui.painter().text(
                    bar.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}{suffix}", truncate(name, 32)),
                    egui::FontId::proportional(13.0),
                    Color32::from_gray(205),
                );
            });
    }

    fn file_menu(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        if menu_item(ui, "Open…", &keys(true, false, "O"), true) {
            self.open_project(&context);
        }
        if menu_item(ui, "Start from a template…", "", true) {
            self.library_open = true;
        }
        ui.separator();
        if menu_item(ui, "Save", &keys(true, false, "S"), true) {
            self.save_project();
        }
        if menu_item(ui, "Save as…", &keys(true, true, "S"), true) {
            self.save_project_as();
        }
        ui.separator();
        if menu_item(ui, "Export for printing…", &keys(true, false, "E"), true) {
            self.open_export_review();
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        if menu_item(ui, "Undo", &keys(true, false, "Z"), self.history.can_undo()) {
            self.undo();
        }
        if menu_item(ui, "Redo", &keys(true, true, "Z"), self.history.can_redo()) {
            self.redo();
        }
        ui.separator();
        self.clipboard_items(ui);
        ui.separator();
        if menu_item(ui, "Select all", &keys(true, false, "A"), true) {
            self.select_all();
        }
        if menu_item(ui, "Deselect", "Esc", self.selected.is_some()) {
            self.select_none();
        }
        ui.separator();
        if menu_item(
            ui,
            "Remove all objects…",
            "",
            !self.design.elements.is_empty(),
        ) {
            self.confirm_clear = true;
        }
    }

    fn clipboard_items(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        let selected = self.selected.is_some();
        if menu_item(ui, "Cut", &keys(true, false, "X"), selected) {
            self.copy_to_clipboard(&context);
            self.delete_selected();
        }
        if menu_item(ui, "Copy", &keys(true, false, "C"), selected) {
            self.copy_to_clipboard(&context);
        }
        let copied = !self.clipboard.is_empty();
        if menu_item(ui, "Paste", &keys(true, false, "V"), copied) {
            self.paste_clipboard(&context);
        }
        if menu_item(
            ui,
            "Paste style",
            &keys(true, true, "V"),
            copied && selected,
        ) {
            self.paste_style();
        }
        if menu_item(ui, "Duplicate", &keys(true, false, "D"), selected) {
            self.duplicate_selected();
        }
        if menu_item(ui, "Delete", "Del", selected) {
            self.delete_selected();
        }
    }

    fn insert_menu(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        if menu_item(ui, "Text", "T", true) {
            self.tool = Tool::Text;
        }
        ui.menu_button("Shape", |ui| {
            for shape in ShapeKind::ALL {
                if menu_item(ui, &icon_text(shape_icon(shape), shape.label()), "", true) {
                    self.add_shape_layer(shape);
                }
            }
        });
        if menu_item(ui, "QR code", "Q", true) {
            self.tool = Tool::QrCode;
        }
        if menu_item(ui, "Image or vector artwork…", "I", true) {
            self.import_image(&context);
        }
        ui.separator();
        if menu_item(ui, "Backdrop photo…", "", true) {
            self.import_background_image(&context);
        }
        if menu_item(ui, "Series data (CSV)…", "", true) {
            self.tool = Tool::Series;
            self.import_series();
        }
    }

    fn arrange_menu(&mut self, ui: &mut Ui) {
        self.order_items(ui);
        ui.separator();
        self.group_items(ui);
        ui.separator();
        let selected = self.selected.is_some();
        for (label, rotate, positive) in [
            ("Rotate 15° right", true, true),
            ("Rotate 15° left", true, false),
            ("Enlarge 10%", false, true),
            ("Shrink 10%", false, false),
        ] {
            if menu_item(ui, label, "", selected) {
                self.bulk_transform(rotate, positive);
            }
        }
        ui.separator();
        self.lock_items(ui);
    }

    fn order_items(&mut self, ui: &mut Ui) {
        let selected = self.selected.is_some();
        if menu_item(ui, "Bring to front", &keys(true, true, "]"), selected) {
            self.move_selected_to_edge(true);
        }
        if menu_item(ui, "Bring forward", &keys(true, false, "]"), selected) {
            self.move_selected(true);
        }
        if menu_item(ui, "Send backward", &keys(true, false, "["), selected) {
            self.move_selected(false);
        }
        if menu_item(ui, "Send to back", &keys(true, true, "["), selected) {
            self.move_selected_to_edge(false);
        }
    }

    fn group_items(&mut self, ui: &mut Ui) {
        if menu_item(ui, "Group", &keys(true, false, "G"), self.can_group()) {
            self.toggle_group(false);
        }
        if menu_item(ui, "Ungroup", &keys(true, true, "G"), self.can_ungroup()) {
            self.toggle_group(true);
        }
    }

    fn lock_items(&mut self, ui: &mut Ui) {
        let element = self.selected.and_then(|id| self.design.element(id));
        let locked = element.is_some_and(|element| element.locked);
        let visible = element.is_none_or(|element| element.visible);
        let selected = element.is_some();
        if menu_item(ui, if locked { "Unlock" } else { "Lock" }, "", selected) {
            self.update_selected(|element| element.locked = !locked);
        }
        if menu_item(ui, if visible { "Hide" } else { "Show" }, "", selected) {
            self.update_selected(|element| element.visible = !visible);
        }
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        if menu_item(ui, "Zoom in", &keys(true, false, "+"), true) {
            self.view_request = Some(canvas::ViewRequest::ZoomIn);
        }
        if menu_item(ui, "Zoom out", &keys(true, false, "−"), true) {
            self.view_request = Some(canvas::ViewRequest::ZoomOut);
        }
        self.zoom_menu(ui);
        ui.separator();
        ui.checkbox(&mut self.show_guides, "Print guides");
        ui.checkbox(&mut self.show_rulers, "Rulers");
        ui.checkbox(&mut self.show_preview, "Finished button preview");
        ui.checkbox(&mut self.snapping_enabled, "Snap while moving");
    }

    /// Right-click menu for the selection, shared by the canvas and the layer list.
    pub(super) fn object_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(210.0);
        self.clipboard_items(ui);
        ui.separator();
        if self.selected.is_none() {
            if menu_item(ui, "Select all", &keys(true, false, "A"), true) {
                self.select_all();
            }
            if menu_item(ui, "Fit whole button", &keys(true, false, "0"), true) {
                self.view_request = Some(canvas::ViewRequest::Fit);
            }
            return;
        }
        self.order_items(ui);
        ui.separator();
        self.group_items(ui);
        ui.separator();
        self.lock_items(ui);
    }

    /// Always-visible actions for the selection, in fixed places so they can be learned.
    pub(super) fn arrange_bar(&mut self, root: &mut Ui) {
        egui::Panel::top("arrange_bar")
            .exact_size(42.0)
            .show_separator_line(true)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show(root, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let undo = format!("Undo ({})", keys(true, false, "Z"));
                    if icon_button_labeled(ui, "undo-2", "Undo", &undo, self.history.can_undo())
                        .clicked()
                    {
                        self.undo();
                    }
                    let redo = format!("Redo ({})", keys(true, true, "Z"));
                    if icon_button_labeled(ui, "redo-2", "Redo", &redo, self.history.can_redo())
                        .clicked()
                    {
                        self.redo();
                    }
                    bar_separator(ui);

                    let movable = self.selected.is_some();
                    self.alignment_buttons(ui, movable);
                    let spread = self.selected_ids.len() >= 3;
                    for (icon_name, tooltip, horizontal) in [
                        (
                            "align-horizontal-distribute-center",
                            "Space evenly across (3 or more objects)",
                            true,
                        ),
                        (
                            "align-vertical-distribute-center",
                            "Space evenly down (3 or more objects)",
                            false,
                        ),
                    ] {
                        if icon_button(ui, icon_name, tooltip, spread).clicked() {
                            self.distribute_selected(horizontal);
                        }
                    }
                    bar_separator(ui);

                    let group = format!("Group ({})", keys(true, false, "G"));
                    if icon_button_labeled(ui, "group", "Group", &group, self.can_group())
                        .clicked()
                    {
                        self.toggle_group(false);
                    }
                    let ungroup = format!("Ungroup ({})", keys(true, true, "G"));
                    if icon_button_labeled(ui, "ungroup", "Ungroup", &ungroup, self.can_ungroup())
                        .clicked()
                    {
                        self.toggle_group(true);
                    }
                    bar_separator(ui);

                    let forward = format!("Bring forward ({})", keys(true, false, "]"));
                    if icon_button(ui, "bring-to-front", &forward, movable).clicked() {
                        self.move_selected(true);
                    }
                    let backward = format!("Send backward ({})", keys(true, false, "["));
                    if icon_button(ui, "send-to-back", &backward, movable).clicked() {
                        self.move_selected(false);
                    }
                    let flippable = self.selected_ids.iter().any(|id| {
                        self.design.element(*id).is_some_and(|element| {
                            !element.locked
                                && matches!(
                                    element.kind,
                                    ElementKind::Image { .. } | ElementKind::Shape { .. }
                                )
                        })
                    });
                    if icon_button(ui, "flip-horizontal-2", "Flip horizontally", flippable)
                        .clicked()
                    {
                        self.flip_selected(true);
                    }
                    if icon_button(ui, "flip-vertical-2", "Flip vertically", flippable).clicked() {
                        self.flip_selected(false);
                    }
                    bar_separator(ui);

                    let duplicate = format!("Duplicate ({})", keys(true, false, "D"));
                    if icon_button_labeled(ui, "copy", "Duplicate", &duplicate, movable).clicked()
                    {
                        self.duplicate_selected();
                    }
                    if icon_button_labeled(ui, "trash-2", "Delete", "Delete (Del)", movable)
                        .clicked()
                    {
                        self.delete_selected();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        toggle_button(
                            ui,
                            &mut self.show_guides,
                            "circle-dashed",
                            "Guides",
                            "Show the bleed, finished edge, and safe area",
                        );
                        toggle_button(
                            ui,
                            &mut self.snapping_enabled,
                            "magnet",
                            "Snap",
                            "Line objects up with each other and with the guides while moving. Hold Alt/Option to switch it off for a moment.",
                        );
                    });
                });
            });
    }

    fn alignment_buttons(&mut self, ui: &mut Ui, enabled: bool) {
        if self.align_reference.is_some_and(|reference| {
            self.selected == Some(reference) || self.design.element(reference).is_none()
        }) {
            self.align_reference = None;
        }
        let mut alignment = None;
        for (value, icon_name, tooltip) in [
            (ElementAlignment::Left, "align-start-vertical", "Align left"),
            (
                ElementAlignment::HorizontalCenter,
                "align-center-vertical",
                "Center horizontally",
            ),
            (ElementAlignment::Right, "align-end-vertical", "Align right"),
            (ElementAlignment::Top, "align-start-horizontal", "Align top"),
            (
                ElementAlignment::VerticalCenter,
                "align-center-horizontal",
                "Center vertically",
            ),
            (
                ElementAlignment::Bottom,
                "align-end-horizontal",
                "Align bottom",
            ),
        ] {
            if icon_button(ui, icon_name, tooltip, enabled).clicked() {
                alignment = Some(value);
            }
        }
        let reference = self
            .align_reference
            .and_then(|reference| self.design.element(reference))
            .map(|element| truncate(&element.name(), 12))
            .unwrap_or_else(|| "Button".to_owned());
        ui.add_enabled_ui(enabled, |ui| {
            egui::ComboBox::from_id_salt("alignment_reference")
                .selected_text(format!("to {reference}"))
                .width(104.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.align_reference, None, "Button");
                    for element in &self.design.elements {
                        if self.selected != Some(element.id) {
                            ui.selectable_value(
                                &mut self.align_reference,
                                Some(element.id),
                                truncate(&element.name(), 24),
                            );
                        }
                    }
                })
                .response
                .on_hover_text("What the alignment buttons line objects up with");
        });
        ui.add_space(4.0);

        if let Some(alignment) = alignment {
            self.align_selected(ui.painter(), alignment);
        }
    }

    pub(super) fn tool_rail(&mut self, root: &mut Ui) {
        egui::Panel::left("tool_rail")
            .exact_size(80.0)
            .resizable(false)
            .show_separator_line(true)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(6, 8)),
            )
            .show(root, |ui| {
                let context = ui.ctx().clone();
                ui.spacing_mut().item_spacing.y = 3.0;
                for (tool, tooltip) in [
                    (Tool::Select, "Select, move, and resize objects (V)"),
                    (
                        Tool::Hand,
                        "Drag the view around (H). Holding Space does the same with any tool.",
                    ),
                ] {
                    if rail_button(ui, tool.icon(), tool.label(), tooltip, self.tool == tool) {
                        self.tool = tool;
                    }
                }
                ui.separator();
                for (tool, tooltip) in [
                    (Tool::Text, "Add text (T)"),
                    (Tool::Shape, "Add a star, heart, circle, or other shape (S)"),
                    (Tool::QrCode, "Add a QR code (Q)"),
                ] {
                    if rail_button(ui, tool.icon(), tool.label(), tooltip, self.tool == tool) {
                        self.tool = if self.tool == tool { Tool::Select } else { tool };
                    }
                }
                if rail_button(
                    ui,
                    "image-plus",
                    "Image",
                    "Add a PNG, JPEG, WebP, SVG, or PDF file (I). You can also drop files on the canvas.",
                    false,
                ) {
                    self.import_image(&context);
                }
                ui.separator();
                if rail_button(
                    ui,
                    Tool::Background.icon(),
                    Tool::Background.label(),
                    "Change the color, pattern, or photo behind everything (B)",
                    self.tool == Tool::Background,
                ) {
                    self.edit_backdrop();
                }
                if rail_button(
                    ui,
                    "layout-template",
                    "Templates",
                    "Start from a layout, or save and reuse designs, colors, and styles",
                    self.library_open,
                ) {
                    self.library_open = !self.library_open;
                }
                if rail_button(
                    ui,
                    Tool::Series.icon(),
                    Tool::Series.label(),
                    "Print personalized buttons from a CSV list",
                    self.tool == Tool::Series,
                ) {
                    self.tool = if self.tool == Tool::Series {
                        Tool::Select
                    } else {
                        Tool::Series
                    };
                }
            });
    }

    pub(super) fn status_bar(&mut self, root: &mut Ui) {
        egui::Panel::bottom("status_bar")
            .exact_size(26.0)
            .show_separator_line(true)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(12, 3)),
            )
            .show(root, |ui| {
                ui.horizontal_centered(|ui| {
                    let (color, icon_name) = if self.status_is_error {
                        (ACCENT, "circle-alert")
                    } else {
                        (MINT, "circle-check")
                    };
                    ui.label(RichText::new(icon(icon_name)).size(12.0).color(color));
                    ui.label(
                        RichText::new(truncate(&self.status, 90))
                            .size(12.0)
                            .color(color),
                    )
                    .on_hover_text(&self.status);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let small = |text: String| RichText::new(text).size(12.0).color(MUTED);
                        ui.label(small(format!("{} mm button", self.design.diameter_mm)));
                        if let Some([x, y]) = self.pointer_mm {
                            ui.separator();
                            ui.label(small(format!("X {x:.1}  Y {y:.1} mm")));
                        }
                        ui.separator();
                        ui.label(small(self.hint().to_owned()));
                    });
                });
            });
    }

    /// One line on what the pointer does right now.
    fn hint(&self) -> &'static str {
        match self.tool {
            Tool::Hand => "Drag to move the view",
            Tool::Text => "Click on the button to place your text",
            _ => match self.canvas_interaction {
                Some(CanvasInteraction::Move { .. }) => {
                    "Shift keeps it straight · Alt/Option ignores snapping"
                }
                Some(CanvasInteraction::Resize { .. }) => {
                    "Shift keeps proportions · Alt/Option resizes from the center"
                }
                Some(CanvasInteraction::Rotate { .. }) => "Shift turns in 15° steps",
                None if self.selected_ids.len() > 1 => "Drag a corner to resize them together",
                None if self.selected.is_some() => {
                    "Drag to move · Shift-click adds to the selection · Right-click for more"
                }
                None => "Click an object to edit it · Drag to select several",
            },
        }
    }

    pub(super) fn button_size_picker(&mut self, ui: &mut Ui) {
        let mut size = self.design.diameter_mm;
        egui::ComboBox::from_id_salt("button_size")
            .selected_text(format!("{size} mm round"))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for option in BUTTON_SIZES_MM {
                    ui.selectable_value(&mut size, option, format!("{option} mm round"));
                }
            });
        if size != self.design.diameter_mm {
            self.history.record(self.design.clone());
            self.design.diameter_mm = size;
            self.set_status("Button size updated", false);
        }
    }

    fn can_group(&self) -> bool {
        self.selected_ids.len() >= 2 && !self.selection_is_one_group()
    }

    fn can_ungroup(&self) -> bool {
        self.selected_ids.iter().any(|id| {
            self.design
                .element(*id)
                .is_some_and(|element| element.group_id.is_some())
        })
    }

    fn selection_is_one_group(&self) -> bool {
        let mut groups = self
            .selected_ids
            .iter()
            .filter_map(|id| self.design.element(*id))
            .map(|element| element.group_id);
        match groups.next() {
            Some(Some(first)) => groups.all(|group| group == Some(first)),
            _ => false,
        }
    }

    pub(super) fn select_only(&mut self, id: u64) {
        self.selected = Some(id);
        self.selected_ids = crate::editor::selection_ids(&self.design, &[id]);
    }

    pub(super) fn select_none(&mut self) {
        self.selected = None;
        self.selected_ids.clear();
    }

    pub(super) fn select_all(&mut self) {
        self.selected_ids = self
            .design
            .elements
            .iter()
            .filter(|element| element.visible && !element.locked)
            .map(|element| element.id)
            .collect();
        self.selected = self.selected_ids.last().copied();
        self.tool = Tool::Select;
    }

    pub(super) fn edit_backdrop(&mut self) {
        self.select_none();
        self.tool = Tool::Background;
    }

    /// Changes every selected object as one undoable step.
    pub(super) fn update_selected(&mut self, change: impl Fn(&mut Element)) {
        let previous = self.design.clone();
        for id in &self.selected_ids {
            if let Some(element) = self.design.element_mut(*id) {
                change(element);
            }
        }
        if self.design != previous {
            self.history.record(previous);
        }
    }

    fn flip_selected(&mut self, horizontal: bool) {
        self.update_selected(|element| {
            if element.locked
                || !matches!(
                    element.kind,
                    ElementKind::Image { .. } | ElementKind::Shape { .. }
                )
            {
                return;
            }
            if horizontal {
                element.flip_x = !element.flip_x;
            } else {
                element.flip_y = !element.flip_y;
            }
        });
    }

    fn distribute_selected(&mut self, horizontal: bool) {
        let previous = self.design.clone();
        if crate::editor::distribute_centers(&mut self.design, &self.selected_ids, horizontal) {
            self.history.record(previous);
            self.set_status("Objects spaced evenly", false);
        }
    }

    fn align_selected(&mut self, painter: &egui::Painter, alignment: ElementAlignment) {
        let Some(id) = self.selected else {
            return;
        };
        if self.selected_ids.iter().all(|id| {
            self.design
                .element(*id)
                .is_none_or(|element| element.locked)
        }) {
            self.set_status("Unlock the object to move it", true);
            return;
        }
        let previous = self.design.clone();
        let aligned = if self.selected_ids.len() > 1 {
            align_selection(
                &mut self.design,
                painter,
                &self.selected_ids,
                self.align_reference,
                alignment,
            )
        } else {
            align_element(
                &mut self.design,
                painter,
                id,
                self.align_reference,
                alignment,
            )
        };
        if aligned {
            self.history.record(previous);
            self.set_status("Aligned", false);
        }
    }
}

/// A menu title in the dark top bar.
fn bar_menu(ui: &mut Ui, label: &str, add_contents: impl FnOnce(&mut Ui)) {
    let title = Button::new(
        RichText::new(label)
            .size(13.5)
            .color(Color32::from_gray(232)),
    )
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .frame_when_inactive(false)
    .min_size(vec2(0.0, 28.0));
    egui::containers::menu::MenuButton::from_button(title).ui(ui, |ui| {
        ui.set_min_width(230.0);
        add_contents(ui);
    });
}

fn bar_separator(ui: &mut Ui) {
    ui.add_space(5.0);
    ui.separator();
    ui.add_space(5.0);
}

fn toggle_button(ui: &mut Ui, value: &mut bool, icon_name: &str, label: &str, tooltip: &str) {
    let button = Button::selectable(*value, icon_text(icon_name, label)).min_size(vec2(0.0, 30.0));
    if ui.add(button).on_hover_text(tooltip).clicked() {
        *value = !*value;
    }
}

fn rail_button(ui: &mut Ui, icon_name: &str, label: &str, tooltip: &str, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, label)
    });
    let (fill, color) = if selected {
        (ACCENT, Color32::WHITE)
    } else if response.hovered() {
        (Color32::from_rgb(236, 235, 230), INK)
    } else {
        (Color32::TRANSPARENT, INK)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 7.0, fill);
    painter.text(
        rect.center() - vec2(0.0, 9.0),
        egui::Align2::CENTER_CENTER,
        icon(icon_name),
        egui::FontId::proportional(20.0),
        color,
    );
    painter.text(
        rect.center() + vec2(0.0, 15.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.5),
        color,
    );
    response.on_hover_text(tooltip).clicked()
}
