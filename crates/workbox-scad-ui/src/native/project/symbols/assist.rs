//! Context help for the native editor. Resolve only files the call or name actually uses.
use super::*;
use egui::{Rect, text_edit::TextEditOutput};
use scad_engine::FileSource;
use scad_language::{Hover, SignatureHelp};

pub(in crate::native) struct Anchor {
    pub(super) caret: Option<Rect>,
    hover: Option<(usize, Rect)>,
}
impl Anchor {
    pub(in crate::native) fn new(out: &TextEditOutput) -> Self {
        let response = &out.response.response;
        let rect = |c| out.galley.pos_from_cursor(c).translate(out.galley_pos.to_vec2());
        let caret = out
            .cursor_range
            .filter(|r| r.is_empty() && response.has_focus())
            .map(|r| rect(r.primary))
            .filter(|r| out.text_clip_rect.intersects(*r));
        let hover =
            response.hover_pos().filter(|p| response.hovered() && out.text_clip_rect.contains(*p)).and_then(|p| {
                let c = out.galley.cursor_from_pos(p - out.galley_pos);
                let cell = rect(c);
                let index: usize = c.index.into();
                if (cell.center().x - p.x).abs() > cell.height() * 0.52
                    || (cell.center().y - p.y).abs() > cell.height() * 0.5
                {
                    return None;
                }
                Some((if p.x < cell.center().x { index.saturating_sub(1) } else { index }, cell))
            });
        Self { caret, hover }
    }
}

pub(super) struct Drafts<'a>(pub(super) &'a Query);
impl FileSource for Drafts<'_> {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        if let Some((text, _)) = self.0.open.get(path) {
            return Some(text.as_bytes().into());
        }
        self.0.project.as_ref()?.read(path).ok().map(|s| s.into_bytes().into())
    }
}
enum Tip {
    Call(SignatureHelp),
    Name(Box<Hover>),
}
impl Query {
    fn help(&self, call: bool) -> Option<Tip> {
        let folder = libraries::root();
        let files = libraries::Files { base: &Drafts(self), folder: folder.as_deref() };
        let mut language = Language::default();
        if call {
            language.signature(&files, &self.path, self.offset).map(Tip::Call)
        } else {
            language
                .hover(&files, &self.path, self.offset)
                .filter(|h| (h.from..h.to).contains(&self.offset))
                .map(Box::new)
                .map(Tip::Name)
        }
    }
}
#[derive(Default)]
pub(in crate::native) struct Help {
    document: u64,
    call: bool,
    target: Option<(usize, Rect)>,
    due: Option<Instant>,
    worker: Option<mpsc::Receiver<Option<Tip>>>,
    tip: Option<Tip>,
    popup: Option<Rect>,
    suppressed: Option<egui::Pos2>,
}
fn trigger(text: &str, offset: usize) -> bool {
    text[..offset]
        .chars()
        .rev()
        .take(3)
        .find(|c| !c.is_whitespace())
        .is_some_and(|c| matches!(c, '(' | ',' | '=' | ')' | ']'))
}
impl Workbench {
    pub fn editor_help_visible(&self) -> bool {
        self.assist.popup.is_some()
    }
}
impl Help {
    pub(in crate::native) fn clear(&mut self) {
        // Keep the single in-flight receiver until its worker exits.
        self.call = false;
        self.due = None;
        self.tip = None;
        self.target = None;
        self.popup = None;
    }
    pub(in crate::native) fn update(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        anchor: Anchor,
        changed: bool,
        moved: bool,
    ) {
        let editor = &ws.current().editor;
        if self.document != editor.document {
            self.clear();
            self.document = editor.document;
        }
        let ctx = ui.ctx();
        let pointer = ctx.pointer_hover_pos();
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.clear();
            self.suppressed = pointer;
            return;
        }
        if self.suppressed != pointer {
            self.suppressed = None;
        }
        if changed || moved {
            let call = self.call || changed && trigger(editor.source(), editor.byte_offset());
            self.clear();
            self.call = call;
            self.suppressed = pointer;
        }
        let target = if self.call {
            anchor.caret.map(|r| (editor.cursor, r))
        } else if self.popup.zip(pointer).is_some_and(|(r, p)| r.expand(6.).contains(p)) {
            self.target
        } else if self.suppressed.is_none() {
            anchor.hover
        } else {
            None
        };
        let Some((index, rect)) = target else {
            self.clear();
            return;
        };
        if self.target.is_none_or(|(old, _)| old != index) {
            self.tip = None;
            self.popup = None;
            self.due = Some(Instant::now() + Duration::from_millis(if self.call { 60 } else { 350 }));
        }
        self.target = target;
        if let Some(worker) = &self.worker {
            let result = match worker.try_recv() {
                Ok(value) => value,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            self.worker = None;
            if self.due.is_none() {
                self.tip = result;
                if self.tip.is_none() && self.call {
                    self.clear();
                    return;
                }
            }
        }
        if let Some(due) = self.due {
            let delay = due.saturating_duration_since(Instant::now());
            if !delay.is_zero() {
                ctx.request_repaint_after(delay);
                return;
            }
            self.due = None;
            let Ok(mut q) = Query::new(ws) else {
                self.clear();
                return;
            };
            q.offset = editor.source().char_indices().nth(index).map_or(editor.source().len(), |(offset, _)| offset);
            let call = self.call;
            let (tx, rx) = mpsc::channel();
            self.worker = Some(rx);
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(q.help(call));
                repaint.request_repaint();
            });
            return;
        }
        let Some(tip) = &self.tip else {
            return;
        };
        let mut tooltip =
            egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), ui.scope_id().with(("scad-help", self.call)), rect)
                .width(390.)
                .gap(2.);
        tooltip.popup = tooltip.popup.align(egui::RectAlign::TOP_START);
        if let Some(result) = tooltip.show(|ui| tip.draw(ui)) {
            self.popup = Some(result.response.rect);
            if result.inner {
                if let Ok(mut query) = Query::new(ws) {
                    query.offset =
                        editor.source().char_indices().nth(index).map_or(editor.source().len(), |(offset, _)| offset);
                    ws.symbols = Some(Dialog::start(ctx, query, Command::Definition, None));
                }
                self.clear();
                ctx.request_repaint();
            }
        }
    }
}
impl Tip {
    fn draw(&self, ui: &mut Ui) -> bool {
        ui.set_max_width(390.);
        match self {
            Self::Call(help) => {
                let mut line = egui::text::LayoutJob::default();
                let font = egui::FontId::monospace(13.);
                let normal = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
                let active = egui::TextFormat {
                    background: ui.visuals().selection.bg_fill,
                    color: ui.visuals().selection.stroke.color,
                    ..normal.clone()
                };
                line.append(&format!("{}(", help.name), 0., normal.clone());
                for (i, param) in help.parameters.iter().enumerate() {
                    if i > 0 {
                        line.append(", ", 0., normal.clone());
                    }
                    let mut text = param.name.clone();
                    if !param.default.is_empty() {
                        text.push_str(" = ");
                        text.push_str(&param.default);
                    }
                    line.append(&text, 0., if Some(i) == help.active { active.clone() } else { normal.clone() });
                }
                line.append(")", 0., normal);
                ui.label(line);
                if let Some(p) = help.active.and_then(|i| help.parameters.get(i))
                    && !p.description.is_empty()
                {
                    ui.label(&p.description);
                }
            }
            Self::Name(info) => {
                ui.monospace(&info.signature);
                if !info.description.is_empty() {
                    ui.label(&info.description);
                }
                for p in &info.parameters {
                    if !p.description.is_empty() {
                        ui.label(format!("{}  {}", p.name, p.description));
                    }
                }
                if !info.example.is_empty() {
                    ui.code(&info.example);
                }
                if let Some(def) = &info.definition {
                    let label = format!("{} line {}", def.path, def.line);
                    if def.path.starts_with("@libraries/") {
                        ui.weak(label);
                    } else {
                        return ui.link(format!("Go to {label}")).clicked();
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_parameters_and_definitions_override_included_files() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.scad");
        let source = "// 部品\nuse <parts.scad>\ngear(10, pitch=2);";
        fs::write(&main, source).unwrap();
        fs::write(dir.path().join("parts.scad"), "module gear(radius) {}").unwrap();
        let mut ws = Workspace::open(dir.path(), Some(&main)).unwrap();
        let mut q = Query::new(&ws).unwrap();
        q.offset = source.find("gear").unwrap();
        let Some(Tip::Name(info)) = q.help(false) else { panic!("missing hover") };
        assert_eq!(info.parameters.len(), 1);
        q.offset += 4;
        assert!(q.help(false).is_none());
        ws.activate("parts.scad").unwrap();
        ws.current_mut().editor.source = "// Gear teeth\nmodule gear(teeth,pitch=1) {}".into();
        ws.activate("main.scad").unwrap();
        let mut q = Query::new(&ws).unwrap();
        q.offset = source.find("gear").unwrap();
        let Some(Tip::Name(info)) = q.help(false) else { panic!() };
        assert_eq!(info.definition.unwrap().line, 2);
        assert_eq!(info.parameters[0].name, "teeth");
        q.offset = source.find("=2").unwrap() + 1;
        let Some(Tip::Call(call)) = q.help(true) else { panic!("missing signature") };
        assert_eq!(call.active, Some(1));
        assert_eq!(call.parameters[1].default, "1");
    }

    fn frame(w: &mut Workbench, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::Pos2 {
        let mut pos = egui::Pos2::ZERO;
        ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850., 500.))),
                ..Default::default()
            },
            |ui| {
                let editor = &mut w.workspace.current_mut().editor;
                let before = editor.cursor;
                let mut anchor = None;
                let changed = editor.show_with(ui, 13., false, true, |out| {
                    anchor = Some(Anchor::new(out));
                    let i = out.galley.text().find("cube").unwrap();
                    let chars = out.galley.text()[..i].chars().count();
                    pos = out.galley_pos
                        + out.galley.pos_from_cursor(egui::text::CCursor::new(chars + 1)).center().to_vec2();
                });
                let moved = before != editor.cursor;
                w.assist.update(ui, &mut w.workspace, anchor.unwrap(), changed, moved);
            },
        )
        .textures_delta
        .clear();
        pos
    }
    fn finish(w: &mut Workbench, ctx: &egui::Context) {
        w.assist.due = Some(Instant::now());
        for _ in 0..100 {
            frame(w, ctx, vec![]);
            if w.assist.popup.is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("tooltip missing");
    }
    #[test]
    fn old_reply_does_not_replace_newer_request() {
        let ctx = egui::Context::default();
        let text = "cube(2);";
        let mut w = Workbench::with_starter(ctx.clone(), text.into());
        let p = frame(&mut w, &ctx, vec![]);
        let (tx, rx) = mpsc::channel();
        w.assist.worker = Some(rx);
        let mut q = Query::new(&w.workspace).unwrap();
        q.offset = 5;
        tx.send(q.help(true)).unwrap();
        frame(&mut w, &ctx, vec![egui::Event::PointerMoved(p)]);
        assert!(w.assist.tip.is_none() && w.assist.due.is_some());
        finish(&mut w, &ctx);
        assert!(matches!(w.assist.tip, Some(Tip::Name(_))));
    }

    #[test]
    fn typing_and_hover_use_galley_coordinates_and_escape_dismisses() {
        let ctx = egui::Context::default();
        let text = "// 日本語\ncube";
        let mut w = Workbench::with_starter(ctx.clone(), text.into());
        w.workspace.current_mut().editor.select_bytes(text.len()..text.len());
        let p = frame(&mut w, &ctx, vec![]);
        frame(&mut w, &ctx, vec![egui::Event::Text("(".into())]);
        assert!(w.assist.call);
        finish(&mut w, &ctx);
        assert!(matches!(&w.assist.tip,Some(Tip::Call(c)) if c.active==Some(0)));
        // Closing a nested expression brings the enclosing call back after a miss.
        frame(&mut w, &ctx, vec![egui::Event::Text("(1".into())]);
        w.assist.clear();
        frame(&mut w, &ctx, vec![egui::Event::Text(")".into())]);
        assert!(w.assist.call);
        finish(&mut w, &ctx);
        assert!(matches!(&w.assist.tip,Some(Tip::Call(c)) if c.name=="cube"));
        frame(&mut w, &ctx, vec![egui::Event::Text(", ".into())]);
        finish(&mut w, &ctx);
        assert!(matches!(&w.assist.tip,Some(Tip::Call(c)) if c.active==Some(1)));
        frame(
            &mut w,
            &ctx,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(w.assist.tip.is_none());
        frame(&mut w, &ctx, vec![egui::Event::PointerMoved(p)]);
        finish(&mut w, &ctx);
        assert!(matches!(&w.assist.tip,Some(Tip::Name(h)) if h.signature.starts_with("cube(")));
    }
}
