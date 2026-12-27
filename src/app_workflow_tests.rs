use super::*;

fn test_app() -> ButtonStudio {
    let design = Design::default();
    let selected = design.elements.last().map(|element| element.id);
    let document = SharedDocument::new(design.clone());
    let (_, project_paths) = mpsc::channel();
    ButtonStudio {
        saved_design: Some(design.clone()),
        restored_name: None,
        backups: None,
        restore: Default::default(),
        quit_guard: Arc::new(crate::backup::QuitGuard::new(document.clone())),
        unsaved_prompt: None,
        quitting: false,
        design,
        document,
        document_revision: 0,
        history: History::default(),
        selected,
        selected_ids: selected.into_iter().collect(),
        clipboard: Vec::new(),
        clipboard_assets: HashMap::new(),
        layer_drag_source: None,
        keep_proportions: false,
        snapping_enabled: true,
        tool: Tool::Select,
        draft_text: "YOUR TEXT".into(),
        draft_text_curvature: 0.0,
        draft_qr: "https://example.com".into(),
        series_data: None,
        align_reference: None,
        textures: TextureMap::default(),
        project_path: None,
        status: "test".into(),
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
        font_catalog: FontCatalog::discover(),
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
    }
}

fn temp_dir() -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("button-studio-app-{unique}"));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn copy_clear_paste_restores_objects_with_fresh_ids() {
    let mut app = test_app();
    let source_ids = app.design.elements.iter().map(|e| e.id).collect::<Vec<_>>();
    app.selected_ids = source_ids.clone();
    app.selected = source_ids.last().copied();
    app.copy_selected();
    app.design.elements.clear();
    let context = egui::Context::default();
    app.paste_clipboard(&context);
    assert_eq!(app.design.elements.len(), source_ids.len());
    assert!(
        app.design
            .elements
            .iter()
            .all(|e| !source_ids.contains(&e.id))
    );
}

#[test]
fn shift_selection_toggles_a_group_as_one_composition() {
    let mut app = test_app();
    crate::editor::group(&mut app.design, &[1, 2]);
    app.select_hit(Some(1), false);
    assert_eq!(app.selected_ids, vec![1, 2]);
    app.select_hit(Some(2), true);
    assert!(app.selected_ids.is_empty());
    app.select_hit(Some(2), true);
    assert_eq!(app.selected_ids, vec![1, 2]);
}

#[test]
fn invalid_personalization_is_reported_before_opening_an_export_dialog() {
    let mut app = test_app();
    app.design.elements.clear();
    app.design.add_text("{{missing_column}}".into());
    app.series_data = Some(SeriesData {
        source_name: "names.csv".into(),
        columns: vec!["name".into()],
        rows: vec![HashMap::from([("name".into(), "Ada".into())])],
    });
    assert!(!app.perform_export(ExportKind::PdfSeries, 1, 1, 1, false));
    assert!(app.status_is_error);
    assert!(app.status.contains("CSV rows: 2"));
    assert!(!app.perform_export(ExportKind::PdfSeries, 1, 1, 1, true));
    assert!(app.status_is_error);
}

#[test]
fn focus_state_prevents_global_shortcuts_from_mutating_selection_or_tools() {
    let mut app = test_app();
    let context = egui::Context::default();
    let selected = app.selected;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1120.0, 720.0),
        )),
        modifiers: egui::Modifiers::COMMAND,
        events: vec![egui::Event::Key {
            key: egui::Key::D,
            physical_key: Some(egui::Key::D),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    };
    let before = app.design.clone();
    let _ = context.run_ui(input, |ui| {
        let mut text = String::new();
        let response = ui.text_edit_singleline(&mut text);
        response.request_focus();
        app.handle_shortcuts(ui.ctx());
    });
    assert!(app.tool == Tool::Select);
    assert_eq!(app.selected, selected);
    assert_eq!(app.design, before);
}

#[test]
fn selected_ids_reconcile_after_add_delete_or_document_replacement() {
    let mut app = test_app();
    app.selected_ids = vec![u64::MAX];
    let new_id = app.design.add_shape(ShapeKind::Circle);
    app.selected = Some(new_id);
    app.sync_selection_ids();
    assert_eq!(app.selected_ids, vec![new_id]);
    app.design.delete(new_id);
    app.sync_selection_ids();
    assert!(app.selected_ids.is_empty());
}

#[test]
fn locked_objects_ignore_bulk_numeric_transform() {
    let mut app = test_app();
    let id = app.selected.unwrap();
    let element = app.design.element_mut(id).unwrap();
    element.locked = true;
    let before = crate::editor::element_dimensions_ratio(element);
    crate::editor::set_element_dimensions(element, before.0 * 2.0, before.1 * 2.0, false);
    assert_eq!(crate::editor::element_dimensions_ratio(element), before);
}

#[test]
fn editor_panels_and_discoverability_windows_render_at_minimum_size() {
    let mut app = test_app();
    let context = egui::Context::default();
    crate::theme::install(&context);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1120.0, 720.0),
        )),
        ..Default::default()
    };
    for tool in Tool::ALL {
        app.tool = tool;
        let _ = context.run_ui(input.clone(), |ui| {
            app.menu_bar(ui);
            app.arrange_bar(ui);
            app.status_bar(ui);
            app.tool_rail(ui);
            app.right_panel(ui);
            app.canvas(ui);
            app.library_open = true;
            app.export_review_open = true;
            app.help_open = true;
            app.library_window(ui.ctx());
            app.export_review_window(ui.ctx());
            app.help_window(ui.ctx());
        });
    }
}

#[test]
fn layer_commands_grouping_style_paste_and_history_keep_selection_consistent() {
    let mut app = test_app();
    let initial_count = app.design.elements.len();
    app.selected = Some(2);
    app.selected_ids = vec![2];
    app.duplicate_selected();
    assert_eq!(app.design.elements.len(), initial_count + 1);
    assert!(app.selected.is_some_and(|id| id > 2));
    app.undo();
    assert_eq!(app.design.elements.len(), initial_count);
    app.redo();
    assert_eq!(app.design.elements.len(), initial_count + 1);

    app.selected = Some(1);
    app.selected_ids = vec![1];
    app.move_selected_to_edge(false);
    assert_eq!(app.design.elements.first().unwrap().id, 1);
    app.move_selected(true);
    app.move_selected_to_edge(true);
    assert_eq!(app.design.elements.last().unwrap().id, 1);
    app.bulk_transform(false, true);
    app.bulk_transform(true, false);

    let source = app.design.element_mut(1).unwrap();
    source.color = DesignColor::rgb(12, 34, 56);
    source.opacity = 123;
    source.appearance.outline = Some(DesignColor::INK);
    app.copy_selected();
    app.selected = Some(2);
    app.selected_ids = vec![2];
    app.paste_style();
    let target = app.design.element(2).unwrap();
    assert_eq!(target.color, DesignColor::rgb(12, 34, 56));
    assert_eq!(target.opacity, 123);
    assert_eq!(target.appearance.outline, Some(DesignColor::INK));

    app.selected_ids = vec![1, 2];
    app.toggle_group(false);
    assert_eq!(
        app.design.element(1).unwrap().group_id,
        app.design.element(2).unwrap().group_id
    );
    app.toggle_group(true);
    assert_eq!(app.design.element(1).unwrap().group_id, None);

    app.selected = Some(2);
    app.selected_ids = vec![2];
    app.delete_selected();
    assert!(app.design.element(2).is_none());
    app.undo();
    assert!(app.design.element(2).is_some());
    app.clear_canvas();
    assert!(app.design.elements.is_empty());
    app.undo();
    assert!(!app.design.elements.is_empty());

    app.selected = None;
    app.selected_ids.clear();
    app.duplicate_selected();
    app.delete_selected();
    app.move_selected(true);
    app.move_selected_to_edge(false);
    app.toggle_group(false);
    app.bulk_transform(true, true);
    app.paste_style();
    app.clear_canvas();
}

#[test]
fn project_and_library_updates_apply_atomically_and_refresh_selection() {
    let mut app = test_app();
    let context = egui::Context::default();
    let directory = temp_dir();
    let path = directory.join("saved.buttonstudio");
    let mut replacement = Design::default();
    replacement.elements.clear();
    replacement.add_text("Loaded project".into());
    std::fs::write(&path, replacement.to_project_json().unwrap()).unwrap();

    app.open_project_path(&context, path.clone());
    assert!(app.pending_project.is_some());
    app.apply_pending_updates(&context);
    assert_eq!(app.project_path, Some(path));
    assert_eq!(app.design, replacement);
    assert_eq!(app.status, "Project opened");

    app.open_project_path(&context, directory.join("missing.buttonstudio"));
    assert!(app.status_is_error);
    assert!(app.status.contains("Could not open project"));

    let selected_id = app.selected.unwrap();
    app.selected_ids = vec![selected_id];
    let style = SavedStyle {
        name: "Ink title".into(),
        color: DesignColor::INK,
        font: Some(TextFont::default()),
        font_size: Some(0.13),
        opacity: 210,
        appearance: crate::appearance::Appearance {
            line_spacing: 1.4,
            ..Default::default()
        },
    };
    app.queue_style_update(&context, style.clone());
    app.apply_pending_updates(&context);
    let element = app.design.element(selected_id).unwrap();
    assert_eq!(element.color, DesignColor::INK);
    assert_eq!(element.opacity, 210);
    assert_eq!(element.appearance.line_spacing, 1.4);
    assert!(matches!(
        &element.kind,
        ElementKind::Text { font_size, .. } if *font_size == 0.13
    ));
    assert_eq!(app.selected_style().unwrap().name, "Loaded project");

    app.pending_font_change = Some((selected_id, TextFont::default()));
    app.apply_pending_updates(&context);
    app.queue_style_update(&context, style);
    app.selected_ids = vec![selected_id, u64::MAX];
    app.apply_pending_updates(&context);
    assert!(!app.status_is_error);

    let mut another = Design::default();
    another.elements.clear();
    another.add_shape(ShapeKind::Heart);
    app.queue_design_update(&context, another.clone());
    app.apply_pending_updates(&context);
    assert_eq!(app.design, another);
    assert_eq!(app.selected_ids, vec![app.selected.unwrap()]);
    assert!(app.history.can_undo());

    assert!(app.selected_style().is_some());
    app.selected = Some(u64::MAX);
    assert!(app.selected_style().is_none());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn export_preflight_cache_selection_and_display_helpers_handle_edges() {
    let mut app = test_app();
    app.refresh_export_preflight();
    assert!(app.export_preflight_cache.is_some());
    let cached = app.export_preflight_cache.as_ref().unwrap().design.clone();
    app.refresh_export_preflight();
    assert_eq!(app.export_preflight_cache.as_ref().unwrap().design, cached);
    app.design.background = DesignColor::INK;
    app.refresh_export_preflight();
    assert_eq!(
        app.export_preflight_cache
            .as_ref()
            .unwrap()
            .design
            .background,
        DesignColor::INK
    );

    app.series_data = Some(SeriesData {
        source_name: "names.csv".into(),
        columns: vec!["name".into()],
        rows: vec![
            HashMap::from([("name".into(), "Ada".into())]),
            HashMap::from([("name".into(), "Lin".into())]),
        ],
    });
    app.export_kind = ExportKind::PdfSheet;
    app.export_start = 0;
    app.export_end = 99;
    app.export_preview_entry = 99;
    app.open_export_review();
    assert_eq!(app.export_kind, ExportKind::PdfSeries);
    assert_eq!(
        (app.export_start, app.export_end, app.export_preview_entry),
        (1, 2, 2)
    );
    app.series_data = None;
    app.open_export_review();
    assert_eq!(app.export_kind, ExportKind::PdfSheet);

    assert_eq!(
        format_row_numbers(&(1..=15).collect::<Vec<_>>()),
        "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, … (+3 more)"
    );
    assert_eq!(format_row_numbers(&[]), "");
    assert_eq!(safe_file_stem("  ../My: button  "), "My-button");
    assert_eq!(safe_file_stem("---"), "button-template");
    assert_eq!(design_palette(&app.design).len(), 3);
    assert_eq!(truncate("short", 10), "short");
    assert_eq!(truncate("abcdefgh", 5), "abcd…");
    assert_eq!(shape_icon(ShapeKind::Bolt), "zap");
}

/// The whole editor running offscreen, with real input handling and layout.
fn editor(size: Vec2) -> egui_kittest::Harness<'static, ButtonStudio> {
    let mut installed = false;
    let mut harness = egui_kittest::Harness::builder()
        .with_size(size)
        .with_pixels_per_point(1.0)
        .with_max_steps(64)
        .build_ui_state(
            move |ui, app: &mut ButtonStudio| {
                if !installed {
                    crate::theme::install(ui.ctx());
                    installed = true;
                    return;
                }
                app.frame_logic(ui.ctx());
                app.frame_ui(ui);
            },
            test_app(),
        );
    harness.run_steps(4);
    harness
}

type Editor = egui_kittest::Harness<'static, ButtonStudio>;

/// Screen position of a point given in millimeters from the button's center,
/// derived from the pointer readout so that it holds for any layout, zoom, or pan.
fn on_canvas(harness: &mut Editor, x: f32, y: f32) -> egui::Pos2 {
    let mut read = |at: egui::Pos2| {
        harness.hover_at(at);
        harness.run_steps(2);
        harness
            .state()
            .pointer_mm
            .expect("the pointer is on the canvas")
    };
    let (a, b) = (egui::pos2(500.0, 420.0), egui::pos2(600.0, 520.0));
    let (from, to) = (read(a), read(b));
    egui::pos2(
        a.x + (x - from[0]) / (to[0] - from[0]) * 100.0,
        a.y + (y - from[1]) / (to[1] - from[1]) * 100.0,
    )
}

fn drag(harness: &mut Editor, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run_steps(1);
    harness.drag_at(from);
    harness.run_steps(1);
    for step in 1..=4 {
        harness.hover_at(from.lerp(to, step as f32 / 4.0));
        harness.run_steps(1);
    }
    harness.drop_at(to);
    harness.run_steps(3);
}

fn click(harness: &mut Editor, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run_steps(1);
    harness.drag_at(at);
    harness.run_steps(1);
    harness.drop_at(at);
    harness.run_steps(3);
}

fn position_mm(harness: &Editor, id: u64) -> [f32; 2] {
    let half = harness.state().design.artwork_diameter_mm() / 2.0;
    harness
        .state()
        .design
        .element(id)
        .unwrap()
        .position
        .map(|value| value * half)
}

const TITLE: u64 = 2;

#[test]
fn zoom_works_from_buttons_shortcuts_and_the_wheel() {
    use egui_kittest::kittest::Queryable as _;

    let mut harness = editor(vec2(1440.0, 900.0));
    harness.get_by_label("Zoom in").click();
    harness.run_steps(3);
    assert_eq!(harness.state().view.zoom, 1.25);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
    harness.run_steps(3);
    assert_eq!(harness.state().view.zoom, 1.5);
    harness.get_by_label("Zoom out").click();
    harness.run_steps(3);
    assert_eq!(harness.state().view.zoom, 1.25);
    // The interface itself must keep its size.
    assert_eq!(harness.ctx.zoom_factor(), 1.0);

    // Zooming at the pointer keeps the artwork below it in place.
    let at = on_canvas(&mut harness, 12.0, -9.0);
    harness.hover_at(at);
    harness.event(egui::Event::Zoom(2.0));
    harness.run_steps(4);
    assert!((harness.state().view.zoom - 2.5).abs() < 0.01);
    let [x, y] = harness.state().pointer_mm.unwrap();
    assert!((x - 12.0).abs() < 0.1 && (y + 9.0).abs() < 0.1, "{x} {y}");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
    harness.run_steps(3);
    assert_eq!(harness.state().view, canvas::CanvasView::default());
}

#[test]
fn panning_moves_the_view_and_never_the_objects() {
    let mut harness = editor(vec2(1440.0, 900.0));
    let before = harness.state().design.clone();
    harness.key_press(egui::Key::H);
    harness.run_steps(2);
    let title = on_canvas(&mut harness, 0.0, 7.0);
    drag(&mut harness, title, title + vec2(80.0, -40.0));
    assert_eq!(harness.state().design, before);
    let pan = harness.state().view.pan;
    assert!((pan - vec2(80.0, -40.0)).length() < 1.0, "{pan:?}");

    // Holding Space pans with the select tool as well.
    harness.key_press(egui::Key::V);
    harness.key_down(egui::Key::Space);
    harness.run_steps(2);
    drag(&mut harness, title, title + vec2(-80.0, 40.0));
    harness.key_up(egui::Key::Space);
    assert_eq!(harness.state().design, before);
    assert!(harness.state().view.pan.length() < 1.0);

    // The artwork cannot be lost off screen.
    harness.state_mut().view.pan = vec2(90_000.0, -90_000.0);
    harness.run_steps(2);
    assert!(harness.state().view.pan.length() < 2_000.0);
}

#[test]
fn objects_move_resize_and_rotate_by_dragging() {
    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().snapping_enabled = false;
    let shape = harness.state_mut().design.add_shape(ShapeKind::Rectangle);
    harness.state_mut().select_only(shape);
    harness.run_steps(2);

    let start = on_canvas(&mut harness, 0.0, 0.0);
    let target = on_canvas(&mut harness, 6.0, -10.0);
    drag(&mut harness, start, target);
    let [x, y] = position_mm(&harness, shape);
    assert!((x - 6.0).abs() < 0.2 && (y + 10.0).abs() < 0.2, "{x} {y}");

    // Drag the bottom right corner; the top left one stays.
    let bounds = |harness: &Editor| {
        let half = harness.state().design.artwork_diameter_mm() / 2.0;
        let element = harness.state().design.element(shape).unwrap();
        crate::render::normalized_element_bounds(element) * half
    };
    let before = bounds(&harness);
    let corner = on_canvas(&mut harness, before.right(), before.bottom()) + vec2(5.0, 5.0);
    let target = on_canvas(&mut harness, before.right() + 4.0, before.bottom() + 3.0);
    drag(&mut harness, corner, target + vec2(5.0, 5.0));
    let after = bounds(&harness);
    assert!(after.min.distance(before.min) < 0.1, "{before:?} {after:?}");
    assert!((after.width() - before.width() - 4.0).abs() < 0.2);
    assert!((after.height() - before.height() - 3.0).abs() < 0.2);

    // The knob above the object turns it; Shift stops at 15 degree steps.
    let knob = on_canvas(&mut harness, after.center().x, after.top()) - vec2(0.0, 29.0);
    let beside = on_canvas(&mut harness, after.right() + 6.0, after.center().y);
    drag(&mut harness, knob, beside);
    let rotation = harness.state().design.element(shape).unwrap().rotation;
    assert!((rotation - 90.0).abs() < 1.0, "{rotation}");

    // Each gesture is one undo step.
    for _ in 0..3 {
        harness.state_mut().undo();
    }
    assert_eq!(position_mm(&harness, shape), [0.0, 0.0]);
}

#[test]
fn showing_an_object_in_the_inspector_never_changes_it() {
    let mut harness = editor(vec2(1440.0, 900.0));
    let app = harness.state_mut();
    let shape = app.design.add_shape(ShapeKind::Rectangle);
    let qr = app.design.add_qr_code("https://example.com".into());
    for id in [TITLE, shape, qr] {
        let element = app.design.element_mut(id).unwrap();
        element.position = [0.123_456_7, -0.765_432_1];
        element.rotation = 37.123_456;
        element.opacity = 13;
        element.appearance.outline = Some(DesignColor::INK);
        element.appearance.outline_width = 0.123_456;
        element.appearance.corner_radius = 0.456_789;
        element.appearance.letter_spacing = 77.777;
    }
    let before = app.design.clone();
    for id in [TITLE, shape, qr] {
        harness.state_mut().select_only(id);
        harness.run_steps(3);
        assert_eq!(harness.state().design.element(id), before.element(id));
    }
    assert!(!harness.state().history.can_undo());
}

#[test]
fn escape_cancels_a_drag_and_locked_objects_stay_put() {
    let mut harness = editor(vec2(1440.0, 900.0));
    let before = harness.state().design.clone();
    let from = on_canvas(&mut harness, 0.0, 7.0);
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run_steps(1);
    harness.hover_at(from + vec2(60.0, 60.0));
    harness.run_steps(2);
    assert_ne!(harness.state().design, before);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    harness.hover_at(from + vec2(90.0, 90.0));
    harness.run_steps(2);
    harness.drop_at(from + vec2(90.0, 90.0));
    harness.run_steps(2);
    assert_eq!(harness.state().design, before);

    harness
        .state_mut()
        .design
        .element_mut(TITLE)
        .unwrap()
        .locked = true;
    harness.state_mut().select_none();
    let before = harness.state().design.clone();
    drag(&mut harness, from, from + vec2(60.0, 60.0));
    assert_eq!(harness.state().design, before);
}

#[test]
fn clipboard_events_copy_cut_and_paste_on_the_canvas() {
    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().select_only(TITLE);
    harness.event(egui::Event::Copy);
    harness.run_steps(2);
    let copied = harness.state().clipboard_text.clone();
    harness.event(egui::Event::Paste(copied.clone()));
    harness.run_steps(2);
    assert_eq!(harness.state().design.elements.len(), 3);
    harness.event(egui::Event::Cut);
    harness.run_steps(2);
    assert_eq!(harness.state().design.elements.len(), 2);

    // Text from another application becomes a text object.
    harness.event(egui::Event::Paste("From elsewhere".into()));
    harness.run_steps(2);
    let state = harness.state();
    let pasted = state.design.element(state.selected.unwrap()).unwrap();
    assert_eq!(pasted.name(), "From elsewhere");
}

#[test]
fn clicking_with_the_text_tool_places_text_ready_to_type_over() {
    let mut harness = editor(vec2(1440.0, 900.0));
    harness.key_press(egui::Key::T);
    harness.run_steps(2);
    let at = on_canvas(&mut harness, 8.0, 18.0);
    click(&mut harness, at);
    let id = harness.state().selected.unwrap();
    assert_ne!(id, TITLE);
    let [x, y] = position_mm(&harness, id);
    assert!((x - 8.0).abs() < 0.2 && (y - 18.0).abs() < 0.2, "{x} {y}");

    for letter in ["H", "i", "!"] {
        harness.event(egui::Event::Text(letter.into()));
        harness.run_steps(1);
    }
    assert_eq!(harness.state().design.element(id).unwrap().name(), "Hi!");
    // Typing is one undo step, adding the object is another.
    harness.state_mut().undo();
    assert_eq!(
        harness.state().design.element(id).unwrap().name(),
        "YOUR TEXT"
    );
    harness.state_mut().undo();
    assert!(harness.state().design.element(id).is_none());
}

#[test]
fn escape_closes_an_open_menu_before_it_deselects() {
    use egui_kittest::kittest::Queryable as _;

    let mut harness = editor(vec2(1440.0, 900.0));
    harness.get_by_label("Arrange").click();
    harness.run_steps(3);
    assert!(egui::Popup::is_any_open(&harness.ctx));
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert_eq!(harness.state().selected, Some(TITLE));
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert_eq!(harness.state().selected, None);
    // With nothing selected, Delete must not reach for another object.
    harness.key_press(egui::Key::Delete);
    harness.run_steps(3);
    assert_eq!(harness.state().design.elements.len(), 2);
}

#[test]
fn layers_reorder_by_dragging_and_the_backdrop_is_reachable() {
    use egui_kittest::kittest::Queryable as _;

    let mut harness = editor(vec2(1440.0, 900.0));
    let order = |harness: &Editor| {
        let elements = &harness.state().design.elements;
        elements
            .iter()
            .map(|element| element.id)
            .collect::<Vec<_>>()
    };
    let before = order(&harness);
    let from = harness.get_by_label("Layer MAKE IT YOURS").rect().center();
    let to = harness.get_by_label("Layer Star").rect().center();
    drag(&mut harness, from, to);
    assert_eq!(
        order(&harness),
        before.into_iter().rev().collect::<Vec<_>>()
    );

    harness.get_by_label("Backdrop layer").click();
    harness.run_steps(3);
    assert_eq!(harness.state().selected, None);
    harness.get_by_label("Confetti").click();
    harness.run_steps(3);
    assert!(harness.state().design.background_style == BackgroundStyle::Confetti);
}

/// Writes the harness's current frame to `$UI_SCREENSHOT_DIR/<name>.png`.
fn capture(harness: &mut egui_kittest::Harness<'_, ButtonStudio>, name: &str) {
    let directory = std::env::var("UI_SCREENSHOT_DIR").expect("set UI_SCREENSHOT_DIR");
    harness.run_steps(4);
    let image = harness.render().expect("render the editor offscreen");
    image
        .save(PathBuf::from(directory).join(format!("{name}.png")))
        .unwrap();
}

#[test]
#[ignore = "needs a GPU; run with UI_SCREENSHOT_DIR=<dir> to review the interface"]
fn capture_interface_screenshots() {
    use egui_kittest::kittest::Queryable as _;

    let mut harness = editor(vec2(1440.0, 900.0));
    capture(&mut harness, "01-text-selected");
    harness.state_mut().select_none();
    capture(&mut harness, "02-nothing-selected");
    harness.state_mut().tool = Tool::Text;
    capture(&mut harness, "03-text-tool");
    harness.state_mut().tool = Tool::Shape;
    capture(&mut harness, "04-shape-tool");
    harness.state_mut().add_shape_layer(ShapeKind::Rectangle);
    let id = harness.state().selected.unwrap();
    let element = harness.state_mut().design.element_mut(id).unwrap();
    element.rotation = 25.0;
    element.position = [0.3, 0.45];
    element.appearance.outline = Some(DesignColor::INK);
    element.appearance.outline_width = 0.01;
    capture(&mut harness, "05-rotated-shape");
    harness.state_mut().view_request = Some(canvas::ViewRequest::Selection);
    capture(&mut harness, "06-zoom-to-selection");
    harness.state_mut().view_request = Some(canvas::ViewRequest::Fit);
    harness.state_mut().select_all();
    capture(&mut harness, "07-multiple");
    harness.state_mut().toggle_group(false);
    harness.get_by_label("Arrange").click();
    capture(&mut harness, "08-arrange-menu");
    harness.key_press(egui::Key::Escape);
    harness.state_mut().help_open = true;
    capture(&mut harness, "09-help");
    harness.state_mut().help_open = false;
    harness.state_mut().open_export_review();
    capture(&mut harness, "10-export");
    harness.state_mut().export_review_open = false;
    harness.state_mut().library_open = true;
    capture(&mut harness, "11-templates");
    harness.state_mut().library_open = false;
    harness
        .state_mut()
        .design
        .add_qr_code("https://example.com".into());
    let id = harness.state().design.elements.last().unwrap().id;
    harness.state_mut().select_only(id);
    harness.state_mut().view_request = Some(canvas::ViewRequest::ZoomTo(0.5));
    capture(&mut harness, "12-qr-zoomed-out");
    harness.state_mut().view_request = Some(canvas::ViewRequest::Fit);

    let app = harness.state_mut();
    app.delete_selected();
    let title = app.design.element_mut(TITLE).unwrap();
    title.group_id = None;
    title.position = [0.0, 0.1];
    title.appearance.outline = Some(DesignColor::INK);
    title.appearance.outline_width = 0.008;
    if let ElementKind::Text { curvature, .. } = &mut title.kind {
        *curvature = 0.65;
    }
    app.select_only(TITLE);
    let from = on_canvas(&mut harness, 0.0, 6.0);
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run_steps(1);
    harness.hover_at(from + vec2(40.0, -92.0));
    capture(&mut harness, "14-dragging");
    harness.drop_at(from + vec2(40.0, -92.0));
    harness.run_steps(2);
    harness.state_mut().view_request = Some(canvas::ViewRequest::ZoomTo(16.0));
    harness.run_steps(2);
    let started = std::time::Instant::now();
    harness.run_steps(10);
    println!("frame at 1600%: {:?}", started.elapsed() / 10);
    capture(&mut harness, "15-deep-zoom");
    harness.state_mut().view_request = Some(canvas::ViewRequest::Fit);
    harness.state_mut().tool = Tool::QrCode;
    capture(&mut harness, "16-qr-tool");
    harness.state_mut().tool = Tool::Series;
    harness.state_mut().series_data = Some(SeriesData {
        source_name: "names.csv".into(),
        columns: vec!["name".into(), "team".into(), "url".into()],
        rows: vec![HashMap::new(); 3],
    });
    capture(&mut harness, "17-series");
}

#[test]
#[ignore = "needs a GPU; run with UI_SCREENSHOT_DIR=<dir> to review the interface"]
fn capture_minimum_size_screenshot() {
    let mut small = editor(vec2(1120.0, 720.0));
    small.state_mut().tool = Tool::Text;
    capture(&mut small, "13-minimum-size");
}

/// Runs a frame in which the window's close button was pressed.
/// Returns whether the window stays open.
fn press_window_close(harness: &mut Editor) -> bool {
    let events = |harness: &mut Editor, add: bool| {
        let viewport = harness
            .input_mut()
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default();
        viewport.events.clear();
        if add {
            viewport.events.push(egui::ViewportEvent::Close);
        }
    };
    events(harness, true);
    harness.step();
    let kept_open = sent(harness, &egui::ViewportCommand::CancelClose);
    events(harness, false);
    kept_open
}

fn sent(harness: &Editor, command: &egui::ViewportCommand) -> bool {
    harness.output().viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(command)
}

/// Clicks a button and reports whether the window was told to close.
fn click_closes(harness: &mut Editor, label: &str) -> bool {
    use egui_kittest::kittest::Queryable as _;
    harness.get_by_label(label).click();
    (0..4).any(|_| {
        harness.step();
        sent(harness, &egui::ViewportCommand::Close)
    })
}

#[test]
fn closing_asks_only_when_changes_would_be_lost() {
    let mut harness = editor(vec2(1440.0, 900.0));
    assert!(!press_window_close(&mut harness));

    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().add_shape_layer(ShapeKind::Heart);
    let edited = harness.state().design.clone();
    assert!(press_window_close(&mut harness));
    harness.run_steps(2);

    // The question keeps the keyboard away from the artwork, and Escape cancels it.
    harness.key_press(egui::Key::Delete);
    harness.run_steps(2);
    assert_eq!(harness.state().design, edited);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().unsaved_prompt.is_none());
    assert!(!harness.state().quitting);

    assert!(press_window_close(&mut harness));
    harness.run_steps(2);
    assert!(click_closes(&mut harness, "Don't save"));
    assert!(!press_window_close(&mut harness));
}

#[test]
fn saving_from_the_question_writes_the_project_and_closes() {
    let directory = temp_dir();
    let path = directory.join("mine.buttonstudio");
    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().project_path = Some(directory.join("missing/mine.buttonstudio"));
    harness.state_mut().add_shape_layer(ShapeKind::Heart);
    assert!(press_window_close(&mut harness));
    harness.run_steps(2);
    // A failed save must not close the window.
    assert!(!click_closes(&mut harness, "Save and close"));
    assert!(harness.state().unsaved_prompt.is_some());

    harness.state_mut().project_path = Some(path.clone());
    // Return saves as well. It arrives as several events, so check the outcome.
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().quitting);
    let saved = Design::from_project_json(&std::fs::read(&path).unwrap(), None).unwrap();
    assert_eq!(saved, harness.state().design);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn quit_command_is_held_back_for_unsaved_and_unseen_changes() {
    let mut harness = editor(vec2(1440.0, 900.0));
    let guard = harness.state().quit_guard();
    assert!(guard.may_quit());

    // An MCP edit that the window has not shown yet counts as well.
    harness
        .state()
        .document
        .update(|design| {
            design.add_text("MCP".into());
            Ok::<_, String>(())
        })
        .unwrap()
        .unwrap();
    assert!(!guard.may_quit());
    harness.run_steps(2);
    assert!(harness.state().unsaved_prompt.is_some());
    assert!(click_closes(&mut harness, "Don't save"));
}

#[test]
fn opening_a_project_over_unsaved_changes_asks_and_keeps_a_backup() {
    let directory = temp_dir();
    let path = directory.join("other.buttonstudio");
    let mut other = Design::default();
    other.add_text("Other".into());
    std::fs::write(&path, other.to_project_json().unwrap()).unwrap();
    let folder = directory.join("backups");

    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().start_backups(Some(folder.clone()));
    harness.state_mut().add_shape_layer(ShapeKind::Heart);
    let edited = harness.state().design.clone();
    let context = harness.ctx.clone();

    harness
        .state_mut()
        .open_project_path(&context, path.clone());
    harness.run_steps(2);
    click_closes(&mut harness, "Cancel");
    assert_eq!(harness.state().design, edited);

    harness
        .state_mut()
        .open_project_path(&context, path.clone());
    harness.run_steps(2);
    click_closes(&mut harness, "Don't save");
    assert_eq!(harness.state().design, other);
    assert_eq!(harness.state().project_path, Some(path));
    assert!(!harness.state().is_edited());

    harness.state_mut().close_backups();
    let backups = crate::backup::list(&folder);
    assert_eq!(backups.len(), 1);
    let bytes = std::fs::read(&backups[0].path).unwrap();
    assert_eq!(Design::from_project_json(&bytes, None).unwrap(), edited);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn work_from_a_crash_is_offered_and_restored_as_an_unsaved_project() {
    let directory = temp_dir();
    let mut lost = Design::default();
    lost.add_text("Lost".into());
    let (mut crashed, _) = crate::backup::Backups::open(&directory).unwrap();
    crashed.back_up_now(&lost, "Party");
    drop(crashed);

    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().start_backups(Some(directory.clone()));
    harness.run_steps(3);
    assert!(harness.state().restore.open);
    click_closes(&mut harness, "Restore");
    let app = harness.state();
    assert_eq!(app.design, lost);
    assert!(app.is_edited());
    assert_eq!(app.project_path, None);
    assert_eq!(app.project_name(), "Party");
    assert!(!app.restore.open);

    // The system ends the application without asking: offer the work again.
    harness.state_mut().close_backups();
    harness.state_mut().start_backups(Some(directory.clone()));
    assert!(harness.state().restore.open);

    // Closing on purpose does not.
    harness.state_mut().restore.open = false;
    harness.state_mut().quitting = true;
    harness.state_mut().close_backups();
    harness.state_mut().start_backups(Some(directory.clone()));
    assert!(!harness.state().restore.open);
    drop(harness);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
#[ignore = "needs a GPU; run with UI_SCREENSHOT_DIR=<dir> to review the interface"]
fn capture_unsaved_work_screenshots() {
    let directory = temp_dir();
    let (mut crashed, _) = crate::backup::Backups::open(&directory).unwrap();
    for template in templates::builtin_templates() {
        crashed.start_project();
        crashed.back_up_now(&template.design, &template.name);
    }
    drop(crashed);
    let mut harness = editor(vec2(1440.0, 900.0));
    harness.state_mut().start_backups(Some(directory.clone()));
    capture(&mut harness, "14-restore-after-crash");
    harness.state_mut().restore.open = false;
    harness.state_mut().add_shape_layer(ShapeKind::Heart);
    press_window_close(&mut harness);
    capture(&mut harness, "15-unsaved-changes");
    drop(harness);
    std::fs::remove_dir_all(directory).unwrap();
}
