//! Shared OpenSCAD source editor and native workbench.
mod fold;
mod highlight;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod parameter;
pub use parameter::{
    field as parameter_field, parameter_list, readable as parameter_label, source as parameter_source,
};
mod search;
mod typing;
use egui::{
    Key, Modifiers, TextEdit, Ui,
    text::{CCursor, CCursorRange},
};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{EditorModel, Icon, Workbench, model_files, shell};
use scad_engine::MemoryFiles;
use scad_language::{CompletionList, Language};
use std::ops::Range;

pub struct PrintPart {
    pub name: String,
    pub source: u64,
    pub version: u64,
    pub geometry: std::sync::Arc<scad_engine::Geometry>,
}

#[derive(Default)]
pub struct SourceEditor {
    source: String,
    document: u64,
    focus_requested: bool,
    before_edit: Vec<String>,
    cursor: usize,
    find: bool,
    search: search::Search,
    typing: typing::Typing,
    folds: fold::Folds,
    suggestions: CompletionList,
    requested_completion: bool,
    message: String,
    selection: Option<Range<usize>>,
}

impl SourceEditor {
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Start an independent undo history for each document, including external reloads.
    pub fn load(&mut self, source: String) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        *self = Self {
            typing: typing::Typing::new(&source),
            source,
            document: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u64,
            ..Default::default()
        };
    }

    /// Apply a control edit without resetting the document's text undo history.
    pub fn update_source(&mut self, source: String) {
        self.suggestions = Default::default();
        self.selection = None;
        // Coalesce changes while the code pane is hidden.
        let old = std::mem::replace(&mut self.source, source);
        if self.before_edit.is_empty() {
            self.before_edit.push(old);
        }
    }

    fn select_bytes(&mut self, range: Range<usize>) {
        let start = self.source[..range.start].chars().count();
        self.selection = Some(start..start + self.source[range].chars().count());
    }

    fn byte_offset(&self) -> usize {
        self.source.char_indices().nth(self.cursor).map_or(self.source.len(), |(offset, _)| offset)
    }

    fn complete(&mut self) {
        let mut files = MemoryFiles::default();
        files.insert("main.scad", self.source.as_bytes().to_vec());
        self.suggestions = Language::default().complete(&files, "main.scad", self.byte_offset(), true);
        if self.suggestions.items.is_empty() {
            self.message = "No suggestions".into();
        }
    }

    fn accept(&mut self, label: &str) {
        let list = std::mem::take(&mut self.suggestions);
        self.source.replace_range(list.from..list.to, label);
        let end = list.from + label.len();
        self.select_bytes(end..end);
    }

    fn format(&mut self) {
        self.suggestions = Default::default();
        match scad_format::format(&self.source) {
            Ok(edits) => {
                self.source = scad_format::apply(&self.source, &edits);
                self.message.clear();
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// Returns true when the source changed during this frame.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let changed = self.show_with(ui, 13., false, true, |_| {});
        if std::mem::take(&mut self.requested_completion) {
            self.complete();
            ui.ctx().request_repaint();
        }
        changed
    }
    fn show_with(
        &mut self,
        ui: &mut Ui,
        size: f32,
        wrap: bool,
        code: bool,
        inspect: impl FnOnce(&egui::text_edit::TextEditOutput),
    ) -> bool {
        let id = ui.make_persistent_id(("scad-source", self.document));
        if std::mem::take(&mut self.focus_requested) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        if code {
            self.folds.refresh(&self.source);
            if focused && self.selection.is_none() {
                self.fold_keys(ui, id);
            }
        }
        let mut changed = self.linked_input(ui, id);
        self.typing.typed = false;
        if code && focused && !changed && self.selection.is_none() {
            changed = self.type_code(ui, id);
        }
        let mut focus_query = false;
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.find, "Find").clicked() {
                self.find = !self.find;
                focus_query = self.find;
            }
            if ui.button("Format").on_hover_text("Shift+Alt+F").clicked()
                || focused && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT | Modifiers::ALT, Key::F))
            {
                let original = self.source.clone();
                self.format();
                changed |= self.source != original;
            }
            if ui.button("Complete").on_hover_text("Ctrl+Space").clicked()
                || focused && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space))
            {
                self.requested_completion = true;
                ui.memory_mut(|m| m.request_focus(id));
            }
        });
        changed |= self.search_panel(ui, id, focus_query);
        if !self.before_edit.is_empty() {
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let mut history = state.undoer();
            for previous in self.before_edit.drain(..) {
                history.add_undo(&(egui::text::CCursorRange::one(CCursor::new(self.cursor)), previous));
            }
            state.set_undoer(history);
            state.store(ui.ctx(), id);
        }
        if changed || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.suggestions = Default::default();
        }
        if !self.suggestions.items.is_empty() {
            let mut chosen = None;
            ui.horizontal_wrapped(|ui| {
                for item in self.suggestions.items.iter().take(8) {
                    if ui.button(&item.label).on_hover_text(&item.description).clicked() {
                        chosen = Some(item.label.clone());
                    }
                }
            });
            if let Some(label) = chosen {
                self.accept(&label);
                changed = true;
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let caption = ui.small("SCAD source");
        let selection = self.selection.take();
        if code {
            self.folds.refresh(&self.source);
            if let Some(s) = &selection {
                self.folds.reveal(s.clone());
            }
        }
        let caret = if focused && code {
            egui::text_edit::TextEditState::load(ui.ctx(), id)
                .and_then(|s| s.cursor.char_range())
                .filter(|r| r.is_empty())
                .map(|r| usize::from(r.primary.index))
        } else {
            None
        };
        let lines = self.source.as_bytes().iter().filter(|&&byte| byte == b'\n').count() + 1;
        let mut toggle = None;
        let space = if code { 16. } else { 0. };
        let width = space + 14. + size * 0.68 * lines.to_string().len().max(2) as f32;
        ui.horizontal_top(|ui| {
            let (gutter, painter) = ui.allocate_painter(egui::vec2(width, ui.available_height()), egui::Sense::hover());
            let mut markers = vec![];
            let bounds = gutter.rect;
            painter.rect_filled(bounds, 0., ui.visuals().extreme_bg_color);
            egui::ScrollArea::new([!wrap, true]).auto_shrink([false, false]).show(ui, |ui| {
                let mut output = TextEdit::multiline(&mut self.source)
                    .id(id)
                    .code_editor()
                    .font(egui::FontId::monospace(size))
                    .desired_rows(((ui.available_height() - 14.) / (size * 1.15)).max(5.) as usize)
                    .desired_width(ui.available_width())
                    .layouter(&mut |ui, buf, width| {
                        if code {
                            self.folds.refresh(buf.as_str());
                        }
                        highlight::layout(
                            ui,
                            buf,
                            wrap.then_some(width),
                            size,
                            &self.folds,
                            if self.find { self.search.marks(buf.as_str()) } else { &[] },
                            caret,
                        )
                    })
                    .show(ui);
                let y = output.galley_pos.y;
                let rows = &output.galley.rows;
                let active = output.cursor_range.map(|r| output.galley.pos_from_cursor(r.primary).center().y);
                let first = rows.partition_point(|row| y + row.rect().bottom() < bounds.top());
                let mut line =
                    if wrap { rows[..first].iter().filter(|row| row.ends_with_newline).count() } else { first };
                if first > 0 && !rows[first - 1].ends_with_newline {
                    line += 1;
                }
                for (i, row) in rows.iter().enumerate().skip(first) {
                    if y + row.pos.y > bounds.bottom() {
                        break;
                    }
                    if active.is_some_and(|y| row.rect().y_range().contains(y)) {
                        let top = y + row.rect().top();
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(bounds.left(), top),
                            egui::vec2(bounds.width(), row.rect().height()),
                        );
                        painter.rect_filled(rect, 0., ui.visuals().selection.bg_fill.gamma_multiply(0.48));
                    }
                    if i > 0 && !rows[i - 1].ends_with_newline {
                        continue;
                    }
                    let number = self.folds.line(line);
                    line += 1;
                    if code && let Some(closed) = self.folds.marker(number) {
                        let center = egui::pos2(bounds.right() - space * 0.5, y + row.rect().center().y);
                        let rect = egui::Rect::from_center_size(center, egui::vec2(space, row.rect().height()))
                            .intersect(bounds);
                        markers.push((number, closed, rect, center));
                    }
                    painter.text(
                        egui::pos2(bounds.right() - space - 6., y + row.rect().center().y),
                        egui::Align2::RIGHT_CENTER,
                        (number + 1).to_string(),
                        egui::FontId::monospace(size),
                        ui.visuals().weak_text_color(),
                    );
                }
                inspect(&output);
                let response = output.response.response.labelled_by(caption.id);
                if response.changed() {
                    self.message.clear();
                    self.suggestions = Default::default();
                    changed = true;
                }
                if let Some(selection) = selection {
                    let range = CCursorRange::two(CCursor::new(selection.start), CCursor::new(selection.end));
                    output.state.cursor.set_char_range(Some(range));
                    output.state.store(ui.ctx(), id);
                    if !self.search.keep_focus {
                        response.request_focus();
                    }
                    self.cursor = selection.end;
                    let pos = output.galley.pos_from_cursor(range.primary).translate(output.galley_pos.to_vec2());
                    ui.scroll_to_rect(pos, Some(egui::Align::Center));
                } else if let Some(range) = output.cursor_range {
                    self.cursor = range.primary.index.into();
                    if self.folds.reveal(self.cursor..self.cursor) {
                        ui.ctx().request_repaint();
                    }
                }
            });
            for (number, closed, rect, center) in markers {
                let response = ui
                    .interact(rect, id.with(("fold", number)), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if closed { "Unfold code" } else { "Fold code" });
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("{} line {}", if closed { "Unfold" } else { "Fold" }, number + 1),
                    )
                });
                if response.clicked() {
                    toggle = Some((number, !closed));
                }
                let color = if response.hovered() { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
                let points = if closed { [(-2., -4.), (2., 0.), (-2., 4.)] } else { [(-4., -2.), (0., 2.), (4., -2.)] };
                painter.add(egui::Shape::line(
                    points.map(|(x, y)| center + egui::vec2(x, y)).to_vec(),
                    egui::Stroke::new(1.4, color),
                ));
            }
        });
        if let Some((line, closed)) = toggle {
            self.set_fold(Some(line), closed);
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_completion_respect_unicode_offsets() {
        let mut editor = SourceEditor::default();
        editor.load("// 直径\ncyl".into());
        editor.select_bytes(3..9);
        assert_eq!(editor.selection, Some(3..5));
        editor.cursor = editor.source.chars().count();
        editor.complete();
        assert!(editor.suggestions.items.iter().any(|i| i.label == "cylinder"));
        editor.accept("cylinder");
        assert_eq!(editor.source(), "// 直径\ncylinder");
    }

    #[test]
    fn format_invalidates_completion_offsets() {
        let mut editor = SourceEditor::default();
        editor.load("cube(  1 );\ncyl".into());
        editor.cursor = editor.source.chars().count();
        editor.complete();
        assert!(!editor.suggestions.items.is_empty());
        editor.format();
        assert!(editor.suggestions.items.is_empty());
    }

    #[test]
    fn malformed_source_survives_format_and_reload_clears_drafts() {
        let mut editor = SourceEditor::default();
        editor.load("cube(".into());
        editor.format();
        assert_eq!(editor.source(), "cube(");
        assert!(!editor.message.is_empty());
        let first = editor.document;
        editor.load("cube( 1 );".into());
        assert_ne!(editor.document, first);
        editor.format();
        assert_eq!(editor.source().trim(), "cube(1);");
        assert!(editor.message.is_empty());
    }
}
