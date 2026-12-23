//! The zoomable drawing area: navigation, selection, direct manipulation, and rulers.

use super::*;
use crate::{render::normalized_unrotated_bounds, theme::SELECTION};

pub(super) const MIN_ZOOM: f32 = 0.25;
pub(super) const MAX_ZOOM: f32 = 16.0;
/// Stops used by the zoom buttons and shortcuts. 1.0 shows the whole artwork.
const ZOOM_STOPS: [f32; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0,
];
const RULER_SIZE: f32 = 20.0;
const HANDLE_REACH: f32 = 9.0;
const SELECTION_PADDING: f32 = 5.0;
const ROTATE_HANDLE_OFFSET: f32 = 24.0;

/// Where the artwork sits in the canvas. The default shows all of it, centered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CanvasView {
    pub zoom: f32,
    /// Offset of the artwork center from the canvas center, in points.
    pub pan: Vec2,
}

impl Default for CanvasView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

/// A navigation command from a menu, button, or shortcut, applied by the canvas
/// because only it knows its own size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ViewRequest {
    ZoomIn,
    ZoomOut,
    ZoomTo(f32),
    Fit,
    Selection,
}

/// Maps artwork-radius units (the design's coordinates) to the screen.
#[derive(Clone, Copy)]
struct Stage {
    rect: egui::Rect,
    center: egui::Pos2,
    radius: f32,
}

impl Stage {
    fn to_screen(self, point: egui::Pos2) -> egui::Pos2 {
        self.center + point.to_vec2() * self.radius
    }

    fn to_artwork(self, point: egui::Pos2) -> egui::Pos2 {
        ((point - self.center) / self.radius).to_pos2()
    }

    fn rect_to_screen(self, rect: egui::Rect) -> egui::Rect {
        egui::Rect::from_min_max(self.to_screen(rect.min), self.to_screen(rect.max))
    }
}

/// The dragged part of a selection: a corner or edge as -1, 0, or 1 per axis.
type Handle = [f32; 2];
const CORNERS: [Handle; 4] = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]];
const EDGES: [Handle; 4] = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];

/// Screen geometry of the current selection, rotated with a single element.
struct SelectionFrame {
    outline: [egui::Pos2; 4],
    handles: Vec<(Handle, egui::Pos2)>,
    rotate: Option<egui::Pos2>,
    /// Center about which the selection rotates.
    pivot: egui::Pos2,
    rotation: f32,
}

enum Grab {
    Resize(Handle),
    Rotate,
}

impl SelectionFrame {
    fn grab_at(&self, pointer: egui::Pos2) -> Option<Grab> {
        if self
            .rotate
            .is_some_and(|knob| knob.distance(pointer) <= HANDLE_REACH + 1.0)
        {
            return Some(Grab::Rotate);
        }
        self.handles
            .iter()
            .find(|(_, position)| position.distance(pointer) <= HANDLE_REACH)
            .map(|(handle, _)| Grab::Resize(*handle))
    }

    fn cursor(&self, grab: &Grab) -> egui::CursorIcon {
        let Grab::Resize(handle) = grab else {
            return egui::CursorIcon::Alias;
        };
        let angle = handle[1].atan2(handle[0]).to_degrees() + self.rotation;
        match (angle / 45.0).round().rem_euclid(4.0) as i32 {
            0 => egui::CursorIcon::ResizeHorizontal,
            1 => egui::CursorIcon::ResizeNwSe,
            2 => egui::CursorIcon::ResizeVertical,
            _ => egui::CursorIcon::ResizeNeSw,
        }
    }
}

impl ButtonStudio {
    pub(super) fn canvas(&mut self, root: &mut Ui) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(CANVAS))
            .show(root, |ui| {
                let full = ui.available_rect_before_wrap();
                let rect = if self.show_rulers {
                    egui::Rect::from_min_max(full.min + Vec2::splat(RULER_SIZE), full.max)
                } else {
                    full
                };
                let response = ui.allocate_rect(rect, Sense::click_and_drag());
                self.navigate(ui, &response);
                let stage = self.stage(rect);

                let painter = ui.painter_at(rect);
                self.paint_artwork(&painter, stage);
                self.edit_on_canvas(ui, &response, &painter, stage);
                if self.show_rulers {
                    self.paint_rulers(ui, full, stage);
                }
                self.canvas_overlays(ui, rect);
            });
    }

    fn fit_radius(rect: egui::Rect) -> f32 {
        // Leaves room around the artwork for handles and guides.
        (rect.width().min(rect.height()) * 0.44).max(80.0)
    }

    fn stage(&self, rect: egui::Rect) -> Stage {
        Stage {
            rect,
            center: rect.center() + self.view.pan,
            radius: Self::fit_radius(rect) * self.view.zoom,
        }
    }

    /// Zooms so that the artwork point under `anchor` stays under it.
    fn zoom_about(&mut self, rect: egui::Rect, anchor: egui::Pos2, zoom: f32) {
        let point = self.stage(rect).to_artwork(anchor).to_vec2();
        self.view.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let radius = Self::fit_radius(rect) * self.view.zoom;
        self.view.pan = anchor - rect.center() - point * radius;
    }

    fn navigate(&mut self, ui: &mut Ui, response: &egui::Response) {
        let rect = response.rect;
        match self.view_request.take() {
            Some(ViewRequest::ZoomIn) => {
                let next = ZOOM_STOPS
                    .into_iter()
                    .find(|stop| *stop > self.view.zoom * 1.01)
                    .unwrap_or(MAX_ZOOM);
                self.zoom_about(rect, rect.center(), next);
            }
            Some(ViewRequest::ZoomOut) => {
                let next = ZOOM_STOPS
                    .into_iter()
                    .rev()
                    .find(|stop| *stop < self.view.zoom * 0.99)
                    .unwrap_or(MIN_ZOOM);
                self.zoom_about(rect, rect.center(), next);
            }
            Some(ViewRequest::ZoomTo(zoom)) => self.zoom_about(rect, rect.center(), zoom),
            Some(ViewRequest::Fit) => self.view = CanvasView::default(),
            Some(ViewRequest::Selection) => {
                let bounds = self
                    .selected_ids
                    .iter()
                    .filter_map(|id| self.design.element(*id))
                    .map(crate::render::normalized_element_bounds)
                    .reduce(|a, b| a.union(b));
                if let Some(bounds) = bounds {
                    let fit = Self::fit_radius(rect);
                    let zoom = (rect.width() * 0.6 / (bounds.width().max(0.01) * fit))
                        .min(rect.height() * 0.6 / (bounds.height().max(0.01) * fit))
                        .clamp(MIN_ZOOM, MAX_ZOOM);
                    self.view.zoom = zoom;
                    self.view.pan = -bounds.center().to_vec2() * fit * zoom;
                }
            }
            None => {}
        }

        if response.contains_pointer()
            && let Some(pointer) = ui.input(|input| input.pointer.hover_pos())
        {
            // Pinch gestures and Cmd/Ctrl + wheel arrive as a zoom, the rest as a scroll.
            let (zoom, scroll) =
                ui.input(|input| (input.zoom_delta(), input.smooth_scroll_delta()));
            if zoom != 1.0 {
                self.zoom_about(rect, pointer, self.view.zoom * zoom);
            } else {
                self.view.pan += scroll;
            }
        }

        let space =
            !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_down(Key::Space));
        self.panning = self.canvas_interaction.is_none()
            && self.marquee_start.is_none()
            && (self.tool == Tool::Hand || space || (self.panning && response.dragged()));
        if response.dragged_by(egui::PointerButton::Middle)
            || (self.panning && response.dragged_by(egui::PointerButton::Primary))
        {
            self.view.pan += response.drag_delta();
        }

        // Never let the artwork leave the canvas entirely.
        let reach = Vec2::splat(Self::fit_radius(rect) * self.view.zoom) + rect.size() / 2.0
            - Vec2::splat(60.0);
        self.view.pan = self.view.pan.clamp(-reach, reach);
    }

    fn paint_artwork(&self, painter: &egui::Painter, stage: Stage) {
        let Stage { center, radius, .. } = stage;
        painter.circle_filled(center, radius + 4.0, Color32::from_black_alpha(28));
        paint_design(painter, center, radius, &self.design, &self.textures);
        if self.show_guides {
            painter.circle_stroke(center, radius, Stroke::new(1.5, BLEED_GUIDE));
            paint_trim_boundary(painter, center, radius, &self.design);
            painter.circle_stroke(
                center,
                self.safe_ratio() * radius,
                Stroke::new(1.5, SAFE_GUIDE),
            );
        }
    }

    /// Radius of the safe area in artwork-radius units.
    fn safe_ratio(&self) -> f32 {
        (self.design.diameter_mm as f32 - 2.0 * SAFE_MARGIN_MM).max(0.0)
            / self.design.artwork_diameter_mm()
    }

    fn selection_frame(&self, stage: Stage) -> Option<SelectionFrame> {
        let frame = |center: egui::Pos2, half: Vec2, rotation: f32, edges: bool| {
            let half = half + Vec2::splat(SELECTION_PADDING);
            let (sin, cos) = rotation.to_radians().sin_cos();
            let place = |x: f32, y: f32| center + vec2(x * cos - y * sin, x * sin + y * cos);
            let mut handles = CORNERS
                .map(|handle| (handle, place(handle[0] * half.x, handle[1] * half.y)))
                .to_vec();
            for handle in EDGES {
                let side = if handle[0] == 0.0 { half.x } else { half.y };
                if edges && side > 22.0 {
                    handles.push((handle, place(handle[0] * half.x, handle[1] * half.y)));
                }
            }
            // At or below the fitted size, keep the handles of oversized artwork in reach.
            if self.view.zoom <= 1.0 {
                let reachable = stage.rect.shrink(8.0);
                for (_, position) in &mut handles {
                    *position = reachable.clamp(*position);
                }
            }
            let above = place(0.0, -half.y - ROTATE_HANDLE_OFFSET);
            let rotate = if stage.rect.shrink(12.0).contains(above) {
                above
            } else {
                place(0.0, half.y + ROTATE_HANDLE_OFFSET)
            };
            SelectionFrame {
                outline: [
                    place(-half.x, -half.y),
                    place(half.x, -half.y),
                    place(half.x, half.y),
                    place(-half.x, half.y),
                ],
                handles,
                rotate: Some(rotate),
                pivot: center,
                rotation,
            }
        };

        if self.selected_ids.len() > 1 {
            let snapshot = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
            let bounds = stage.rect_to_screen(crate::editor::composition_bounds(&snapshot)?);
            let mut frame = frame(bounds.center(), bounds.size() / 2.0, 0.0, false);
            // Matches the pivot used by `editor::rotate_selection`.
            let sum = snapshot.iter().fold(Vec2::ZERO, |sum, element| {
                sum + vec2(element.position[0], element.position[1])
            });
            frame.pivot = stage.to_screen((sum / snapshot.len() as f32).to_pos2());
            return Some(frame);
        }

        let element = self.selected.and_then(|id| self.design.element(id))?;
        let position = stage.to_screen(element.position.into());
        let bounds = stage.rect_to_screen(normalized_unrotated_bounds(element));
        let (sin, cos) = element.rotation.to_radians().sin_cos();
        let offset = bounds.center() - position;
        let center = position
            + vec2(
                offset.x * cos - offset.y * sin,
                offset.x * sin + offset.y * cos,
            );
        let mut frame = frame(
            center,
            bounds.size() / 2.0,
            element.rotation,
            matches!(element.kind, ElementKind::Shape { .. }),
        );
        frame.pivot = position;
        if element.locked || !element.visible {
            frame.handles.clear();
            frame.rotate = None;
        }
        Some(frame)
    }

    /// Topmost object under the pointer. Locked objects are skipped so that a locked
    /// background never gets in the way; they stay selectable in the layer list.
    fn object_at(&self, stage: Stage, pointer: egui::Pos2) -> Option<u64> {
        self.design
            .elements
            .iter()
            .rev()
            .filter(|element| element.visible && !element.locked)
            .find(|element| Self::object_contains(stage, element, pointer))
            .map(|element| element.id)
    }

    fn object_contains(stage: Stage, element: &Element, pointer: egui::Pos2) -> bool {
        let position = stage.to_screen(element.position.into());
        let (sin, cos) = (-element.rotation).to_radians().sin_cos();
        let offset = pointer - position;
        let local = position
            + vec2(
                offset.x * cos - offset.y * sin,
                offset.x * sin + offset.y * cos,
            );
        stage
            .rect_to_screen(normalized_unrotated_bounds(element))
            .expand(4.0)
            .contains(local)
    }

    fn edit_on_canvas(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        stage: Stage,
    ) {
        let modifiers = ui.input(|input| input.modifiers);
        if self.panning {
            response.clone().on_hover_cursor(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        } else {
            self.click_on_canvas(ui, response, stage, modifiers);
            if response.drag_started_by(egui::PointerButton::Primary) {
                let pointer = ui
                    .input(|input| input.pointer.press_origin())
                    .or_else(|| response.interact_pointer_pos());
                if let Some(pointer) = pointer {
                    self.start_drag(stage, pointer, modifiers);
                }
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(pointer) = response.interact_pointer_pos()
            {
                self.continue_drag(painter, stage, pointer, modifiers);
            }
            if response.drag_stopped()
                && let (Some(start), Some(pointer)) =
                    (self.marquee_start.take(), response.interact_pointer_pos())
            {
                self.finish_marquee(stage, egui::Rect::from_two_pos(start, pointer), modifiers);
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            self.canvas_interaction = None;
            self.marquee_start = None;
            self.resize_snapshot.clear();
            self.move_snapshot.clear();
        }

        let frame = self.selection_frame(stage);
        let hover = response.hover_pos();
        self.pointer_mm = hover.map(|pointer| {
            let point = stage.to_artwork(pointer);
            let scale = self.design.artwork_diameter_mm() / 2.0;
            [point.x * scale, point.y * scale]
        });
        if !self.panning
            && !response.dragged()
            && let Some(pointer) = hover
        {
            let object = self.object_at(stage, pointer);
            let grab = frame.as_ref().and_then(|frame| {
                let grab = frame.grab_at(pointer)?;
                Some(frame.cursor(&grab))
            });
            if let Some(id) = object.filter(|id| grab.is_none() && !self.selected_ids.contains(id))
                && let Some(element) = self.design.element(id)
            {
                let bounds = crate::render::normalized_element_bounds(element);
                painter.rect_stroke(
                    stage.rect_to_screen(bounds).expand(2.0),
                    2.0,
                    Stroke::new(1.0, SELECTION),
                    StrokeKind::Outside,
                );
            }
            response
                .clone()
                .on_hover_cursor(match (grab, self.tool, object) {
                    (Some(cursor), _, _) => cursor,
                    (_, Tool::Text, _) => egui::CursorIcon::Text,
                    (_, _, Some(_)) => egui::CursorIcon::Move,
                    _ => egui::CursorIcon::Default,
                });
        }
        if let Some(frame) = frame {
            Self::paint_selection(painter, &frame);
        }
    }

    fn paint_selection(painter: &egui::Painter, frame: &SelectionFrame) {
        // A light halo keeps the outline readable on artwork of any color.
        let halo = Stroke::new(3.0, Color32::from_white_alpha(150));
        let line = Stroke::new(1.5, SELECTION);
        painter.add(egui::Shape::closed_line(frame.outline.to_vec(), halo));
        if frame.handles.is_empty() {
            let mut dashed = frame.outline.to_vec();
            dashed.push(frame.outline[0]);
            painter.extend(egui::Shape::dashed_line(&dashed, line, 5.0, 4.0));
            return;
        }
        painter.add(egui::Shape::closed_line(frame.outline.to_vec(), line));
        if let Some(knob) = frame.rotate {
            let edges = [
                frame.outline[0].lerp(frame.outline[1], 0.5),
                frame.outline[2].lerp(frame.outline[3], 0.5),
            ];
            let from = if edges[0].distance(knob) < edges[1].distance(knob) {
                edges[0]
            } else {
                edges[1]
            };
            painter.line_segment([from, knob], line);
            painter.circle(knob, 5.5, Color32::WHITE, line);
        }
        for (_, position) in &frame.handles {
            let square = egui::Rect::from_center_size(*position, Vec2::splat(9.0));
            painter.rect(square, 2.0, Color32::WHITE, line, StrokeKind::Middle);
        }
    }

    fn click_on_canvas(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        stage: Stage,
        modifiers: egui::Modifiers,
    ) {
        let pointer = response.interact_pointer_pos();
        if response.secondary_clicked()
            && let Some(pointer) = pointer
        {
            let hit = self.object_at(stage, pointer);
            if hit.is_none_or(|id| !self.selected_ids.contains(&id)) {
                self.select_hit(hit, false);
            }
        }
        response.context_menu(|ui| self.object_menu(ui));

        let Some(pointer) = pointer else {
            return;
        };
        if response.double_clicked() {
            let is_text = self
                .object_at(stage, pointer)
                .and_then(|id| self.design.element(id))
                .is_some_and(|element| {
                    matches!(
                        element.kind,
                        ElementKind::Text { .. } | ElementKind::QrCode { .. }
                    )
                });
            self.focus_content = is_text;
        } else if response.clicked() {
            if self.tool == Tool::Text {
                let point = stage.to_artwork(pointer);
                let mut position = [point.x, point.y];
                crate::editor::clamp_position(&mut position);
                let text = self.draft_text.clone();
                self.add_text_layer(&text, Some(position));
            } else {
                self.select_hit(self.object_at(stage, pointer), modifiers.shift);
                self.tool = Tool::Select;
            }
            ui.ctx().request_repaint();
        }
    }

    fn start_drag(&mut self, stage: Stage, pointer: egui::Pos2, modifiers: egui::Modifiers) {
        let grab = self
            .selection_frame(stage)
            .and_then(|frame| Some((frame.grab_at(pointer)?, frame.pivot)));
        if let (Some((grab, pivot)), Some(id)) = (grab, self.selected) {
            self.resize_snapshot = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
            self.canvas_interaction = Some(match grab {
                Grab::Resize(handle) => CanvasInteraction::Resize {
                    id,
                    handle,
                    start_pointer: pointer,
                },
                Grab::Rotate => CanvasInteraction::Rotate {
                    pivot,
                    start_angle: (pointer - pivot).angle(),
                },
            });
            self.history.record(self.design.clone());
            return;
        }

        // Prefer what is already selected, so an object below others can be moved.
        let selected = self.selected_ids.iter().copied().find(|id| {
            self.design.element(*id).is_some_and(|element| {
                element.visible && !element.locked && Self::object_contains(stage, element, pointer)
            })
        });
        let Some(id) = selected.or_else(|| self.object_at(stage, pointer)) else {
            self.marquee_start = Some(pointer);
            return;
        };
        if !self.selected_ids.contains(&id) {
            self.select_hit(Some(id), modifiers.shift);
        }
        self.selected = Some(id);
        self.move_snapshot = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
        self.canvas_interaction = Some(CanvasInteraction::Move {
            start_pointer: pointer,
        });
        self.tool = Tool::Select;
        self.history.record(self.design.clone());
    }

    fn continue_drag(
        &mut self,
        painter: &egui::Painter,
        stage: Stage,
        pointer: egui::Pos2,
        modifiers: egui::Modifiers,
    ) {
        let badge = match self.canvas_interaction {
            None => {
                if let Some(start) = self.marquee_start {
                    let marquee = egui::Rect::from_two_pos(start, pointer);
                    painter.rect(
                        marquee,
                        0.0,
                        SELECTION.gamma_multiply(0.12),
                        Stroke::new(1.0, SELECTION),
                        StrokeKind::Inside,
                    );
                }
                return;
            }
            Some(CanvasInteraction::Move { start_pointer }) => {
                self.move_drag(painter, stage, pointer - start_pointer, modifiers);
                let artwork_mm = self.design.artwork_diameter_mm();
                self.selected
                    .and_then(|id| self.design.element(id))
                    .map(|element| {
                        format!(
                            "X {:.1}  Y {:.1} mm",
                            element.position[0] * artwork_mm / 2.0,
                            element.position[1] * artwork_mm / 2.0
                        )
                    })
            }
            Some(CanvasInteraction::Resize {
                id,
                handle,
                start_pointer,
            }) => {
                let drag = (pointer - start_pointer) / stage.radius;
                self.resize_drag(id, handle, drag, modifiers);
                let artwork_mm = self.design.artwork_diameter_mm();
                let snapshot = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
                let size = if snapshot.len() > 1 {
                    crate::editor::composition_bounds(&snapshot)
                        .map(|bounds| (bounds.width() / 2.0, bounds.height() / 2.0))
                } else {
                    snapshot
                        .first()
                        .map(crate::editor::element_dimensions_ratio)
                };
                size.map(|(width, height)| {
                    format!("{:.1} × {:.1} mm", width * artwork_mm, height * artwork_mm)
                })
            }
            Some(CanvasInteraction::Rotate { pivot, start_angle }) => {
                let mut degrees = ((pointer - pivot).angle() - start_angle).to_degrees();
                // Snap the resulting angle for one object, the turn itself for several.
                let base = match self.resize_snapshot.as_slice() {
                    [only] => only.rotation,
                    _ => 0.0,
                };
                if modifiers.shift {
                    degrees = ((base + degrees) / 15.0).round() * 15.0 - base;
                }
                for original in &self.resize_snapshot {
                    if let Some(element) = self.design.element_mut(original.id) {
                        *element = original.clone();
                    }
                }
                crate::editor::rotate_selection(&mut self.design, &self.selected_ids, degrees);
                let shown = (base + degrees + 180.0).rem_euclid(360.0) - 180.0;
                Some(format!("{shown:.0}°"))
            }
        };
        if let Some(text) = badge {
            let galley =
                painter.layout_no_wrap(text, egui::FontId::proportional(12.0), Color32::WHITE);
            let bounds = egui::Rect::from_min_size(
                pointer + vec2(16.0, 18.0),
                galley.size() + vec2(14.0, 8.0),
            );
            painter.rect_filled(bounds, 5.0, INK);
            painter.galley(bounds.min + vec2(7.0, 4.0), galley, Color32::WHITE);
        }
    }

    fn resize_drag(&mut self, id: u64, handle: Handle, drag: Vec2, modifiers: egui::Modifiers) {
        let single = self.resize_snapshot.len() == 1;
        if single && let Some(original) = self.resize_snapshot.first() {
            let next = crate::editor::resize_by_handle(
                original,
                handle,
                [drag.x, drag.y],
                modifiers.shift,
                modifiers.alt,
            );
            if let Some(element) = self.design.element_mut(id) {
                *element = next;
            }
            return;
        }
        let Some(bounds) = crate::editor::composition_bounds(&self.resize_snapshot) else {
            return;
        };
        let diagonal = vec2(handle[0] * bounds.width(), handle[1] * bounds.height());
        let reach = if modifiers.alt { 2.0 } else { 1.0 };
        let factor = 1.0 + reach * drag.dot(diagonal) / diagonal.length_sq().max(1e-8);
        crate::editor::resize_from_snapshot(
            &mut self.design,
            &self.resize_snapshot,
            factor.max(0.001),
        );
        if modifiers.alt {
            return;
        }
        // Scaling happens about the center; shift back to pin the opposite corner.
        let resized = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
        if let Some(after) = crate::editor::composition_bounds(&resized) {
            let corner = |rect: egui::Rect| {
                rect.center() - vec2(handle[0] * rect.width(), handle[1] * rect.height()) / 2.0
            };
            let delta = corner(bounds) - corner(after);
            crate::editor::move_selection(&mut self.design, &self.selected_ids, [delta.x, delta.y]);
        }
    }

    fn move_drag(
        &mut self,
        painter: &egui::Painter,
        stage: Stage,
        drag: Vec2,
        modifiers: egui::Modifiers,
    ) {
        let mut delta = drag / stage.radius;
        let (mut free_x, mut free_y) = (true, true);
        if modifiers.shift {
            if delta.x.abs() >= delta.y.abs() {
                delta.y = 0.0;
                free_y = false;
            } else {
                delta.x = 0.0;
                free_x = false;
            }
        }
        crate::editor::move_selection_from_snapshot(
            &mut self.design,
            &self.move_snapshot,
            [delta.x, delta.y],
        );
        if !self.snapping_enabled || modifiers.alt {
            return;
        }

        let moving = crate::editor::resize_snapshot(&self.design, &self.selected_ids);
        let Some(bounds) = crate::editor::composition_bounds(&moving) else {
            return;
        };
        let (trim, safe) = (self.design.trim_ratio(), self.safe_ratio());
        let mut xs = vec![0.0, -1.0, 1.0, -trim, trim, -safe, safe];
        let mut ys = xs.clone();
        for other in self
            .design
            .elements
            .iter()
            .filter(|other| other.visible && !self.selected_ids.contains(&other.id))
        {
            let other = crate::render::normalized_element_bounds(other);
            xs.extend([other.left(), other.center().x, other.right()]);
            ys.extend([other.top(), other.center().y, other.bottom()]);
        }
        let tolerance = SNAP_TOLERANCE_POINTS / stage.radius;
        let snap = |free: bool, range: egui::Rangef, targets: &[f32]| {
            free.then(|| {
                crate::editor::snap_bounds_axis(
                    range.min,
                    range.center(),
                    range.max,
                    targets,
                    tolerance,
                )
            })
            .flatten()
        };
        let snap_x = snap(free_x, bounds.x_range(), &xs);
        let snap_y = snap(free_y, bounds.y_range(), &ys);
        crate::editor::move_selection(
            &mut self.design,
            &self.selected_ids,
            [
                snap_x.map_or(0.0, |(delta, _)| delta),
                snap_y.map_or(0.0, |(delta, _)| delta),
            ],
        );
        let line = Stroke::new(2.0, SNAP_GUIDE);
        if let Some((_, guide)) = snap_x {
            painter.vline(
                stage.center.x + guide * stage.radius,
                stage.rect.y_range(),
                line,
            );
        }
        if let Some((_, guide)) = snap_y {
            painter.hline(
                stage.rect.x_range(),
                stage.center.y + guide * stage.radius,
                line,
            );
        }
    }

    fn finish_marquee(&mut self, stage: Stage, marquee: egui::Rect, modifiers: egui::Modifiers) {
        let mut ids = if modifiers.shift {
            self.selected_ids.clone()
        } else {
            Vec::new()
        };
        ids.extend(
            self.design
                .elements
                .iter()
                .filter(|element| {
                    element.visible
                        && !element.locked
                        && stage
                            .rect_to_screen(crate::render::normalized_element_bounds(element))
                            .intersects(marquee)
                })
                .map(|element| element.id),
        );
        self.selected_ids = crate::editor::selection_ids(&self.design, &ids);
        self.selected = self.selected_ids.last().copied();
        self.tool = Tool::Select;
    }

    /// Millimeter rulers measured from the center of the button.
    fn paint_rulers(&self, ui: &Ui, full: egui::Rect, stage: Stage) {
        let painter = ui.painter_at(full);
        let top = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), stage.rect.top()));
        let left = egui::Rect::from_min_max(full.min, egui::pos2(stage.rect.left(), full.bottom()));
        for ruler in [top, left] {
            painter.rect_filled(ruler, 0.0, SURFACE);
        }

        let selected = crate::editor::composition_bounds(
            &self
                .selected_ids
                .iter()
                .filter_map(|id| self.design.element(*id).cloned())
                .collect::<Vec<_>>(),
        )
        .map(|bounds| stage.rect_to_screen(bounds));
        if let Some(bounds) = selected {
            let tint = SELECTION.gamma_multiply(0.22);
            painter.with_clip_rect(top).rect_filled(
                egui::Rect::from_x_y_ranges(bounds.x_range(), top.y_range()),
                0.0,
                tint,
            );
            painter.with_clip_rect(left).rect_filled(
                egui::Rect::from_x_y_ranges(left.x_range(), bounds.y_range()),
                0.0,
                tint,
            );
        }

        let points_per_mm = stage.radius * 2.0 / self.design.artwork_diameter_mm();
        let step = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0]
            .into_iter()
            .find(|step| step * points_per_mm >= 46.0)
            .unwrap_or(100.0);
        let minor = step / 5.0;
        let font = egui::FontId::proportional(9.5);
        let tick = Stroke::new(1.0, Color32::from_gray(165));
        let label = |index: i32| {
            let value = index as f32 / 5.0 * step;
            if step < 1.0 {
                format!("{value:.1}")
            } else {
                format!("{value:.0}")
            }
        };
        for (ruler, horizontal) in [(top, true), (left, false)] {
            let clip = egui::Rect::from_min_max(
                if horizontal {
                    egui::pos2(stage.rect.left(), ruler.top())
                } else {
                    egui::pos2(ruler.left(), stage.rect.top())
                },
                ruler.max,
            );
            let painter = painter.with_clip_rect(clip);
            let (from, to, origin) = if horizontal {
                (clip.left(), clip.right(), stage.center.x)
            } else {
                (clip.top(), clip.bottom(), stage.center.y)
            };
            let first = ((from - origin) / points_per_mm / minor).floor() as i32 - 5;
            let last = ((to - origin) / points_per_mm / minor).ceil() as i32;
            for index in first..=last {
                let at = origin + index as f32 * minor * points_per_mm;
                let major = index % 5 == 0;
                let length = if major { RULER_SIZE } else { 5.0 };
                if horizontal {
                    painter.vline(at, clip.bottom() - length..=clip.bottom(), tick);
                } else {
                    painter.hline(clip.right() - length..=clip.right(), at, tick);
                }
                if major {
                    let position = if horizontal {
                        egui::pos2(at + 3.0, clip.top() + 1.0)
                    } else {
                        egui::pos2(clip.left() + 2.0, at + 1.0)
                    };
                    painter.text(
                        position,
                        egui::Align2::LEFT_TOP,
                        label(index),
                        font.clone(),
                        MUTED,
                    );
                }
            }
            if let Some(pointer) = ui.input(|input| input.pointer.hover_pos())
                && stage.rect.contains(pointer)
            {
                let marker = Stroke::new(1.0, ACCENT);
                if horizontal {
                    painter.vline(pointer.x, clip.y_range(), marker);
                } else {
                    painter.hline(clip.x_range(), pointer.y, marker);
                }
            }
        }
        let corner = egui::Rect::from_min_max(full.min, stage.rect.min);
        painter.rect_filled(corner, 0.0, SURFACE);
        painter.text(
            corner.center(),
            egui::Align2::CENTER_CENTER,
            "mm",
            egui::FontId::proportional(9.0),
            MUTED,
        );
        let edge = Stroke::new(1.0, HAIRLINE);
        painter.hline(full.x_range(), stage.rect.top() - 0.5, edge);
        painter.vline(stage.rect.left() - 0.5, full.y_range(), edge);
    }

    /// Controls that float above the artwork: zoom, tool options, and the preview.
    fn canvas_overlays(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let context = ui.ctx().clone();
        let floating = || {
            Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0, HAIRLINE))
                .corner_radius(9.0)
                .shadow(egui::Shadow {
                    offset: [0, 2],
                    blur: 10,
                    spread: 0,
                    color: Color32::from_black_alpha(30),
                })
        };

        egui::Area::new(egui::Id::new("zoom-controls"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(rect.left_bottom() + vec2(12.0, -12.0))
            .show(&context, |ui| {
                floating().inner_margin(4.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let zoom = self.view.zoom;
                        let hint = format!("Zoom out ({})", keys(true, false, "−"));
                        if icon_button_labeled(ui, "zoom-out", "Zoom out", &hint, zoom > MIN_ZOOM)
                            .clicked()
                        {
                            self.view_request = Some(ViewRequest::ZoomOut);
                        }
                        let percent = Button::new(format!("{:.0}%", zoom * 100.0))
                            .frame(false)
                            .min_size(vec2(52.0, 30.0));
                        egui::containers::menu::MenuButton::from_button(percent)
                            .ui(ui, |ui| self.zoom_menu(ui))
                            .0
                            .on_hover_text("Choose a zoom level");
                        let hint = format!("Zoom in ({})", keys(true, false, "+"));
                        if icon_button_labeled(ui, "zoom-in", "Zoom in", &hint, zoom < MAX_ZOOM)
                            .clicked()
                        {
                            self.view_request = Some(ViewRequest::ZoomIn);
                        }
                        ui.separator();
                        let fit = Button::new(icon_text("maximize", "Fit"))
                            .frame(false)
                            .min_size(vec2(52.0, 30.0));
                        if ui
                            .add(fit)
                            .on_hover_text(format!(
                                "Show the whole button ({})",
                                keys(true, false, "0")
                            ))
                            .clicked()
                        {
                            self.view_request = Some(ViewRequest::Fit);
                        }
                    });
                });
            });

        if matches!(
            self.tool,
            Tool::Text | Tool::Shape | Tool::QrCode | Tool::Series
        ) {
            egui::Area::new(egui::Id::new("tool-options"))
                .order(egui::Order::Middle)
                .fixed_pos(rect.left_top() + vec2(12.0, 12.0))
                .show(&context, |ui| {
                    floating().inner_margin(14.0).show(ui, |ui| {
                        ui.set_width(256.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(self.tool.title()).font(display_font(14.0)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "x", "Close tool options", true).clicked() {
                                    self.tool = Tool::Select;
                                }
                            });
                        });
                        match self.tool {
                            Tool::Text => self.text_controls(ui),
                            Tool::Shape => self.shape_controls(ui),
                            Tool::QrCode => self.qr_code_controls(ui),
                            Tool::Series => self.series_controls(ui),
                            _ => {}
                        }
                    });
                });
        }

        if self.show_preview {
            egui::Area::new(egui::Id::new("product-preview"))
                .order(egui::Order::Middle)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(rect.right_bottom() + vec2(-12.0, -12.0))
                .show(&context, |ui| {
                    floating().inner_margin(6.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let size = Vec2::splat(116.0);
                        let (preview, _) = ui.allocate_exact_size(size, Sense::hover());
                        paint_preview(ui.painter(), preview, &self.design, &self.textures);
                        ui.vertical_centered(|ui| {
                            ui.set_max_width(size.x);
                            ui.label(RichText::new("Finished button").size(11.0).color(MUTED));
                        });
                        let close = egui::Rect::from_min_size(
                            preview.right_top() + vec2(-24.0, 2.0),
                            Vec2::splat(22.0),
                        );
                        let button = Button::new(RichText::new(icon("x")).size(13.0)).frame(false);
                        if ui
                            .put(close, button)
                            .on_hover_text("Hide preview (View menu shows it again)")
                            .clicked()
                        {
                            self.show_preview = false;
                        }
                    });
                });
        }

        if context.input(|input| !input.raw.hovered_files.is_empty()) {
            let painter = context.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop-target"),
            ));
            painter.rect(
                rect.shrink(6.0),
                10.0,
                SELECTION.gamma_multiply(0.15),
                Stroke::new(2.0, SELECTION),
                StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop to add to your button",
                display_font(20.0),
                INK,
            );
        }
    }

    pub(super) fn zoom_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(200.0);
        if menu_item(ui, "Fit whole button", &keys(true, false, "0"), true) {
            self.view_request = Some(ViewRequest::Fit);
        }
        if menu_item(
            ui,
            "Zoom to selection",
            &keys(true, false, "2"),
            self.selected.is_some(),
        ) {
            self.view_request = Some(ViewRequest::Selection);
        }
        ui.separator();
        for zoom in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
            if menu_item(ui, &format!("{:.0}%", zoom * 100.0), "", true) {
                self.view_request = Some(ViewRequest::ZoomTo(zoom));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(half: Vec2) -> SelectionFrame {
        SelectionFrame {
            outline: [egui::Pos2::ZERO; 4],
            handles: CORNERS
                .map(|handle| {
                    let offset = vec2(handle[0] * half.x, handle[1] * half.y);
                    (handle, egui::pos2(100.0, 100.0) + offset)
                })
                .to_vec(),
            rotate: Some(egui::pos2(100.0, 20.0)),
            pivot: egui::pos2(100.0, 100.0),
            rotation: 0.0,
        }
    }

    #[test]
    fn handles_are_grabbed_near_corners_only() {
        let frame = frame(vec2(50.0, 30.0));
        assert!(matches!(
            frame.grab_at(egui::pos2(53.0, 72.0)),
            Some(Grab::Resize([-1.0, -1.0]))
        ));
        assert!(matches!(
            frame.grab_at(egui::pos2(100.0, 24.0)),
            Some(Grab::Rotate)
        ));
        assert!(frame.grab_at(egui::pos2(100.0, 100.0)).is_none());
    }

    #[test]
    fn resize_cursor_follows_the_rotation_of_the_object() {
        let mut frame = frame(vec2(50.0, 50.0));
        let corner = Grab::Resize([1.0, 1.0]);
        assert_eq!(frame.cursor(&corner), egui::CursorIcon::ResizeNwSe);
        frame.rotation = 90.0;
        assert_eq!(frame.cursor(&corner), egui::CursorIcon::ResizeNeSw);
        frame.rotation = 45.0;
        assert_eq!(frame.cursor(&corner), egui::CursorIcon::ResizeVertical);
    }
}
