mod canvas;
mod chrome;
mod inspector;
mod unsaved;

use crate::{
    document::SharedDocument,
    fonts::{AvailableFont, FontCatalog, FontSlant, FontWeight},
    model::{
        BackgroundStyle, Design, DesignColor, ELEMENT_POSITION_LIMIT, Element, ElementKind,
        History, ImageAsset, ShapeKind, TextFont,
    },
    production::{self, IssueSeverity, PreflightIssue, RowPreflight},
    render::{
        TextureMap, element_bounds, export_pdf_series, export_pdf_sheet, export_pixel_size,
        export_png, load_texture, paint_design, paint_preview, paint_trim_boundary,
        render_project_preview_png,
    },
    series::SeriesData,
    svg,
    templates::{self, DesignTemplate, SavedPalette, SavedStyle},
    theme::{ACCENT, CANVAS, HAIRLINE, INK, MINT, MUTED, SURFACE, display_font, icon, icon_text},
};
pub(crate) use inspector::{row as property_row, slider_row};

use eframe::egui::{
    self, Align, Button, Color32, Frame, Key, Layout, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2, vec2,
};
use std::{
    collections::HashMap,
    fs,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

const SNAP_TOLERANCE_POINTS: f32 = 6.0;
const FIELD_MARGIN: egui::Margin = egui::Margin::symmetric(8, 5);
/// Distance kept between the finished edge and important content.
const SAFE_MARGIN_MM: f32 = 2.0;
const BLEED_GUIDE: Color32 = Color32::from_rgb(224, 153, 45);
const SAFE_GUIDE: Color32 = Color32::from_rgb(72, 190, 145);
const SNAP_GUIDE: Color32 = Color32::from_rgb(230, 40, 140);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Hand,
    Text,
    Shape,
    QrCode,
    Background,
    Series,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportKind {
    Png,
    PdfSheet,
    PdfSeries,
    Svg,
}

#[derive(Clone, Copy)]
enum LibraryAction {
    ApplyBuiltin(usize),
    SaveTemplate,
    LoadTemplate,
    SavePalette,
    LoadPalette,
    SaveStyle,
    LoadStyle,
}

#[derive(Clone)]
enum PendingLibraryUpdate {
    Design(Design),
    Style(SavedStyle, Vec<u64>),
}

struct ExportPreflightCache {
    design: Design,
    series_signature: u64,
    design_issues: Vec<PreflightIssue>,
    row_issues: Vec<RowPreflight>,
}

#[derive(Clone, Copy)]
enum CanvasInteraction {
    Move {
        start_pointer: egui::Pos2,
    },
    Resize {
        id: u64,
        handle: [f32; 2],
        start_pointer: egui::Pos2,
    },
    Rotate {
        pivot: egui::Pos2,
        start_angle: f32,
    },
}

#[derive(Clone, Copy)]
enum ElementAlignment {
    Left,
    HorizontalCenter,
    Right,
    Top,
    VerticalCenter,
    Bottom,
}

impl Tool {
    #[cfg(test)]
    const ALL: [Self; 7] = [
        Self::Select,
        Self::Hand,
        Self::Text,
        Self::Shape,
        Self::QrCode,
        Self::Background,
        Self::Series,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Hand => "Pan",
            Self::Text => "Text",
            Self::Shape => "Shapes",
            Self::QrCode => "QR code",
            Self::Background => "Backdrop",
            Self::Series => "Series",
        }
    }

    /// Heading of the tool's floating options.
    fn title(self) -> &'static str {
        match self {
            Self::Text => "Add text",
            Self::Shape => "Add a shape",
            Self::QrCode => "Add a QR code",
            Self::Series => "Personalized series",
            _ => self.label(),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Select => "mouse-pointer-2",
            Self::Hand => "hand",
            Self::Text => "type",
            Self::Shape => "shapes",
            Self::QrCode => "qr-code",
            Self::Background => "palette",
            Self::Series => "table-2",
        }
    }
}

pub struct ButtonStudio {
    design: Design,
    document: SharedDocument,
    document_revision: u64,
    history: History,
    selected: Option<u64>,
    selected_ids: Vec<u64>,
    clipboard: Vec<Element>,
    clipboard_assets: HashMap<String, ImageAsset>,
    layer_drag_source: Option<u64>,
    keep_proportions: bool,
    snapping_enabled: bool,
    tool: Tool,
    draft_text: String,
    draft_text_curvature: f32,
    draft_qr: String,
    series_data: Option<SeriesData>,
    align_reference: Option<u64>,
    textures: TextureMap,
    project_path: Option<PathBuf>,
    status: String,
    status_is_error: bool,
    show_guides: bool,
    show_rulers: bool,
    show_preview: bool,
    view: canvas::CanvasView,
    view_request: Option<canvas::ViewRequest>,
    /// The pointer currently moves the view instead of objects.
    panning: bool,
    /// Pointer position on the canvas, from the button's center.
    pointer_mm: Option<[f32; 2]>,
    /// Move the keyboard to the selected object's content field.
    focus_content: bool,
    /// When the current run of small property edits was last extended.
    edit_burst: Option<f64>,
    frame_time: f64,
    /// The design as last opened or saved, to tell whether it was edited.
    /// Nothing for a restored backup, which is not in a project file yet.
    saved_design: Option<Design>,
    /// Name of the project whose backup was restored.
    restored_name: Option<String>,
    backups: Option<crate::backup::Backups>,
    restore: unsaved::RestoreWindow,
    quit_guard: Arc<crate::backup::QuitGuard>,
    unsaved_prompt: Option<unsaved::PendingAction>,
    /// Closing was agreed to, or there was nothing to lose.
    quitting: bool,
    /// Text put on the system clipboard along with copied objects.
    clipboard_text: String,
    canvas_interaction: Option<CanvasInteraction>,
    resize_snapshot: Vec<Element>,
    move_snapshot: Vec<Element>,
    marquee_start: Option<egui::Pos2>,
    font_catalog: FontCatalog,
    font_search: String,
    font_browser_family: String,
    font_browser_weight: FontWeight,
    font_browser_slant: FontSlant,
    font_preview_key: Option<String>,
    font_preview_texture: Option<egui::TextureHandle>,
    font_browser_open: bool,
    font_browser_target: Option<u64>,
    focus_font_search: bool,
    pending_font_change: Option<(u64, TextFont)>,
    pending_project: Option<unsaved::ProjectToOpen>,
    project_paths: Receiver<PathBuf>,
    library_open: bool,
    export_review_open: bool,
    export_kind: ExportKind,
    export_start: usize,
    export_end: usize,
    export_copies: usize,
    export_preview_entry: usize,
    skip_invalid_rows: bool,
    export_preflight_cache: Option<ExportPreflightCache>,
    saved_palette: Option<SavedPalette>,
    pending_library_update: Option<PendingLibraryUpdate>,
    library_template_name: String,
    help_open: bool,
    confirm_clear: bool,
}

impl ButtonStudio {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        Self::with_document(context, SharedDocument::new(Design::default()))
    }

    pub fn with_document(context: &eframe::CreationContext<'_>, document: SharedDocument) -> Self {
        let (_, project_paths) = mpsc::channel();
        Self::with_document_and_project_paths(context, document, project_paths)
    }

    pub fn with_document_and_project_paths(
        context: &eframe::CreationContext<'_>,
        document: SharedDocument,
        project_paths: Receiver<PathBuf>,
    ) -> Self {
        crate::theme::install(&context.egui_ctx);
        let font_catalog = FontCatalog::discover();
        let font_count = font_catalog.available.len();
        let (design, document_revision) = document
            .snapshot()
            .unwrap_or_else(|_| (Design::default(), 0));
        let selected = design.elements.last().map(|element| element.id);
        document.attach_editor(&context.egui_ctx);
        let mut app = Self {
            saved_design: Some(design.clone()),
            restored_name: None,
            backups: None,
            restore: Default::default(),
            quit_guard: Arc::new(crate::backup::QuitGuard::new(document.clone())),
            unsaved_prompt: None,
            quitting: false,
            design,
            document,
            document_revision,
            history: History::default(),
            selected,
            selected_ids: selected.into_iter().collect(),
            clipboard: Vec::new(),
            clipboard_assets: HashMap::new(),
            layer_drag_source: None,
            keep_proportions: false,
            snapping_enabled: true,
            tool: Tool::Select,
            draft_text: "YOUR TEXT".to_owned(),
            draft_text_curvature: 0.0,
            draft_qr: "https://example.com".to_owned(),
            series_data: None,
            align_reference: None,
            textures: TextureMap::default(),
            project_path: None,
            status: format!("Ready · {font_count} fonts available"),
            status_is_error: false,
            show_guides: true,
            show_rulers: true,
            show_preview: true,
            view: canvas::CanvasView::default(),
            view_request: None,
            panning: false,
            pointer_mm: None,
            focus_content: false,
            edit_burst: None,
            frame_time: 0.0,
            clipboard_text: String::new(),
            canvas_interaction: None,
            resize_snapshot: Vec::new(),
            move_snapshot: Vec::new(),
            marquee_start: None,
            font_catalog,
            font_search: String::new(),
            font_browser_family: String::new(),
            font_browser_weight: FontWeight::Regular,
            font_browser_slant: FontSlant::Normal,
            font_preview_key: None,
            font_preview_texture: None,
            font_browser_open: false,
            font_browser_target: None,
            focus_font_search: false,
            pending_font_change: None,
            pending_project: None,
            project_paths,
            library_open: false,
            export_review_open: false,
            export_kind: ExportKind::PdfSheet,
            export_start: 1,
            export_end: 1,
            export_copies: 1,
            export_preview_entry: 1,
            skip_invalid_rows: false,
            export_preflight_cache: None,
            saved_palette: None,
            pending_library_update: None,
            library_template_name: "My button template".into(),
            help_open: false,
            confirm_clear: false,
        };
        app.start_backups(crate::backup::default_directory());
        app
    }

    fn sync_from_document(&mut self, context: &egui::Context) {
        if self.document.revision() == self.document_revision {
            return;
        }
        let Ok((design, revision)) = self.document.snapshot() else {
            return;
        };
        if revision == self.document_revision {
            return;
        }
        if design == self.design {
            self.document_revision = revision;
            return;
        }
        self.history.record(self.design.clone());
        self.design = design;
        self.document_revision = revision;
        self.selected = self
            .selected
            .filter(|id| self.design.element(*id).is_some());
        self.selected_ids
            .retain(|id| self.design.element(*id).is_some());
        self.reload_textures(context);
        self.set_status("Design updated through MCP", false);
    }

    fn publish_to_document(&mut self) {
        if let Ok(revision) = self
            .document
            .replace_if_revision(self.document_revision, &self.design)
        {
            self.document_revision = revision;
        }
    }

    fn text_controls(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Click on the button to place it, or use Add text.").color(MUTED));
        ui.add(
            egui::TextEdit::singleline(&mut self.draft_text)
                .margin(FIELD_MARGIN)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        text_arc_controls(ui, &mut self.draft_text_curvature);
        if ui
            .add_enabled(
                !self.draft_text.trim().is_empty(),
                Button::new(RichText::new(icon_text("plus", "Add text")).color(Color32::WHITE))
                    .fill(INK),
            )
            .clicked()
        {
            let text = self.draft_text.clone();
            self.add_text_layer(&text, None);
        }

        ui.add_space(12.0);
        ui.label(section_label("QUICK PHRASES"));
        ui.horizontal_wrapped(|ui| {
            for preset in ["HELLO", "TEAM 2026", "I MADE THIS"] {
                if ui.button(preset).clicked() {
                    self.add_text_layer(preset, None);
                }
            }
        });
    }

    fn add_text_layer(&mut self, text: &str, position: Option<[f32; 2]>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.history.record(self.design.clone());
        let id = self.design.add_text(text.to_owned());
        if let Some(element) = self.design.element_mut(id) {
            if let Some(position) = position {
                element.position = position;
            }
            if let ElementKind::Text { curvature, .. } = &mut element.kind {
                *curvature = self.draft_text_curvature;
            }
        }
        self.select_only(id);
        self.focus_content = true;
        self.tool = Tool::Select;
        self.set_status("Text added · type to change it", false);
    }

    fn shape_controls(&mut self, ui: &mut Ui) {
        egui::Grid::new("shape_grid")
            .num_columns(2)
            .spacing(vec2(8.0, 8.0))
            .show(ui, |ui| {
                for (index, shape) in ShapeKind::ALL.into_iter().enumerate() {
                    if ui
                        .add_sized(
                            [113.0, 38.0],
                            Button::new(icon_text(shape_icon(shape), shape.label())),
                        )
                        .clicked()
                    {
                        self.add_shape_layer(shape);
                    }
                    if index % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn add_shape_layer(&mut self, shape: ShapeKind) {
        self.history.record(self.design.clone());
        let id = self.design.add_shape(shape);
        self.select_only(id);
        self.tool = Tool::Select;
        self.set_status(format!("{} added", shape.label()), false);
    }

    fn qr_code_controls(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Link or text to open when scanned").color(MUTED));
        ui.add(
            egui::TextEdit::multiline(&mut self.draft_qr)
                .margin(FIELD_MARGIN)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        if ui
            .add_enabled(
                !self.draft_qr.trim().is_empty(),
                Button::new(RichText::new(icon_text("plus", "Add QR code")).color(Color32::WHITE))
                    .fill(INK),
            )
            .clicked()
        {
            self.history.record(self.design.clone());
            let id = self.design.add_qr_code(self.draft_qr.trim().to_owned());
            self.select_only(id);
            self.tool = Tool::Select;
            self.set_status("QR code added", false);
        }
    }

    fn series_controls(&mut self, ui: &mut Ui) {
        let selected = self.selected;
        if let Some(series) = &self.series_data {
            ui.label(RichText::new(&series.source_name).strong());
            ui.label(
                RichText::new(format!(
                    "{} rows · {} columns",
                    series.rows.len(),
                    series.columns.len()
                ))
                .color(MUTED),
            );
            ui.add_space(8.0);
            ui.label(section_label("INSERT VARIABLE"));
            let columns = series.columns.clone();
            let mut inserted = None;
            ui.horizontal_wrapped(|ui| {
                for column in columns {
                    if ui.button(format!("{{{{{column}}}}}")).clicked() {
                        inserted = Some(column);
                    }
                }
            });
            if let (Some(id), Some(column)) = (selected, inserted) {
                let previous = self.design.clone();
                if let Some(element) = self.design.element_mut(id) {
                    let content = match &mut element.kind {
                        ElementKind::Text { text, .. } => Some(text),
                        ElementKind::QrCode { content, .. } => Some(content),
                        _ => None,
                    };
                    if let Some(content) = content {
                        if !content.is_empty() && !content.ends_with(char::is_whitespace) {
                            content.push(' ');
                        }
                        content.push_str(&format!("{{{{{column}}}}}"));
                        self.history.record(previous);
                        self.set_status("Series variable inserted", false);
                    } else {
                        self.set_status("Select a text or QR layer first", true);
                    }
                }
            }
            ui.add_space(10.0);
            if ui
                .add_sized(
                    [ui.available_width(), 42.0],
                    Button::new(icon_text("printer", "Review series export")),
                )
                .clicked()
            {
                self.open_export_review();
            }
            if ui.button(icon_text("x", "Remove series data")).clicked() {
                self.series_data = None;
                self.set_status("Series data removed", false);
            }
        } else {
            ui.label(RichText::new("Import CSV, TSV, or semicolon-separated data.").color(MUTED));
            if ui
                .add_sized(
                    [ui.available_width(), 48.0],
                    Button::new(
                        RichText::new(icon_text("table-2", "Import series data"))
                            .color(Color32::WHITE),
                    )
                    .fill(INK),
                )
                .clicked()
            {
                self.import_series();
            }
        }
    }

    fn handle_shortcuts(&mut self, context: &egui::Context) {
        if self.unsaved_prompt.is_some() {
            return;
        }
        // Save, open, and the view stay available while typing.
        let global = context.input(|input| {
            let modifiers = input.modifiers;
            let command = |key| modifiers.command && input.key_pressed(key);
            [
                command(Key::S) && !modifiers.shift,
                command(Key::S) && modifiers.shift,
                command(Key::O),
                command(Key::Plus) || command(Key::Equals),
                command(Key::Minus),
                command(Key::Num0),
                command(Key::Num2),
                input.key_pressed(Key::F1),
            ]
        });
        let [
            save,
            save_as,
            open,
            zoom_in,
            zoom_out,
            fit,
            zoom_selection,
            help,
        ] = global;
        if save {
            self.save_project();
        }
        if save_as {
            self.save_project_as();
        }
        if open {
            self.open_project(context);
        }
        for (pressed, request) in [
            (zoom_in, canvas::ViewRequest::ZoomIn),
            (zoom_out, canvas::ViewRequest::ZoomOut),
            (fit, canvas::ViewRequest::Fit),
            (zoom_selection, canvas::ViewRequest::Selection),
        ] {
            if pressed {
                self.view_request = Some(request);
            }
        }
        if help {
            self.help_open = !self.help_open;
        }

        if context.egui_wants_keyboard_input() {
            return;
        }
        self.handle_clipboard_events(context);

        let modifiers = context.input(|input| input.modifiers);
        let pressed = |key| context.input(|input| input.key_pressed(key));
        if modifiers.command {
            if pressed(Key::Z) {
                if modifiers.shift {
                    self.redo();
                } else {
                    self.undo();
                }
            } else if pressed(Key::Y) {
                self.redo();
            }
            if pressed(Key::E) {
                self.open_export_review();
            }
            if pressed(Key::D) {
                self.duplicate_selected();
            }
            if pressed(Key::A) {
                self.select_all();
            }
            if pressed(Key::G) {
                self.toggle_group(modifiers.shift);
            }
            // Shift turns the brackets into braces on some keyboard layouts.
            let forward = pressed(Key::CloseBracket) || pressed(Key::CloseCurlyBracket);
            let backward = pressed(Key::OpenBracket) || pressed(Key::OpenCurlyBracket);
            if pressed(Key::PageUp) || (forward && modifiers.shift) {
                self.move_selected_to_edge(true);
            } else if forward {
                self.move_selected(true);
            }
            if pressed(Key::PageDown) || (backward && modifiers.shift) {
                self.move_selected_to_edge(false);
            } else if backward {
                self.move_selected(false);
            }
            return;
        }

        if !modifiers.shift && !modifiers.alt {
            for (key, tool) in [
                (Key::V, Tool::Select),
                (Key::H, Tool::Hand),
                (Key::T, Tool::Text),
                (Key::S, Tool::Shape),
                (Key::Q, Tool::QrCode),
            ] {
                if pressed(key) {
                    self.tool = tool;
                }
            }
            if pressed(Key::B) {
                self.edit_backdrop();
            }
            if pressed(Key::I) {
                self.import_image(context);
            }
        }
        // An open menu takes Escape for itself.
        if pressed(Key::Escape) && !egui::Popup::is_any_open(context) {
            self.escape();
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.delete_selected();
        }

        let step_mm = if modifiers.shift { 2.5 } else { 0.5 };
        let step = step_mm * 2.0 / self.design.artwork_diameter_mm();
        let axis = |positive, negative| {
            (i8::from(pressed(positive)) - i8::from(pressed(negative))) as f32 * step
        };
        let nudge = [
            axis(Key::ArrowRight, Key::ArrowLeft),
            axis(Key::ArrowDown, Key::ArrowUp),
        ];
        if nudge != [0.0, 0.0] && !self.selected_ids.is_empty() {
            let previous = self.design.clone();
            crate::editor::move_selection(&mut self.design, &self.selected_ids, nudge);
            if self.design != previous {
                self.record_edit(previous);
            }
        }
    }

    /// Platforms deliver copy, cut, and paste as their own events, not as key presses.
    fn handle_clipboard_events(&mut self, context: &egui::Context) {
        let (events, shift) = context.input(|input| (input.events.clone(), input.modifiers.shift));
        for event in events {
            match event {
                egui::Event::Copy => self.copy_to_clipboard(context),
                egui::Event::Cut => {
                    self.copy_to_clipboard(context);
                    self.delete_selected();
                }
                egui::Event::Paste(_) if shift => self.paste_style(),
                egui::Event::Paste(text) => self.paste_text(context, &text),
                _ => {}
            }
        }
    }

    /// Steps back out: closes a dialog, cancels a drag, closes the tool, or deselects.
    fn escape(&mut self) {
        let dialogs = [
            &mut self.confirm_clear,
            &mut self.restore.open,
            &mut self.help_open,
            &mut self.font_browser_open,
            &mut self.export_review_open,
            &mut self.library_open,
        ];
        if let Some(open) = dialogs.into_iter().find(|open| **open) {
            *open = false;
        } else if self.canvas_interaction.take().is_some() {
            self.history.undo(&mut self.design);
            self.set_status("Cancelled", false);
        } else if self.tool != Tool::Select {
            self.tool = Tool::Select;
        } else {
            self.select_none();
        }
    }

    fn import_image(&mut self, context: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "svg", "pdf"])
            .pick_file()
        else {
            return;
        };
        self.import_image_path(context, &path);
    }

    fn import_image_path(&mut self, context: &egui::Context, path: &std::path::Path) {
        let previous = self.design.clone();
        let (asset_id, aspect_ratio) = match self.design.import_asset_path(path) {
            Ok(asset) => asset,
            Err(error) => {
                self.set_status(format!("Could not import image: {error}"), true);
                return;
            }
        };
        let texture = self
            .design
            .asset(&asset_id)
            .and_then(|asset| load_texture(context, &asset_id, asset));
        match texture {
            Ok(texture) => {
                let id = self.design.add_image(asset_id.clone(), aspect_ratio);
                self.history.record(previous);
                self.textures.insert(asset_id, texture);
                self.select_only(id);
                self.tool = Tool::Select;
                self.set_status("Image added", false);
            }
            Err(error) => {
                self.design = previous;
                self.set_status(error, true);
            }
        }
    }

    /// Adds files dropped on the window, or opens a dropped project.
    fn import_dropped_files(&mut self, context: &egui::Context) {
        if self.unsaved_prompt.is_some() {
            return;
        }
        let paths = context.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        for path in paths {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if extension == "buttonstudio" {
                self.open_project_path(context, path);
            } else {
                self.import_image_path(context, &path);
            }
        }
    }

    fn import_background_image(&mut self, context: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "svg", "pdf"])
            .pick_file()
        else {
            return;
        };

        let previous = self.design.clone();
        let (asset_id, aspect_ratio) = match self.design.import_asset_path(&path) {
            Ok(asset) => asset,
            Err(error) => {
                self.set_status(format!("Could not import backdrop: {error}"), true);
                return;
            }
        };
        let texture = match self
            .design
            .asset(&asset_id)
            .and_then(|asset| load_texture(context, &asset_id, asset))
        {
            Ok(texture) => texture,
            Err(error) => {
                self.design = previous;
                self.set_status(error, true);
                return;
            }
        };
        self.design
            .set_background_image(asset_id.clone(), aspect_ratio);
        if self.design.background_style == BackgroundStyle::None {
            // "None" hides everything behind the objects, including photos.
            self.design.background_style = BackgroundStyle::Solid;
        }
        self.history.record(previous);
        self.textures.insert(asset_id, texture);
        self.set_status("Backdrop photo added", false);
    }

    fn import_series(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Delimited data", &["csv", "tsv", "txt"])
            .pick_file()
        else {
            return;
        };
        match SeriesData::from_path(&path) {
            Ok(series) => {
                let rows = series.rows.len();
                self.series_data = Some(series);
                self.export_kind = ExportKind::PdfSeries;
                self.export_start = 1;
                self.export_end = rows;
                self.export_preview_entry = 1;
                self.export_preflight_cache = None;
                self.set_status(format!("Imported {rows} series rows"), false);
            }
            Err(error) => self.set_status(error, true),
        }
    }

    fn save_project(&mut self) {
        match self.project_path.clone() {
            Some(path) => self.write_project(path),
            None => self.save_project_as(),
        }
    }

    fn save_project_as(&mut self) {
        let name = if self.project_path.is_some() || self.restored_name.is_some() {
            self.project_name()
        } else {
            "my-button".into()
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Button Designer project", &["buttonstudio"])
            .set_file_name(format!("{name}.buttonstudio"))
            .save_file()
        else {
            return;
        };
        self.write_project(path);
    }

    fn write_project(&mut self, mut path: PathBuf) {
        if path.extension().is_none() {
            path.set_extension("buttonstudio");
        }

        let preview = match render_project_preview_png(&self.design, 512) {
            Ok(preview) => preview,
            Err(error) => {
                self.set_status(format!("Could not prepare project preview: {error}"), true);
                return;
            }
        };
        let json = match self
            .design
            .to_project_json_with_preview(Some((&preview, 512, 512)))
        {
            Ok(json) => json,
            Err(error) => {
                self.set_status(format!("Could not prepare project: {error}"), true);
                return;
            }
        };
        match crate::storage::write_file(&path, &json) {
            Ok(()) => {
                self.project_path = Some(path);
                self.restored_name = None;
                self.saved_design = Some(self.design.clone());
                self.set_status("Project saved", false);
            }
            Err(error) => self.set_status(format!("Could not save project: {error}"), true),
        }
    }

    fn open_project(&mut self, context: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Button Designer project", &["buttonstudio", "json"])
            .pick_file()
        else {
            return;
        };
        self.open_project_path(context, path);
    }

    pub fn open_project_path(&mut self, context: &egui::Context, path: PathBuf) {
        let result = fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| Design::from_project_json(&bytes, Some(&path)));
        match result {
            Ok(design) => self.request_open(
                context,
                unsaved::ProjectToOpen {
                    design,
                    source: unsaved::ProjectSource::File(path),
                },
            ),
            Err(error) => self.set_status(format!("Could not open project: {error}"), true),
        }
    }

    fn open_external_project(&mut self, context: &egui::Context) {
        if self.unsaved_prompt.is_none()
            && let Some(path) = self.project_paths.try_iter().last()
        {
            self.open_project_path(context, path);
        }
    }

    fn reload_textures(&mut self, context: &egui::Context) {
        self.textures.clear();
        for (asset_id, asset) in &self.design.assets {
            if let Ok(texture) = load_texture(context, asset_id, asset) {
                self.textures.insert(asset_id.clone(), texture);
            }
        }
    }

    fn apply_pending_updates(&mut self, context: &egui::Context) {
        if let Some(project) = self.pending_project.take() {
            self.replace_project(context, project);
        }

        if let Some((id, font)) = self.pending_font_change.take() {
            let previous = self.design.clone();
            if let Some(element) = self.design.element_mut(id)
                && let ElementKind::Text {
                    font: element_font, ..
                } = &mut element.kind
            {
                *element_font = font;
                self.history.record(previous);
                self.set_status("Text font updated", false);
            }
        }

        if let Some(update) = self.pending_library_update.take() {
            match update {
                PendingLibraryUpdate::Design(design) => {
                    self.history.record(self.design.clone());
                    self.design = design;
                    self.selected = self.design.elements.last().map(|element| element.id);
                    self.selected_ids = self.selected.into_iter().collect();
                    self.reload_textures(context);
                    self.set_status("Template applied", false);
                }
                PendingLibraryUpdate::Style(style, ids) => {
                    let previous = self.design.clone();
                    for id in ids {
                        if let Some(element) = self.design.element_mut(id) {
                            element.color = style.color;
                            element.opacity = style.opacity;
                            element.appearance = style.appearance.clone();
                            if let ElementKind::Text {
                                font, font_size, ..
                            } = &mut element.kind
                            {
                                if let Some(saved_font) = &style.font {
                                    *font = saved_font.clone();
                                }
                                if let Some(saved_size) = style.font_size {
                                    *font_size = saved_size;
                                }
                            }
                        }
                    }
                    if self.design != previous {
                        self.history.record(previous);
                        self.set_status("Saved style applied", false);
                    }
                }
            }
            self.export_preflight_cache = None;
        }
    }

    fn refresh_font_preview(&mut self, context: &egui::Context) {
        let font = font_variant(
            &self.font_catalog.available,
            &self.font_browser_family,
            self.font_browser_weight,
            self.font_browser_slant,
        )
        .map(|font| font.spec.clone());
        let key = font.as_ref().map(TextFont::registration_key);
        if self.font_preview_key == key {
            return;
        }
        self.font_preview_key = key.clone();
        let texture_key = key.unwrap_or_else(|| "unavailable".to_owned());
        self.font_preview_texture = font.and_then(|font| {
            let image = crate::text_raster::render_line(
                "Aa Bb 123 · Quick brown fox",
                28.0,
                &font,
                image::Rgba([29, 31, 36, 255]),
            )?;
            let size = [image.width() as usize, image.height() as usize];
            if size[0] == 0 || size[1] == 0 {
                return None;
            }
            let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            Some(context.load_texture(
                format!("font-preview-{texture_key}"),
                image,
                egui::TextureOptions::LINEAR,
            ))
        });
    }

    fn show_font_browser(&mut self, id: u64) {
        let current = self
            .design
            .element(id)
            .and_then(|element| match &element.kind {
                ElementKind::Text { font, .. } => Some(font.clone()),
                _ => None,
            });
        self.font_browser_target = Some(id);
        self.font_browser_open = true;
        self.focus_font_search = true;
        self.font_search.clear();
        let available = &self.font_catalog.available;
        let initial = current
            .and_then(|current| {
                available
                    .iter()
                    .find(|candidate| candidate.spec == current)
                    .or_else(|| {
                        available.iter().find(|candidate| {
                            candidate.spec.family.eq_ignore_ascii_case(&current.family)
                        })
                    })
            })
            .or_else(|| available.first());
        if let Some(font) = initial {
            self.font_browser_family = font.spec.family.clone();
            self.font_browser_weight = font.weight;
            self.font_browser_slant = font.slant;
        }
    }

    fn font_browser(&mut self, context: &egui::Context) {
        if !self.font_browser_open {
            return;
        }
        let Some(target) = self.font_browser_target else {
            self.font_browser_open = false;
            return;
        };
        if !self
            .design
            .element(target)
            .is_some_and(|element| matches!(&element.kind, ElementKind::Text { .. }))
        {
            self.font_browser_open = false;
            self.font_browser_target = None;
            return;
        }

        self.refresh_font_preview(context);
        let preview_texture = self.font_preview_texture.clone();

        let available = &self.font_catalog.available;
        let search = &mut self.font_search;
        let focus_search = &mut self.focus_font_search;
        let mut selected = None;
        let mut open = self.font_browser_open;
        let mut close_after_selection = false;
        let mut selected_family = self.font_browser_family.clone();
        let mut selected_weight = self.font_browser_weight;
        let mut selected_slant = self.font_browser_slant;
        let previous_selection = (selected_family.clone(), selected_weight, selected_slant);

        centered_window(context, "Installed fonts")
            .id(egui::Id::new("installed-font-browser"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(760.0, 560.0))
            .min_width(620.0)
            .min_height(460.0)
            .show(context, |ui| {
                ui.label(
                    RichText::new(
                        "Choose a font family, then set its weight and style independently.",
                    )
                    .size(12.0)
                    .color(MUTED),
                );
                let response = ui.add(
                    egui::TextEdit::singleline(search)
                        .hint_text("Search font families, weights, or styles")
                        .desired_width(ui.available_width()),
                );
                if *focus_search {
                    response.request_focus();
                    *focus_search = false;
                }

                let families = matching_font_families(available, search);
                let matching_face_count = matching_fonts(available, search).len();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} families · {matching_face_count} matching faces",
                            families.len()
                        ))
                        .size(11.0)
                        .color(MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} families · {} faces installed",
                                matching_font_families(available, "").len(),
                                available.len()
                            ))
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                });
                ui.separator();

                ui.horizontal(|ui| {
                    let family_width = (ui.available_width() * 0.4).clamp(220.0, 290.0);
                    const FAMILY_LIST_HEIGHT: f32 = 320.0;
                    ui.allocate_ui(vec2(family_width, FAMILY_LIST_HEIGHT), |ui| {
                        ui.vertical(|ui| {
                            ui.label(section_label("FONT FAMILIES"));
                            ui.add_space(4.0);
                            if families.is_empty() {
                                ui.label(RichText::new("No matching font families.").color(MUTED));
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("font-family-list")
                                    .min_scrolled_height(220.0)
                                    .max_height(FAMILY_LIST_HEIGHT - 28.0)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysVisible,
                                    )
                                    .show(ui, |ui| {
                                        for family in &families {
                                            let face_count = available
                                                .iter()
                                                .filter(|font| {
                                                    font.spec.family.eq_ignore_ascii_case(family)
                                                })
                                                .count();
                                            let label = format!(
                                                "{}  ·  {face_count}",
                                                truncate(family, 26)
                                            );
                                            if ui
                                                .selectable_label(
                                                    selected_family.eq_ignore_ascii_case(family),
                                                    label,
                                                )
                                                .clicked()
                                            {
                                                selected_family = family.clone();
                                                if let Some(font) = preferred_font_variant(
                                                    available,
                                                    &selected_family,
                                                ) {
                                                    selected_weight = font.weight;
                                                    selected_slant = font.slant;
                                                }
                                            }
                                        }
                                    });
                            }
                        });
                    });

                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label(section_label("FONT STYLE"));
                        ui.add_space(4.0);

                        let weight_options =
                            font_weights_for_family(available, &selected_family, selected_slant);
                        let previous_weight = selected_weight;
                        ui.horizontal(|ui| {
                            ui.label("Weight");
                            egui::ComboBox::from_id_salt("font_weight")
                                .selected_text(selected_weight.label())
                                .width(148.0)
                                .show_ui(ui, |ui| {
                                    for weight in &weight_options {
                                        ui.selectable_value(
                                            &mut selected_weight,
                                            *weight,
                                            weight.label(),
                                        );
                                    }
                                });
                        });
                        if previous_weight != selected_weight {
                            let slant_options = font_slants_for_family(
                                available,
                                &selected_family,
                                selected_weight,
                            );
                            if !slant_options.contains(&selected_slant) {
                                selected_slant = preferred_slant(&slant_options);
                            }
                        }

                        let slant_options =
                            font_slants_for_family(available, &selected_family, selected_weight);
                        ui.horizontal(|ui| {
                            ui.label("Style");
                            egui::ComboBox::from_id_salt("font_slant")
                                .selected_text(selected_slant.label())
                                .width(148.0)
                                .show_ui(ui, |ui| {
                                    for slant in &slant_options {
                                        ui.selectable_value(
                                            &mut selected_slant,
                                            *slant,
                                            slant.label(),
                                        );
                                    }
                                });
                        });

                        let chosen_variant = font_variant(
                            available,
                            &selected_family,
                            selected_weight,
                            selected_slant,
                        );
                        ui.add_space(10.0);
                        ui.label(section_label("PREVIEW"));
                        Frame::new()
                            .fill(Color32::from_rgb(250, 249, 246))
                            .stroke(Stroke::new(1.0, Color32::from_gray(220)))
                            .inner_margin(egui::Margin::same(12))
                            .corner_radius(5.0)
                            .show(ui, |ui| {
                                if let Some(texture) = &preview_texture {
                                    let size = texture.size_vec2();
                                    let scale = (ui.available_width() / size.x).min(1.0);
                                    ui.add(egui::Image::new((texture.id(), size * scale)));
                                } else {
                                    ui.label(
                                        RichText::new("Preview unavailable for this face.")
                                            .color(MUTED),
                                    );
                                }
                            });
                        if let Some(font) = chosen_variant {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    font.spec.family,
                                    font.weight.label(),
                                    font.slant.label()
                                ))
                                .size(11.0)
                                .color(MUTED),
                            );
                            if ui.button(icon_text("check", "Use this font")).clicked() {
                                selected = Some(font.spec.clone());
                                close_after_selection = true;
                            }
                        } else {
                            ui.label(
                                RichText::new("No face has this style combination.").color(MUTED),
                            );
                        }
                    });
                });
            });

        let selection = (selected_family, selected_weight, selected_slant);
        if selection
            != (
                previous_selection.0.clone(),
                previous_selection.1,
                previous_selection.2,
            )
        {
            self.font_browser_family = selection.0;
            self.font_browser_weight = selection.1;
            self.font_browser_slant = selection.2;
            self.refresh_font_preview(context);
            context.request_repaint();
        }
        self.font_browser_open = open && !close_after_selection;
        if !self.font_browser_open {
            self.font_browser_target = None;
        }
        if let Some(font) = selected {
            self.pending_font_change = Some((target, font));
            context.request_repaint();
        }
    }

    fn open_export_review(&mut self) {
        if let Some(series) = &self.series_data {
            self.export_kind = ExportKind::PdfSeries;
            self.export_start = self.export_start.clamp(1, series.rows.len());
            self.export_end = self.export_end.clamp(self.export_start, series.rows.len());
            self.export_preview_entry = self.export_preview_entry.clamp(1, series.rows.len());
        } else if self.export_kind == ExportKind::PdfSeries {
            self.export_kind = ExportKind::PdfSheet;
        }
        self.export_review_open = true;
    }

    fn refresh_export_preflight(&mut self) {
        let signature = self.series_data.as_ref().map(series_signature).unwrap_or(0);
        let cached = self.export_preflight_cache.as_ref().is_some_and(|cache| {
            cache.design == self.design && cache.series_signature == signature
        });
        if cached {
            return;
        }
        let design_issues = production::preflight_design(&self.design);
        let row_issues = self
            .series_data
            .as_ref()
            .map(|series| production::preflight_series(&self.design, &series.rows, 2))
            .unwrap_or_default();
        self.export_preflight_cache = Some(ExportPreflightCache {
            design: self.design.clone(),
            series_signature: signature,
            design_issues,
            row_issues,
        });
    }

    fn export_review_window(&mut self, context: &egui::Context) {
        if !self.export_review_open {
            return;
        }
        self.refresh_export_preflight();
        let mut open = self.export_review_open;
        let design = self.design.clone();
        let textures = self.textures.clone();
        let series = self.series_data.clone();
        let issues = self
            .export_preflight_cache
            .as_ref()
            .map(|cache| cache.design_issues.clone())
            .unwrap_or_default();
        let row_issues = self
            .export_preflight_cache
            .as_ref()
            .map(|cache| cache.row_issues.clone())
            .unwrap_or_default();
        let mut kind = self.export_kind;
        let mut start = self.export_start;
        let mut end = self.export_end;
        let mut copies = self.export_copies;
        let mut preview_entry = self.export_preview_entry;
        let mut skip_invalid = self.skip_invalid_rows;
        let mut run_export = false;
        let mut close_window = false;

        centered_window(context, "Review production export")
            .id(egui::Id::new("production-export-review"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(760.0, 640.0))
            .min_size(vec2(620.0, 500.0))
            .max_height((context.content_rect().height() - 48.0).max(300.0))
            .vscroll(true)
            .show(context, |ui| {
                ui.label(RichText::new("Review physical size, artwork boundaries, resolution, and personalization before saving.").color(MUTED));
                ui.horizontal(|ui| {
                    ui.label("Output");
                    egui::ComboBox::from_id_salt("export-kind")
                        .selected_text(export_kind_label(kind))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut kind, ExportKind::Png, "Transparent PNG");
                            ui.selectable_value(&mut kind, ExportKind::PdfSheet, "A4 print sheet PDF");
                            if series.is_some() { ui.selectable_value(&mut kind, ExportKind::PdfSeries, "Personalized series PDF"); }
                            ui.selectable_value(&mut kind, ExportKind::Svg, "SVG");
                        });
                });
                ui.separator();
                ui.columns(2, |columns| {
                    let preview_design = series.as_ref().filter(|_| kind == ExportKind::PdfSeries)
                        .and_then(|data| data.rows.get(preview_entry.saturating_sub(1)))
                        .map(|values| design.personalized(values))
                        .unwrap_or_else(|| design.clone());
                    columns[0].label(RichText::new("PREVIEW").size(10.0).strong().color(MUTED));
                    let width = columns[0].available_width().min(280.0);
                    let (rect, _) = columns[0].allocate_exact_size(vec2(width, width), Sense::hover());
                    paint_preview(columns[0].painter(), rect, &preview_design, &textures);
                    if kind == ExportKind::PdfSeries && let Some(data) = &series {
                        columns[0].horizontal(|ui| {
                            ui.label("Preview CSV entry");
                            ui.add(egui::DragValue::new(&mut preview_entry).range(1..=data.rows.len()));
                        });
                        if let Some(row) = data.rows.get(preview_entry.saturating_sub(1)) {
                            for (key, value) in row.iter().take(5) {
                                columns[0].label(RichText::new(format!("{key}: {}", truncate(value, 32))).size(11.0).color(MUTED));
                            }
                        }
                    }

                    let pixels = export_pixel_size(&design);
                    columns[1].label(RichText::new("PRODUCTION").size(10.0).strong().color(MUTED));
                    columns[1].label(format!("Trim size: {} mm diameter", design.diameter_mm));
                    columns[1].label(format!("Artwork including bleed: {:.1} mm diameter", design.artwork_diameter_mm()));
                    columns[1].label(format!("PNG basis: {pixels} × {pixels} px · 300 DPI"));
                    columns[1].label("PDF sheet: A4 · 600 DPI raster layers");
                    columns[1].add_space(8.0);

                    if kind == ExportKind::PdfSeries && let Some(data) = &series {
                        columns[1].label(RichText::new("CSV ROWS").size(10.0).strong().color(MUTED));
                        columns[1].horizontal(|ui| {
                            ui.label("From entry"); ui.add(egui::DragValue::new(&mut start).range(1..=data.rows.len()));
                            ui.label("To"); ui.add(egui::DragValue::new(&mut end).range(1..=data.rows.len()));
                        });
                        if start > end { end = start; }
                        columns[1].horizontal(|ui| {
                            ui.label("Copies per entry"); ui.add(egui::DragValue::new(&mut copies).range(1..=999));
                        });
                        let selected_count = end.saturating_sub(start).saturating_add(1);
                        let chosen_issues = row_issues.iter().filter(|row| row.row_number > start && row.row_number <= end + 1).collect::<Vec<_>>();
                        let invalid = chosen_issues.iter().filter(|row| row.issues.iter().any(|i| i.severity == IssueSeverity::Error)).collect::<Vec<_>>();
                        let export_count = selected_count.saturating_mul(copies);
                        let valid_count = selected_count.saturating_sub(invalid.len());
                        let actual_count = if skip_invalid { valid_count.saturating_mul(copies) } else { export_count };
                        columns[1].label(format!("{selected_count} entries · {copies} copies each · {actual_count} buttons to export"));
                        if skip_invalid && !invalid.is_empty() { columns[1].label(RichText::new(format!("{} invalid entries will be reported and skipped", invalid.len())).color(Color32::from_rgb(171, 105, 32))); }
                        if !invalid.is_empty() {
                            columns[1].checkbox(&mut skip_invalid, "Skip invalid rows and report them");
                            for row in invalid.iter().take(8) {
                                let details = row.issues.iter().filter(|i| i.severity == IssueSeverity::Error).map(|i| i.message.as_str()).collect::<Vec<_>>().join("; ");
                                columns[1].colored_label(Color32::from_rgb(178, 63, 52), format!("CSV row {}: {}", row.row_number, truncate(&details, 90)));
                            }
                            if invalid.len() > 8 { columns[1].label(format!("… and {} more invalid rows", invalid.len() - 8)); }
                        } else { columns[1].label(RichText::new("All selected CSV rows passed preflight.").color(MINT)); }
                        if export_count > 10_000 { columns[1].colored_label(Color32::from_rgb(178, 63, 52), "Limit this batch to 10,000 buttons."); }
                    }
                });

                if matches!(kind, ExportKind::PdfSheet | ExportKind::PdfSeries) {
                    let count = if kind == ExportKind::PdfSeries {
                        let invalid = row_issues.iter().filter(|row| row.row_number > start && row.row_number <= end + 1 && row.issues.iter().any(|issue| issue.severity == IssueSeverity::Error)).count();
                        Some(end.saturating_sub(start).saturating_add(1).saturating_sub(if skip_invalid { invalid } else { 0 }).saturating_mul(copies))
                    } else { None };
                    ui.collapsing("A4 sheet placement", |ui| { production::paint_sheet_preview(ui, &design, count); });
                }
                ui.separator();
                ui.label(RichText::new("PREFLIGHT").size(10.0).strong().color(MUTED));
                let all_issues = if kind == ExportKind::PdfSeries {
                    let mut all = issues.clone();
                    for row in row_issues.iter().filter(|row| row.row_number > start && row.row_number <= end + 1) {
                        all.extend(row.issues.iter().cloned());
                    }
                    all
                } else { issues.clone() };
                if all_issues.is_empty() { ui.label(RichText::new("No production issues found.").color(MINT)); }
                else {
                    egui::ScrollArea::vertical().max_height(112.0).show(ui, |ui| {
                        for issue in all_issues.iter().take(14) { show_preflight_issue(ui, issue); }
                        if all_issues.len() > 14 { ui.label(format!("… and {} more findings", all_issues.len() - 14)); }
                    });
                }
                if kind == ExportKind::Svg && !svg::fallback_reasons(&design).is_empty() {
                    ui.colored_label(Color32::from_rgb(171, 105, 32), "SVG will embed a 2400 px PNG to preserve background effects, curved text, QR codes, or other unsupported details. The artwork will not be editable as separate objects.");
                }
                if kind == ExportKind::Svg { ui.label(RichText::new("SVG fonts are not embedded; another viewer may substitute a font.").size(11.0).color(MUTED)); }

                let base_errors = issues.iter().any(|issue| issue.severity == IssueSeverity::Error);
                let selected_has_invalid = row_issues.iter().any(|row| row.row_number > start && row.row_number <= end + 1 && row.issues.iter().any(|issue| issue.severity == IssueSeverity::Error));
                let series_valid = kind != ExportKind::PdfSeries || (series.is_some() && (!selected_has_invalid || skip_invalid));
                let range_valid = series.as_ref().is_none_or(|data| start >= 1 && end >= start && end <= data.rows.len());
                let too_many = kind == ExportKind::PdfSeries && end.saturating_sub(start).saturating_add(1).saturating_mul(copies) > 10_000;
                ui.horizontal(|ui| {
                    if ui.add_enabled(!base_errors && series_valid && range_valid && !too_many, Button::new(RichText::new("Export…").color(Color32::WHITE)).fill(ACCENT)).clicked() { run_export = true; }
                    if ui.button("Close").clicked() { close_window = true; }
                });
            });

        if close_window {
            open = false;
        }
        self.export_review_open = open;
        self.export_kind = kind;
        self.export_start = start;
        self.export_end = end;
        self.export_copies = copies;
        self.export_preview_entry = preview_entry;
        self.skip_invalid_rows = skip_invalid;
        if run_export && self.perform_export(kind, start, end, copies, skip_invalid) {
            self.export_review_open = false;
        }
    }

    fn perform_export(
        &mut self,
        kind: ExportKind,
        start: usize,
        end: usize,
        copies: usize,
        skip_invalid: bool,
    ) -> bool {
        let series_rows = if kind == ExportKind::PdfSeries {
            let Some(series) = &self.series_data else {
                self.set_status("Import a CSV before exporting a series", true);
                return false;
            };
            let chosen = match production::select_rows(&series.rows, start, end, 1) {
                Ok(rows) => rows,
                Err(error) => {
                    self.set_status(error, true);
                    return false;
                }
            };
            let reports = production::preflight_series(&self.design, &chosen, start + 1);
            let invalid = reports
                .iter()
                .filter(|row| {
                    row.issues
                        .iter()
                        .any(|i| i.severity == IssueSeverity::Error)
                })
                .map(|row| row.row_number)
                .collect::<Vec<_>>();
            if !invalid.is_empty() && !skip_invalid {
                self.set_status(
                    format!(
                        "Fix or skip invalid CSV rows: {}",
                        format_row_numbers(&invalid)
                    ),
                    true,
                );
                return false;
            }
            let invalid_data_indices = invalid
                .iter()
                .map(|row| row - start - 1)
                .collect::<std::collections::HashSet<_>>();
            let valid_rows = chosen
                .into_iter()
                .enumerate()
                .filter_map(|(index, row)| (!invalid_data_indices.contains(&index)).then_some(row))
                .collect::<Vec<_>>();
            if valid_rows.is_empty() {
                self.set_status("No valid CSV rows remain in this range", true);
                return false;
            }
            if self.design_issues_have_errors() {
                self.set_status(
                    "Resolve design-wide preflight errors before exporting",
                    true,
                );
                return false;
            }
            let repeated = match production::select_rows(&valid_rows, 1, valid_rows.len(), copies) {
                Ok(rows) => rows,
                Err(error) => {
                    self.set_status(error, true);
                    return false;
                }
            };
            Some((repeated, invalid))
        } else {
            if let Some(issue) = production::preflight_design(&self.design)
                .into_iter()
                .find(|issue| issue.severity == IssueSeverity::Error)
            {
                self.set_status(issue.message, true);
                return false;
            }
            None
        };

        let (filter, extension, filename) = match kind {
            ExportKind::Png => (
                "PNG image",
                "png",
                format!("button-{}mm.png", self.design.diameter_mm),
            ),
            ExportKind::PdfSheet => (
                "PDF document",
                "pdf",
                format!("button-sheet-{}mm.pdf", self.design.diameter_mm),
            ),
            ExportKind::PdfSeries => (
                "PDF document",
                "pdf",
                format!("button-series-{}mm.pdf", self.design.diameter_mm),
            ),
            ExportKind::Svg => (
                "SVG artwork",
                "svg",
                format!("button-{}mm.svg", self.design.diameter_mm),
            ),
        };
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter(filter, &[extension])
            .set_file_name(&filename)
            .save_file()
        else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        let result = match kind {
            ExportKind::Png => export_png(&self.design, &path)
                .map(|pixels| (format!("Exported {pixels} × {pixels} px PNG"), Vec::new())),
            ExportKind::PdfSheet => export_pdf_sheet(&self.design, &path)
                .map(|count| (format!("Exported {count} buttons to A4 PDF"), Vec::new())),
            ExportKind::PdfSeries => {
                let (rows, skipped) = series_rows.expect("series export prepared");
                export_pdf_series(&self.design, &rows, &path).map(|summary| {
                    let skipped_text = if skipped.is_empty() {
                        String::new()
                    } else {
                        format!(" · skipped CSV rows {}", format_row_numbers(&skipped))
                    };
                    (
                        format!(
                            "Exported {} personalized buttons across {} pages{}",
                            summary.buttons, summary.pages, skipped_text
                        ),
                        Vec::new(),
                    )
                })
            }
            ExportKind::Svg => svg::export_svg(&self.design).and_then(|output| {
                fs::write(&path, output.svg)
                    .map_err(|error| format!("Could not save SVG: {error}"))
                    .map(|()| ("SVG exported".to_owned(), output.warnings))
            }),
        };
        match result {
            Ok((message, warnings)) => {
                let message = if warnings.is_empty() {
                    message
                } else {
                    format!("{message} · {} export warning(s)", warnings.len())
                };
                self.set_status(message, false);
                true
            }
            Err(error) => {
                self.set_status(error, true);
                false
            }
        }
    }

    fn design_issues_have_errors(&self) -> bool {
        production::preflight_design(&self.design)
            .iter()
            .any(|issue| issue.severity == IssueSeverity::Error)
    }

    fn library_window(&mut self, context: &egui::Context) {
        if !self.library_open {
            return;
        }
        let mut open = self.library_open;
        let mut action = None;
        let mut template_name = self.library_template_name.clone();
        let builtin = templates::builtin_templates();
        centered_window(context, "Templates and styles")
            .id(egui::Id::new("design-library"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(580.0, 520.0))
            .max_height((context.content_rect().height() - 48.0).max(300.0))
            .vscroll(true)
            .show(context, |ui| {
                ui.label(section_label("START FROM A LAYOUT"));
                ui.horizontal_top(|ui| {
                    for (index, template) in builtin.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(130.0);
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::splat(130.0), Sense::click());
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Use {}", template.name),
                                )
                            });
                            paint_preview(
                                ui.painter(),
                                rect,
                                &template.design,
                                &TextureMap::default(),
                            );
                            if response.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    7.0,
                                    Stroke::new(2.0, ACCENT),
                                    StrokeKind::Inside,
                                );
                            }
                            if response
                                .on_hover_text("Replace the current design (you can undo this)")
                                .clicked()
                            {
                                action = Some(LibraryAction::ApplyBuiltin(index));
                            }
                            ui.label(RichText::new(&template.name).strong());
                            ui.label(RichText::new(&template.description).size(11.0).color(MUTED));
                        });
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                ui.label(section_label("SAVE AND REUSE YOUR OWN"));
                egui::Grid::new("library-files")
                    .num_columns(4)
                    .spacing(vec2(12.0, 8.0))
                    .show(ui, |ui| {
                        let has_selection = self.selected.is_some();
                        for (name, hint, save, load, can_save) in [
                            (
                                "Template",
                                "The whole design",
                                LibraryAction::SaveTemplate,
                                LibraryAction::LoadTemplate,
                                true,
                            ),
                            (
                                "Palette",
                                "The colors of this design, as swatches",
                                LibraryAction::SavePalette,
                                LibraryAction::LoadPalette,
                                true,
                            ),
                            (
                                "Style",
                                "Color, font, and outline of the selected object",
                                LibraryAction::SaveStyle,
                                LibraryAction::LoadStyle,
                                has_selection,
                            ),
                        ] {
                            ui.label(RichText::new(name).strong());
                            ui.label(RichText::new(hint).color(MUTED));
                            if ui.add_enabled(can_save, Button::new("Save…")).clicked() {
                                action = Some(save);
                            }
                            let enabled = name != "Style" || has_selection;
                            if ui.add_enabled(enabled, Button::new("Open…")).clicked() {
                                action = Some(load);
                            }
                            ui.end_row();
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label("Name for the template");
                    ui.add(
                        egui::TextEdit::singleline(&mut template_name)
                            .margin(FIELD_MARGIN)
                            .desired_width(240.0),
                    );
                });
                if let Some(palette) = &self.saved_palette {
                    ui.label(
                        RichText::new(format!(
                            "Active palette: {} ({} colors)",
                            palette.name,
                            palette.colors.len()
                        ))
                        .color(MINT),
                    );
                }
            });
        self.library_open = open;
        self.library_template_name = template_name.clone();
        if let Some(action) = action {
            match action {
                LibraryAction::ApplyBuiltin(index) => {
                    if let Some(template) = builtin.get(index) {
                        self.queue_design_update(context, template.design.clone());
                        self.library_open = false;
                    }
                }
                LibraryAction::SaveTemplate => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Button Designer template", &["buttontemplate", "json"])
                        .set_file_name(format!("{}.buttontemplate", safe_file_stem(&template_name)))
                        .save_file()
                    {
                        let template = DesignTemplate {
                            name: template_name.clone(),
                            description: "User-saved Button Designer layout".into(),
                            design: self.design.clone(),
                        };
                        match templates::save_template(&path, &template) {
                            Ok(()) => self.set_status("Template saved", false),
                            Err(error) => self.set_status(error, true),
                        }
                    }
                }
                LibraryAction::LoadTemplate => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Button Designer template", &["buttontemplate", "json"])
                        .pick_file()
                    {
                        match templates::load_template(&path) {
                            Ok(template) => self.queue_design_update(context, template.design),
                            Err(error) => self.set_status(error, true),
                        }
                    }
                }
                LibraryAction::SavePalette => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Palette", &["buttonpalette", "json"])
                        .set_file_name("my-palette.buttonpalette")
                        .save_file()
                    {
                        let palette = SavedPalette {
                            name: path
                                .file_stem()
                                .and_then(|x| x.to_str())
                                .unwrap_or("My palette")
                                .to_owned(),
                            colors: design_palette(&self.design),
                        };
                        match templates::save_palette(&path, &palette) {
                            Ok(()) => self.set_status("Palette saved", false),
                            Err(error) => self.set_status(error, true),
                        }
                    }
                }
                LibraryAction::LoadPalette => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Palette", &["buttonpalette", "json"])
                        .pick_file()
                    {
                        match templates::load_palette(&path) {
                            Ok(palette) => {
                                self.saved_palette = Some(palette);
                                self.set_status("Palette loaded and ready to apply", false)
                            }
                            Err(error) => self.set_status(error, true),
                        }
                    }
                }
                LibraryAction::SaveStyle => {
                    if let Some(style) = self.selected_style() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Object style", &["buttonstyle", "json"])
                            .set_file_name("my-style.buttonstyle")
                            .save_file()
                        {
                            match templates::save_style(&path, &style) {
                                Ok(()) => self.set_status("Style saved", false),
                                Err(error) => self.set_status(error, true),
                            }
                        }
                    } else {
                        self.set_status("Select an object to save its style", true)
                    }
                }
                LibraryAction::LoadStyle => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Object style", &["buttonstyle", "json"])
                        .pick_file()
                    {
                        match templates::load_style(&path) {
                            Ok(style) => self.queue_style_update(context, style),
                            Err(error) => self.set_status(error, true),
                        }
                    }
                }
            }
        }
    }

    fn selected_style(&self) -> Option<SavedStyle> {
        let element = self.selected.and_then(|id| self.design.element(id))?;
        let (font, font_size) = match &element.kind {
            ElementKind::Text {
                font, font_size, ..
            } => (Some(font.clone()), Some(*font_size)),
            _ => (None, None),
        };
        Some(SavedStyle {
            name: element.name(),
            color: element.color,
            font,
            font_size,
            opacity: element.opacity,
            appearance: element.appearance.clone(),
        })
    }

    fn queue_design_update(&mut self, context: &egui::Context, design: Design) {
        self.pending_library_update = Some(PendingLibraryUpdate::Design(design));
        context.request_repaint();
    }

    fn queue_style_update(&mut self, context: &egui::Context, style: SavedStyle) {
        self.pending_library_update = Some(PendingLibraryUpdate::Style(
            style,
            self.selected_ids.clone(),
        ));
        context.request_discard("activate saved style font");
        context.request_repaint();
    }

    fn help_window(&mut self, context: &egui::Context) {
        if !self.help_open {
            return;
        }
        let mut open = self.help_open;
        centered_window(context, "Shortcuts and tips")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                let command = |key: &str| keys(true, false, key);
                let shifted = |key: &str| keys(true, true, key);
                let left = [
                    (
                        "VIEW",
                        vec![
                            (format!("{}  {}", command("+"), command("−")), "Zoom in, zoom out"),
                            (command("scroll"), "Zoom at the pointer, or pinch"),
                            (command("0"), "Show the whole button"),
                            (command("2"), "Zoom to the selection"),
                            ("Scroll".into(), "Move the view"),
                            ("Space + drag".into(), "Move the view"),
                        ],
                    ),
                    (
                        "TOOLS",
                        vec![
                            ("V  H".into(), "Select, pan"),
                            ("T  S  Q".into(), "Text, shapes, QR code"),
                            ("I  B".into(), "Add image, edit backdrop"),
                            ("Esc".into(), "Cancel, or deselect"),
                        ],
                    ),
                    (
                        "WHILE DRAGGING",
                        vec![
                            ("Shift".into(), "Straight move, fixed proportions, 15° turns"),
                            ("Alt/Option".into(), "No snapping, resize from the center"),
                        ],
                    ),
                ];
                let right = [
                    (
                        "EDIT",
                        vec![
                            (format!("{}  {}", command("Z"), shifted("Z")), "Undo, redo"),
                            (
                                format!("{}  {}  {}", command("X"), command("C"), command("V")),
                                "Cut, copy, paste",
                            ),
                            (shifted("V"), "Paste style"),
                            (command("D"), "Duplicate"),
                            ("Del".into(), "Delete"),
                            (command("A"), "Select all"),
                            ("Double-click".into(), "Edit text"),
                        ],
                    ),
                    (
                        "ARRANGE",
                        vec![
                            ("Arrows".into(), "Move by 0.5 mm, with Shift 2.5 mm"),
                            (format!("{}  {}", command("G"), shifted("G")), "Group, ungroup"),
                            (format!("{}  {}", command("]"), command("[")), "Forward, backward"),
                            (format!("{}  {}", shifted("]"), shifted("[")), "To front, to back"),
                        ],
                    ),
                    (
                        "FILE",
                        vec![
                            (format!("{}  {}", command("O"), command("S")), "Open, save"),
                            (shifted("S"), "Save as"),
                            (command("E"), "Export"),
                        ],
                    ),
                ];
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 28.0;
                    for (index, column) in [left, right].into_iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(390.0);
                            for (title, shortcuts) in column {
                                ui.add_space(4.0);
                                ui.label(section_label(title));
                                egui::Grid::new(("shortcuts", index, title))
                                    .num_columns(2)
                                    .min_col_width(118.0)
                                    .spacing(vec2(12.0, 4.0))
                                    .show(ui, |ui| {
                                        for (shortcut, action) in shortcuts {
                                            ui.label(RichText::new(shortcut).strong());
                                            ui.label(action);
                                            ui.end_row();
                                        }
                                    });
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Drop image files or a .buttonstudio project anywhere on the window to add or open them.")
                        .color(MUTED),
                );
            });
        self.help_open = open;
    }

    fn clear_confirmation(&mut self, context: &egui::Context) {
        if !self.confirm_clear {
            return;
        }
        let mut open = true;
        let mut clear = false;
        let mut cancel = false;
        centered_window(context, "Clear artwork?")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                ui.label("Remove all objects from this design? You can undo this change.");
                ui.horizontal(|ui| {
                    clear = ui.button("Clear artwork").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if clear {
            self.clear_canvas();
        }
        self.confirm_clear = open && !clear && !cancel;
    }

    fn clear_canvas(&mut self) {
        if self.design.elements.is_empty() {
            return;
        }
        self.history.record(self.design.clone());
        self.design.elements.clear();
        self.selected = None;
        self.set_status("Canvas cleared · Undo is available", false);
    }

    fn duplicate_selected(&mut self) {
        if self.selected.is_none() {
            return;
        }
        self.history.record(self.design.clone());
        let new_ids = crate::editor::duplicate_selection(&mut self.design, &self.selected_ids);
        if let Some(new_id) = new_ids.last().copied() {
            self.selected = Some(new_id);
            self.selected_ids = new_ids;
            self.set_status("Layer duplicated", false);
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected else {
            return;
        };
        self.history.record(self.design.clone());
        crate::editor::delete_selection(&mut self.design, &self.selected_ids);
        if self.design.element(id).is_none() {
            // Selecting a neighbor instead would let a second Delete remove it too.
            self.select_none();
            self.set_status("Deleted · Undo brings it back", false);
        }
    }

    fn move_selected(&mut self, toward_front: bool) {
        let Some(id) = self.selected else {
            return;
        };
        let previous = self.design.clone();
        if self.design.move_layer(id, toward_front) {
            self.history.record(previous);
            self.set_status("Layer order updated", false);
        }
    }

    fn move_selected_to_edge(&mut self, toward_front: bool) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(index) = self
            .design
            .elements
            .iter()
            .position(|element| element.id == id)
        else {
            return;
        };
        let edge = if toward_front {
            self.design.elements.len().saturating_sub(1)
        } else {
            0
        };
        if index == edge {
            return;
        }
        let previous = self.design.clone();
        let element = self.design.elements.remove(index);
        let insert_at = if toward_front {
            self.design.elements.len()
        } else {
            0
        };
        self.design.elements.insert(insert_at, element);
        self.history.record(previous);
        self.set_status(
            if toward_front {
                "Layer brought to front"
            } else {
                "Layer sent to back"
            },
            false,
        );
    }

    fn toggle_group(&mut self, ungroup: bool) {
        if self.selected_ids.len() < 2 {
            return;
        }
        let previous = self.design.clone();
        if ungroup {
            crate::editor::ungroup(&mut self.design, &self.selected_ids);
        } else {
            crate::editor::group(&mut self.design, &self.selected_ids);
        }
        self.history.record(previous);
        self.set_status(
            if ungroup {
                "Objects ungrouped"
            } else {
                "Objects grouped"
            },
            false,
        );
    }

    fn bulk_transform(&mut self, rotate: bool, positive: bool) {
        let previous = self.design.clone();
        let changed = if rotate {
            crate::editor::rotate_selection(
                &mut self.design,
                &self.selected_ids,
                if positive { 15.0 } else { -15.0 },
            )
        } else {
            crate::editor::scale_selection(
                &mut self.design,
                &self.selected_ids,
                if positive { 1.1 } else { 0.9 },
            )
        };
        if changed {
            self.history.record(previous);
        }
    }

    fn copy_selected(&mut self) {
        self.clipboard = crate::editor::selection_ids(&self.design, &self.selected_ids)
            .into_iter()
            .filter_map(|id| self.design.element(id).cloned())
            .collect();
        self.clipboard_text = self
            .clipboard
            .iter()
            .map(Element::name)
            .collect::<Vec<_>>()
            .join("\n");
        if self.clipboard_text.is_empty() {
            self.clipboard_text = "Button Designer objects".to_owned();
        }
        self.clipboard_assets.clear();
        for element in &self.clipboard {
            if let ElementKind::Image { asset_id, .. } = &element.kind
                && let Some(asset) = self.design.assets.get(asset_id)
            {
                self.clipboard_assets
                    .insert(asset_id.clone(), asset.clone());
            }
        }
    }

    /// Copies the selection and announces it on the system clipboard. Without text
    /// there, the platform would not report the matching paste shortcut at all.
    fn copy_to_clipboard(&mut self, context: &egui::Context) {
        if self.selected_ids.is_empty() {
            return;
        }
        self.copy_selected();
        context.copy_text(self.clipboard_text.clone());
        self.set_status("Copied", false);
    }

    /// Pastes copied objects, or text from another application as a new text object.
    fn paste_text(&mut self, context: &egui::Context, text: &str) {
        let normalized = self.clipboard_text.replace("\r\n", "\n");
        if !self.clipboard.is_empty() && text == normalized {
            self.paste_clipboard(context);
        } else {
            self.add_text_layer(text, None);
        }
    }

    fn paste_clipboard(&mut self, context: &egui::Context) {
        if self.clipboard.is_empty() {
            return;
        }
        let previous = self.design.clone();
        let ids = crate::editor::paste_elements(
            &mut self.design,
            &self.clipboard,
            &self.clipboard_assets,
        );
        self.history.record(previous);
        self.selected = ids.last().copied();
        self.selected_ids = ids;
        self.reload_textures(context);
        self.set_status("Pasted objects", false);
    }

    fn paste_style(&mut self) {
        let Some(source) = self.clipboard.first() else {
            return;
        };
        let previous = self.design.clone();
        let targets = crate::editor::selection_ids(&self.design, &self.selected_ids);
        let mut changed = false;
        for target_id in targets {
            if let Some(target) = self
                .design
                .element_mut(target_id)
                .filter(|target| !target.locked)
            {
                target.color = source.color;
                target.opacity = source.opacity;
                target.appearance = source.appearance.clone();
                changed = true;
            }
        }
        if changed {
            self.history.record(previous);
        }
    }

    fn select_hit(&mut self, hit: Option<u64>, additive: bool) {
        let members = hit
            .map(|id| crate::editor::selection_ids(&self.design, &[id]))
            .unwrap_or_default();
        if additive {
            if !members.is_empty() && members.iter().all(|id| self.selected_ids.contains(id)) {
                self.selected_ids.retain(|id| !members.contains(id));
            } else {
                for id in members {
                    if !self.selected_ids.contains(&id) {
                        self.selected_ids.push(id);
                    }
                }
            }
            self.selected = self.selected_ids.last().copied();
        } else {
            self.selected = hit;
            self.selected_ids = members;
        }
    }

    fn sync_selection_ids(&mut self) {
        self.selected_ids
            .retain(|id| self.design.element(*id).is_some());
        match self.selected {
            Some(id) if !self.selected_ids.contains(&id) => {
                self.selected_ids = crate::editor::selection_ids(&self.design, &[id])
            }
            None => self.selected_ids.clear(),
            _ => {}
        }
    }

    /// Records an edit made with a property control. Dragging a slider or typing
    /// changes the design on every frame; a run of those is one undo step.
    fn record_edit(&mut self, previous: Design) {
        if self.edit_burst.is_none() {
            self.history.record(previous);
        }
        self.edit_burst = Some(self.frame_time);
    }

    fn end_edit_burst(&mut self, context: &egui::Context) {
        let (time, pressed, held) = context.input(|input| {
            (
                input.time,
                input.pointer.any_pressed(),
                input.pointer.any_down(),
            )
        });
        self.frame_time = time;
        if pressed || (!held && self.edit_burst.is_some_and(|last| time - last > 0.8)) {
            self.edit_burst = None;
        }
    }

    fn undo(&mut self) {
        self.edit_burst = None;
        if self.history.undo(&mut self.design) {
            self.selected = self
                .selected
                .filter(|id| self.design.element(*id).is_some());
            self.set_status("Undid last change", false);
        }
    }

    fn redo(&mut self) {
        self.edit_burst = None;
        if self.history.redo(&mut self.design) {
            self.selected = self
                .selected
                .filter(|id| self.design.element(*id).is_some());
            self.set_status("Redid change", false);
        }
    }

    fn set_status(&mut self, message: impl Into<String>, is_error: bool) {
        self.status = message.into();
        self.status_is_error = is_error;
    }
}

impl eframe::App for ButtonStudio {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_logic(context);
    }

    fn on_exit(&mut self) {
        self.close_backups();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }
}

impl ButtonStudio {
    /// Runs one complete editor frame. Separate from `eframe::App::ui` so tests
    /// can drive the whole window without a native frame.
    fn frame_ui(&mut self, ui: &mut Ui) {
        self.open_external_project(ui.ctx());
        self.apply_pending_updates(ui.ctx());
        self.import_dropped_files(ui.ctx());
        self.sync_selection_ids();
        self.end_edit_burst(ui.ctx());
        self.handle_shortcuts(ui.ctx());
        if self.selected.is_some() && self.tool == Tool::Background {
            self.tool = Tool::Select;
        }
        if self
            .design
            .assets
            .keys()
            .any(|id| !self.textures.contains_key(id))
            || self
                .textures
                .keys()
                .any(|id| !self.design.assets.contains_key(id))
        {
            self.reload_textures(ui.ctx());
        }
        self.menu_bar(ui);
        self.arrange_bar(ui);
        self.status_bar(ui);
        self.tool_rail(ui);
        self.right_panel(ui);
        self.canvas(ui);
        self.font_browser(ui.ctx());
        self.library_window(ui.ctx());
        self.export_review_window(ui.ctx());
        self.help_window(ui.ctx());
        self.clear_confirmation(ui.ctx());
        // Before the restore window, so that one press of Return cannot answer both.
        self.unsaved_changes_prompt(ui.ctx());
        self.restore_window(ui.ctx());
        self.publish_to_document();
    }
}

/// An icon-only button. The tooltip doubles as its accessible name.
fn icon_button(ui: &mut Ui, icon_name: &str, tooltip: &str, enabled: bool) -> egui::Response {
    icon_button_labeled(ui, icon_name, tooltip, tooltip, enabled)
}

/// A dialog that opens in the middle of the window and can still be moved.
fn centered_window<'a>(context: &egui::Context, title: &'a str) -> egui::Window<'a> {
    egui::Window::new(title)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(context.content_rect().center())
}

fn icon_button_labeled(
    ui: &mut Ui,
    icon_name: &str,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    let button = Button::new(RichText::new(icon(icon_name)).size(17.0))
        .frame_when_inactive(false)
        .min_size(vec2(30.0, 30.0));
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.spacing_mut().button_padding = vec2(6.0, 4.0);
            ui.add(button)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response
        .on_hover_text(tooltip)
        .on_disabled_hover_text(tooltip)
}

fn top_icon_button(ui: &mut Ui, icon_name: &str, label: &str, tooltip: &str) -> egui::Response {
    ui.add(
        Button::new(RichText::new(icon_text(icon_name, label)).color(Color32::from_gray(232)))
            .fill(Color32::TRANSPARENT)
            .frame_when_inactive(false)
            .min_size(vec2(0.0, 30.0)),
    )
    .on_hover_text(tooltip)
}

/// A menu entry with its shortcut on the right.
fn menu_item(ui: &mut Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    let button = Button::new(label).shortcut_text(RichText::new(shortcut).color(MUTED));
    ui.add_enabled(enabled, button).clicked()
}

/// Writes a shortcut the way the platform does: "⇧⌘G" or "Ctrl+Shift+G".
fn keys(command: bool, shift: bool, key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!(
            "{}{}{key}",
            // The interface fonts have no ⇧, so both signs come from the icon font.
            if shift {
                icon("arrow-big-up")
            } else {
                String::new()
            },
            if command {
                icon("command")
            } else {
                String::new()
            }
        )
    } else {
        format!(
            "{}{}{key}",
            if command { "Ctrl+" } else { "" },
            if shift { "Shift+" } else { "" }
        )
    }
}

fn export_kind_label(kind: ExportKind) -> &'static str {
    match kind {
        ExportKind::Png => "Transparent PNG",
        ExportKind::PdfSheet => "A4 print sheet PDF",
        ExportKind::PdfSeries => "Personalized series PDF",
        ExportKind::Svg => "SVG",
    }
}

fn series_signature(series: &SeriesData) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    series.source_name.hash(&mut hasher);
    series.columns.hash(&mut hasher);
    series.rows.len().hash(&mut hasher);
    for row in &series.rows {
        for column in &series.columns {
            column.hash(&mut hasher);
            row.get(column).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn show_preflight_issue(ui: &mut Ui, issue: &PreflightIssue) {
    let color = match issue.severity {
        IssueSeverity::Error => Color32::from_rgb(178, 63, 52),
        IssueSeverity::Warning => Color32::from_rgb(171, 105, 32),
    };
    ui.colored_label(
        color,
        format!("{} · {}", issue.code.replace('_', " "), issue.message),
    );
}

fn format_row_numbers(rows: &[usize]) -> String {
    let list = rows
        .iter()
        .take(12)
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if rows.len() > 12 {
        format!("{list}, … (+{} more)", rows.len() - 12)
    } else {
        list
    }
}

fn safe_file_stem(name: &str) -> String {
    let mut stem = name
        .chars()
        .filter_map(|ch| {
            if ch.is_ascii_alphanumeric() {
                Some(ch)
            } else if ch == ' ' || ch == '-' || ch == '_' {
                Some('-')
            } else {
                None
            }
        })
        .take(64)
        .collect::<String>();
    while stem.contains("--") {
        stem = stem.replace("--", "-");
    }
    let stem = stem.trim_matches('-');
    if stem.is_empty() {
        "button-template".into()
    } else {
        stem.into()
    }
}

fn design_palette(design: &Design) -> Vec<DesignColor> {
    let mut colors = vec![design.background];
    for element in &design.elements {
        for color in [
            Some(element.color),
            element.appearance.fill,
            element.appearance.outline,
        ]
        .into_iter()
        .flatten()
        {
            if !colors.contains(&color) {
                colors.push(color);
            }
            if colors.len() >= 32 {
                return colors;
            }
        }
    }
    colors
}

fn section_label(text: &str) -> RichText {
    RichText::new(text).size(10.0).strong().color(MUTED)
}

fn font_picker_button(ui: &mut Ui, current: &TextFont, available: &[AvailableFont]) -> bool {
    let current_label = available
        .iter()
        .find(|candidate| candidate.spec == *current)
        .map(|candidate| candidate.label.as_str())
        .unwrap_or(current.family.as_str());
    ui.add(Button::new(icon_text("search", &truncate(current_label, 20))).truncate())
        .on_hover_text(format!("{current_label} · click to browse fonts"))
        .clicked()
}

fn matching_fonts<'a>(available: &'a [AvailableFont], search: &str) -> Vec<&'a AvailableFont> {
    let query = search.trim().to_lowercase();
    available
        .iter()
        .filter(|font| query.is_empty() || font.label.to_lowercase().contains(&query))
        .collect()
}

fn matching_font_families(available: &[AvailableFont], search: &str) -> Vec<String> {
    let query = search.trim().to_lowercase();
    let mut families = available
        .iter()
        .filter(|font| query.is_empty() || font.label.to_lowercase().contains(&query))
        .map(|font| font.spec.family.clone())
        .collect::<Vec<_>>();
    families.sort_by_key(|family| family.to_lowercase());
    families.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
    families
}

fn font_weights_for_family(
    available: &[AvailableFont],
    family: &str,
    slant: FontSlant,
) -> Vec<FontWeight> {
    let mut weights = available
        .iter()
        .filter(|font| font.spec.family.eq_ignore_ascii_case(family) && font.slant == slant)
        .map(|font| font.weight)
        .collect::<Vec<_>>();
    weights.sort();
    weights.dedup();
    weights
}

fn font_slants_for_family(
    available: &[AvailableFont],
    family: &str,
    weight: FontWeight,
) -> Vec<FontSlant> {
    let mut slants = available
        .iter()
        .filter(|font| font.spec.family.eq_ignore_ascii_case(family) && font.weight == weight)
        .map(|font| font.slant)
        .collect::<Vec<_>>();
    slants.sort();
    slants.dedup();
    slants
}

fn preferred_slant(options: &[FontSlant]) -> FontSlant {
    if options.contains(&FontSlant::Normal) {
        FontSlant::Normal
    } else {
        options.first().copied().unwrap_or(FontSlant::Normal)
    }
}

fn font_variant<'a>(
    available: &'a [AvailableFont],
    family: &str,
    weight: FontWeight,
    slant: FontSlant,
) -> Option<&'a AvailableFont> {
    available.iter().find(|font| {
        font.spec.family.eq_ignore_ascii_case(family)
            && font.weight == weight
            && font.slant == slant
    })
}

fn preferred_font_variant<'a>(
    available: &'a [AvailableFont],
    family: &str,
) -> Option<&'a AvailableFont> {
    available
        .iter()
        .find(|font| {
            font.spec.family.eq_ignore_ascii_case(family)
                && font.weight == FontWeight::Regular
                && font.slant == FontSlant::Normal
        })
        .or_else(|| {
            available.iter().find(|font| {
                font.spec.family.eq_ignore_ascii_case(family) && font.slant == FontSlant::Normal
            })
        })
        .or_else(|| {
            available.iter().find(|font| {
                font.spec.family.eq_ignore_ascii_case(family) && font.weight == FontWeight::Regular
            })
        })
        .or_else(|| {
            available
                .iter()
                .find(|font| font.spec.family.eq_ignore_ascii_case(family))
        })
}

fn text_arc_controls(ui: &mut Ui, curvature: &mut f32) {
    const DEFAULT_CURVATURE: f32 = 0.65;
    property_row(ui, "Curve", |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().button_padding.x = 7.0;
        for (label, active, preset) in [
            ("Straight", curvature.abs() <= f32::EPSILON, 0.0),
            ("Top arc", *curvature > 0.0, DEFAULT_CURVATURE),
            ("Bottom", *curvature < 0.0, -DEFAULT_CURVATURE),
        ] {
            let button = Button::selectable(active, label).frame_when_inactive(true);
            if ui.add(button).clicked() && !active {
                *curvature = preset;
            }
        }
    });
    if curvature.abs() > f32::EPSILON {
        slider_row(ui, "Bend", curvature, -1.0..=1.0, 2, "");
    }
}

fn align_element(
    design: &mut Design,
    painter: &egui::Painter,
    id: u64,
    reference: Option<u64>,
    alignment: ElementAlignment,
) -> bool {
    const MEASUREMENT_RADIUS: f32 = 1_000.0;

    let center = egui::Pos2::ZERO;
    let Some(element) = design.element(id) else {
        return false;
    };
    let source = element_bounds(painter, center, MEASUREMENT_RADIUS, element);
    let target = match reference.and_then(|reference| design.element(reference)) {
        Some(reference) => element_bounds(painter, center, MEASUREMENT_RADIUS, reference),
        None => egui::Rect::from_center_size(center, Vec2::splat(MEASUREMENT_RADIUS * 2.0)),
    };
    let delta = alignment_delta(source, target, alignment) / MEASUREMENT_RADIUS;
    if delta == Vec2::ZERO {
        return false;
    }

    let Some(element) = design.element_mut(id) else {
        return false;
    };
    element.position[0] =
        (element.position[0] + delta.x).clamp(-ELEMENT_POSITION_LIMIT, ELEMENT_POSITION_LIMIT);
    element.position[1] =
        (element.position[1] + delta.y).clamp(-ELEMENT_POSITION_LIMIT, ELEMENT_POSITION_LIMIT);
    true
}

fn align_selection(
    design: &mut Design,
    painter: &egui::Painter,
    ids: &[u64],
    reference: Option<u64>,
    alignment: ElementAlignment,
) -> bool {
    const R: f32 = 1000.0;
    let center = egui::Pos2::ZERO;
    let ids = crate::editor::selection_ids(design, ids);
    let mut bounds = ids
        .iter()
        .filter_map(|id| design.element(*id))
        .filter(|e| !e.locked)
        .map(|e| element_bounds(painter, center, R, e));
    let Some(first) = bounds.next() else {
        return false;
    };
    let source = bounds.fold(first, |a, b| a.union(b));
    if let Some(reference_id) = reference.filter(|id| design.element(*id).is_some()) {
        let reference = design.element(reference_id).unwrap();
        let target = element_bounds(painter, center, R, reference);
        let mut changed = false;
        for id in ids {
            if id == reference_id {
                continue;
            }
            if let Some(e) = design.element_mut(id).filter(|e| !e.locked) {
                let delta =
                    alignment_delta(element_bounds(painter, center, R, e), target, alignment) / R;
                e.position[0] += delta.x;
                e.position[1] += delta.y;
                changed = true;
            }
        }
        return changed;
    }
    let target = egui::Rect::from_center_size(center, Vec2::splat(R * 2.0));
    let delta = alignment_delta(source, target, alignment) / R;
    if delta == Vec2::ZERO {
        return false;
    }
    crate::editor::move_selection(design, &ids, [delta.x, delta.y]);
    true
}

fn alignment_delta(source: egui::Rect, target: egui::Rect, alignment: ElementAlignment) -> Vec2 {
    match alignment {
        ElementAlignment::Left => vec2(target.left() - source.left(), 0.0),
        ElementAlignment::HorizontalCenter => vec2(target.center().x - source.center().x, 0.0),
        ElementAlignment::Right => vec2(target.right() - source.right(), 0.0),
        ElementAlignment::Top => vec2(0.0, target.top() - source.top()),
        ElementAlignment::VerticalCenter => vec2(0.0, target.center().y - source.center().y),
        ElementAlignment::Bottom => vec2(0.0, target.bottom() - source.bottom()),
    }
}

fn shape_icon(shape: ShapeKind) -> &'static str {
    match shape {
        ShapeKind::Star => "star",
        ShapeKind::Heart => "heart",
        ShapeKind::Circle => "circle",
        ShapeKind::Rectangle => "rectangle-horizontal",
        ShapeKind::Diamond => "diamond",
        ShapeKind::Bolt => "zap",
    }
}

fn palette() -> [DesignColor; 8] {
    [
        DesignColor::rgb(27, 102, 91),
        DesignColor::rgb(225, 75, 52),
        DesignColor::rgb(246, 190, 59),
        DesignColor::rgb(48, 56, 75),
        DesignColor::rgb(43, 123, 178),
        DesignColor::rgb(220, 91, 135),
        DesignColor::rgb(247, 239, 218),
        DesignColor::INK,
    ]
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut output = value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    output.push('…');
    output
}

#[cfg(test)]
fn clamp_element_position(position: &mut [f32; 2]) {
    let length = (position[0].powi(2) + position[1].powi(2)).sqrt();
    if length > ELEMENT_POSITION_LIMIT {
        position[0] *= ELEMENT_POSITION_LIMIT / length;
        position[1] *= ELEMENT_POSITION_LIMIT / length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_position_is_clamped_to_canvas_radius() {
        let mut position = [0.8, 0.8];

        clamp_element_position(&mut position);

        let length = (position[0].powi(2) + position[1].powi(2)).sqrt();
        assert!((length - ELEMENT_POSITION_LIMIT).abs() < f32::EPSILON);
    }

    #[test]
    fn alignment_delta_matches_requested_edges_and_centers() {
        let source = egui::Rect::from_min_max(egui::pos2(30.0, 40.0), egui::pos2(70.0, 80.0));
        let target = egui::Rect::from_min_max(egui::pos2(-100.0, -90.0), egui::pos2(100.0, 90.0));

        let left = source.translate(alignment_delta(source, target, ElementAlignment::Left));
        let horizontal_center = source.translate(alignment_delta(
            source,
            target,
            ElementAlignment::HorizontalCenter,
        ));
        let right = source.translate(alignment_delta(source, target, ElementAlignment::Right));
        let top = source.translate(alignment_delta(source, target, ElementAlignment::Top));
        let vertical_center = source.translate(alignment_delta(
            source,
            target,
            ElementAlignment::VerticalCenter,
        ));
        let bottom = source.translate(alignment_delta(source, target, ElementAlignment::Bottom));

        assert_eq!(left.left(), target.left());
        assert_eq!(horizontal_center.center().x, target.center().x);
        assert_eq!(right.right(), target.right());
        assert_eq!(top.top(), target.top());
        assert_eq!(vertical_center.center().y, target.center().y);
        assert_eq!(bottom.bottom(), target.bottom());
    }

    #[test]
    fn installed_font_search_matches_family_weight_and_style_case_insensitively() {
        let available = vec![
            AvailableFont {
                label: "Avenir Next · Bold Italic".to_owned(),
                spec: TextFont::default(),
                weight: FontWeight::Bold,
                slant: FontSlant::Italic,
            },
            AvailableFont {
                label: "Courier · Regular".to_owned(),
                spec: TextFont::default(),
                weight: FontWeight::Regular,
                slant: FontSlant::Normal,
            },
        ];

        assert_eq!(matching_fonts(&available, "avenir").len(), 1);
        assert_eq!(matching_fonts(&available, "BOLD ITALIC").len(), 1);
        assert_eq!(matching_fonts(&available, "regular").len(), 1);
        assert_eq!(matching_fonts(&available, "missing").len(), 0);
    }
}

#[cfg(test)]
#[path = "app_workflow_tests.rs"]
mod workflow_tests;
