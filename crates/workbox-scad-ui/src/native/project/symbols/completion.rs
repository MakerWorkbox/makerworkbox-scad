//! Complete at the caret using the active draft and its actual include paths.
use super::*;
use scad_language::{CompletionList, Kind};
use std::ops::Range;

impl Query {
    fn completions(&self, explicit: bool) -> CompletionList {
        let folder = libraries::root();
        let files = libraries::Files { base: &assist::Drafts(self), folder: folder.as_deref() };
        Language::default().complete(&files, &self.path, self.offset, explicit)
    }
}

struct Fields {
    text: String,
    spans: Vec<Range<usize>>,
    active: usize,
}
impl Fields {
    fn insert(editor: &mut SourceEditor, list: &CompletionList, index: usize) -> Option<Self> {
        let item = list.items.get(index)?;
        let mut rest = item.snippet.as_deref().unwrap_or(&item.label);
        let mut text = String::new();
        let mut spans = vec![];
        while let Some((prefix, tail)) = rest.split_once("${") {
            let Some((value, after)) = tail.split_once('}') else { break };
            text.push_str(prefix);
            let start = list.from + text.len();
            text.push_str(value);
            spans.push(start..start + value.len());
            rest = after;
        }
        text.push_str(rest);
        editor.before_edit.push(editor.source.clone());
        editor.source.replace_range(list.from..list.to, &text);
        let end = list.from + text.len();
        editor.select_bytes(spans.first().cloned().unwrap_or(end..end));
        editor.message.clear();
        (spans.len() > 1).then(|| Self { text: editor.source.clone(), spans, active: 0 })
    }
    fn track(&mut self, editor: &SourceEditor) -> bool {
        let range = self.spans[self.active].clone();
        let now = editor.source();
        let delta = now.len() as isize - self.text.len() as isize;
        if !now.starts_with(&self.text[..range.start])
            || !now.ends_with(&self.text[range.end..])
            || !(range.start..=range.end.saturating_add_signed(delta)).contains(&editor.byte_offset())
        {
            return false;
        }
        self.spans[self.active].end = self.spans[self.active].end.saturating_add_signed(delta);
        for span in &mut self.spans[self.active + 1..] {
            span.start = span.start.saturating_add_signed(delta);
            span.end = span.end.saturating_add_signed(delta);
        }
        self.text.clone_from(&editor.source);
        true
    }
}

#[derive(Default)]
pub(in crate::native) struct Menu {
    document: u64,
    generation: u64,
    original: Option<String>,
    due: Option<(Instant, bool)>,
    worker: Option<mpsc::Receiver<(u64, bool, CompletionList)>>,
    items: CompletionList,
    selected: usize,
    reveal: bool,
    fields: Option<Fields>,
    bounds: Option<egui::Rect>,
}
impl Menu {
    pub(in crate::native) fn visible(&self) -> bool {
        !self.items.items.is_empty()
    }
    fn close(&mut self) {
        self.due = None;
        self.original = None;
        self.generation = self.generation.wrapping_add(1);
        self.items = Default::default();
        self.selected = 0;
        self.reveal = true;
        self.bounds = None;
    }
    fn poll(&mut self, ctx: &egui::Context, ws: &mut Workspace) {
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok((generation, explicit, list)) if generation == self.generation => {
                    let editor = &mut ws.current_mut().editor;
                    editor.message =
                        if explicit && list.items.is_empty() { "No suggestions".into() } else { String::new() };
                    if list.items.is_empty() {
                        self.original = None;
                    }
                    self.items = list;
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => {}
            }
            self.worker = None;
        }
        let Some((due, explicit)) = self.due else { return };
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.due = None;
        let Ok(query) = Query::new(ws) else { return };
        self.original = Some(ws.current().editor.source.clone());
        let generation = self.generation;
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((generation, explicit, query.completions(explicit)));
            repaint.request_repaint();
        });
    }
    fn popup(&mut self, ui: &Ui, caret: egui::Rect) -> Option<usize> {
        let mut chosen = None;
        let area = egui::Area::new(ui.make_persistent_id("scad-completion"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(caret.left_bottom() + egui::vec2(0., 3.))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(315.);
                    egui::ScrollArea::vertical().max_height(186.).show(ui, |ui| {
                        for (index, item) in self.items.items.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if item.kind == Kind::Color
                                    && let Ok(color) = egui::Color32::from_hex(&item.detail)
                                {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(13., 13.), egui::Sense::hover());
                                    ui.painter().rect_filled(r, 2., color);
                                }
                                let row = ui.selectable_label(
                                    index == self.selected,
                                    egui::RichText::new(&item.label).monospace(),
                                );
                                if index == self.selected && self.reveal {
                                    row.scroll_to_me(None);
                                    self.reveal = false;
                                }
                                if row.clicked() {
                                    chosen = Some(index);
                                }
                                if item.kind == Kind::Color || item.kind == Kind::Parameter {
                                    ui.weak(&item.detail);
                                }
                            });
                        }
                    });
                    let item = &self.items.items[self.selected];
                    if !item.detail.is_empty() && item.kind != Kind::Color {
                        ui.separator();
                        ui.monospace(&item.detail);
                    }
                    if !item.description.is_empty() {
                        ui.add(egui::Label::new(&item.description).wrap());
                    }
                });
            });
        self.bounds = Some(area.response.rect);
        chosen
    }

    pub(in crate::native) fn editor(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        size: f32,
        wrap: bool,
        enabled: bool,
    ) -> (bool, bool, assist::Anchor) {
        let editor = &mut ws.current_mut().editor;
        let id = ui.make_persistent_id(("scad-source", editor.document));
        let focused = ui.memory(|m| m.has_focus(id));
        let pointer =
            self.bounds.is_some_and(|b| ui.input(|i| i.pointer.interact_pos().is_some_and(|p| b.contains(p))));
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        if !enabled
            || escape
            || self.document != editor.document
            || self.original.as_ref().is_some_and(|text| text != editor.source())
            || (editor.selection.is_some() && self.fields.is_none())
            || (!focused && !pointer)
        {
            self.close();
            self.fields = None;
            self.document = editor.document;
        }
        if self.fields.as_ref().is_some_and(|f| f.text != editor.source()) {
            self.fields = None;
        }
        let press = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let mut accepted = false;
        if focused && self.visible() {
            let n = self.items.items.len();
            if press(Key::ArrowDown) {
                self.reveal = true;
                self.selected = (self.selected + 1) % n;
            }
            if press(Key::ArrowUp) {
                self.reveal = true;
                self.selected = (self.selected + n - 1) % n;
            }
            if press(Key::Enter) || press(Key::Tab) {
                self.fields = Fields::insert(editor, &self.items, self.selected);
                self.close();
                accepted = true;
            }
        } else if focused && let Some(fields) = &mut self.fields {
            if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
                fields.active = fields.active.saturating_sub(1);
                editor.select_bytes(fields.spans[fields.active].clone());
            } else if fields.active + 1 < fields.spans.len() && press(Key::Tab) {
                fields.active += 1;
                editor.select_bytes(fields.spans[fields.active].clone());
            }
        }
        let before = editor.cursor;
        let mut anchor = None;
        let changed = editor.show_with(ui, size, wrap, enabled, |out| anchor = Some(assist::Anchor::new(out)));
        let anchor = anchor.unwrap();
        let moved = before != editor.cursor && ui.memory(|m| m.has_focus(id));
        let explicit = std::mem::take(&mut editor.requested_completion);
        if (changed || moved) && self.fields.as_mut().is_some_and(|fields| !fields.track(editor)) {
            self.fields = None;
        }
        if changed || moved || explicit {
            self.close();
        }
        let typed =
            editor.typing.typed || changed && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_))));
        if enabled && !escape && (explicit || typed && anchor.caret.is_some()) {
            self.due = Some((Instant::now() + Duration::from_millis(if explicit { 0 } else { 60 }), explicit));
        }
        if enabled {
            self.poll(ui.ctx(), ws);
        }
        if self.visible() {
            if let Some(caret) = anchor.caret.or_else(|| {
                pointer
                    .then_some(self.bounds?)
                    .map(|r| egui::Rect::from_min_size(r.left_top() - egui::vec2(0., 3.), egui::Vec2::ZERO))
            }) {
                if let Some(index) = self.popup(ui, caret) {
                    self.fields = Fields::insert(&mut ws.current_mut().editor, &self.items, index);
                    accepted = true;
                    self.close();
                    ui.ctx().request_repaint();
                }
            } else {
                self.close();
            }
        }
        (changed || accepted, moved, anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;
    fn frame(w: &mut Workbench, ctx: &egui::Context, events: Vec<Event>) {
        ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 540.))),
                ..Default::default()
            },
            |ui| {
                w.completion.editor(ui, &mut w.workspace, 13., false, true);
            },
        )
        .textures_delta
        .clear();
    }
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, modifiers, physical_key: None, pressed: true, repeat: false }
    }
    fn wait(w: &mut Workbench, ctx: &egui::Context) {
        for _ in 0..100 {
            frame(w, ctx, vec![]);
            if w.completion.visible() {
                return;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("missing completions at {:?}", w.workspace.current().editor.source());
    }
    #[test]
    fn tab_accepts_and_tracks_resized_fields() {
        let ctx = egui::Context::default();
        let prefix = "// 直径\n";
        let mut w = Workbench::with_starter(ctx.clone(), prefix.into());
        w.workspace.current_mut().editor.select_bytes(prefix.len()..prefix.len());
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![Event::Text("cyl".into())]);
        wait(&mut w, &ctx);
        assert_eq!(w.completion.items.items[0].label, "cylinder");
        frame(&mut w, &ctx, vec![key(Key::Tab, Modifiers::NONE)]);
        frame(&mut w, &ctx, vec![Event::Text("125".into())]);
        frame(&mut w, &ctx, vec![key(Key::Tab, Modifiers::NONE)]);
        frame(&mut w, &ctx, vec![Event::Text("6".into())]);
        assert_eq!(w.workspace.current().editor.source(), "// 直径\ncylinder(h = 125, d = 6);");
    }
    #[test]
    fn explicit_uses_unsaved_includes_and_enter_inserts_parameter() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.scad");
        let text = "use <parts.scad>\ngear(pi";
        fs::write(&main, text).unwrap();
        fs::write(dir.path().join("parts.scad"), "module gear(radius) {}").unwrap();
        let ctx = egui::Context::default();
        let mut w = Workbench::with_starter(ctx.clone(), text.into());
        w.workspace = Workspace::open(dir.path(), Some(&main)).unwrap();
        w.workspace.activate("parts.scad").unwrap();
        w.workspace.current_mut().editor.source = "module gear(pitch=2) {}".into();
        w.workspace.activate("main.scad").unwrap();
        w.workspace.current_mut().editor.select_bytes(text.len()..text.len());
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![key(Key::Space, Modifiers::CTRL)]);
        wait(&mut w, &ctx);
        assert_eq!(w.completion.items.items[0].label, "pitch");
        frame(&mut w, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(w.workspace.current().editor.source(), "use <parts.scad>\ngear(pitch = ");
    }
    #[test]
    fn click_inserts_and_undo_restores_prefix() {
        let ctx = egui::Context::default();
        let text = "cyl";
        let mut w = Workbench::with_starter(ctx.clone(), text.into());
        w.workspace.current_mut().editor.select_bytes(3..3);
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![key(Key::Space, Modifiers::CTRL)]);
        wait(&mut w, &ctx);
        frame(&mut w, &ctx, vec![]);
        let pos = w.completion.bounds.unwrap().left_top() + egui::vec2(30., 16.);
        let click = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut w, &ctx, vec![Event::PointerMoved(pos), click(true)]);
        frame(&mut w, &ctx, vec![click(false)]);
        frame(&mut w, &ctx, vec![]);
        assert_eq!(w.workspace.current().editor.source(), "cylinder(h = 10, d = 10);");
        frame(&mut w, &ctx, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(w.workspace.current().editor.source(), text);
    }

    #[test]
    fn stale_completion_cannot_change_replaced_source() {
        let ctx = egui::Context::default();
        let mut w = Workbench::with_starter(ctx.clone(), "cyl".into());
        w.workspace.current_mut().editor.select_bytes(3..3);
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![key(Key::Space, Modifiers::CTRL)]);
        w.workspace.current_mut().editor.source = "π".into();
        frame(&mut w, &ctx, vec![]);
        assert!(!w.completion.visible());
        assert!(w.completion.original.is_none());
        assert_eq!(w.workspace.current().editor.source(), "π");
    }
    #[test]
    fn shift_tab_goes_back_from_middle_field() {
        let ctx = egui::Context::default();
        let mut w = Workbench::with_starter(ctx.clone(), "cub".into());
        w.workspace.current_mut().editor.select_bytes(3..3);
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![key(Key::Space, Modifiers::CTRL)]);
        wait(&mut w, &ctx);
        for mods in [Modifiers::NONE, Modifiers::NONE, Modifiers::SHIFT] {
            frame(&mut w, &ctx, vec![key(Key::Tab, mods)]);
        }
        frame(&mut w, &ctx, vec![Event::Text("77".into())]);
        assert_eq!(w.workspace.current().editor.source(), "cube([77, 10, 10]);");
    }

    #[test]
    fn color_navigation_and_escape_preserve_text() {
        let ctx = egui::Context::default();
        let text = "color(\"\") cube();";
        let mut w = Workbench::with_starter(ctx.clone(), text.into());
        w.workspace.current_mut().editor.select_bytes(7..7);
        frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![Event::Text("st".into())]);
        wait(&mut w, &ctx);
        assert!(w.completion.items.items.iter().any(|i| i.label == "steelblue" && i.detail == "#4682b4"));
        frame(&mut w, &ctx, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(w.completion.selected, 1);
        frame(&mut w, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!w.completion.visible());
        assert_eq!(w.workspace.current().editor.source(), "color(\"st\") cube();");
    }
}
