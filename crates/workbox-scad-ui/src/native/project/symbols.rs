//! Project-wide name lookup and draft-only refactoring using the standalone language engine.
use super::*;
pub(in crate::native) mod assist;
pub(in crate::native) mod completion;
use scad_language::{Language, Reference, References};
use std::collections::BTreeMap;

type Texts = BTreeMap<String, String>;
const STALE: &str = "The project changed. Run the command again.";

#[derive(Clone, Copy, PartialEq)]
pub(in crate::native) enum Command {
    Definition,
    References,
    Rename,
}

struct Query {
    document: u64,
    path: String,
    offset: usize,
    project: Option<Project>,
    // Keep both revisions so a conflicting disk edit never silently replaces a draft.
    open: BTreeMap<String, (String, String)>,
}

impl Query {
    fn new(ws: &Workspace) -> Result<Self, String> {
        let doc = ws.current();
        let relative = |d: &Document| match (&ws.project, &d.path) {
            (Some(p), Some(path)) => p.relative(path).ok_or_else(|| STALE.to_string()),
            (_, None) => Ok("Untitled.scad".into()),
            _ => Err(STALE.into()),
        };
        let path = relative(doc)?;
        if !source(&path) {
            return Err("Select a name in a SCAD file.".into());
        }
        let mut open = BTreeMap::new();
        for d in ws.docs.iter().filter(|d| d.path.is_some() == doc.path.is_some()) {
            let name = relative(d)?;
            if source(&name) {
                open.insert(name, (d.editor.source.clone(), d.saved.clone()));
            }
        }
        Ok(Self {
            document: doc.editor.document,
            path,
            offset: doc.editor.byte_offset(),
            project: doc.path.as_ref().and(ws.project.clone()),
            open,
        })
    }
    fn snapshot(&self) -> Result<Texts, String> {
        let mut texts = Texts::new();
        if let Some(project) = &self.project {
            for path in project.sources()? {
                let disk = project.read(&path)?;
                let text = match self.open.get(&path) {
                    Some((draft, saved)) if *saved == disk => draft.clone(),
                    Some(_) => return Err(format!("{path} changed on disk. Resolve the changes first.")),
                    None => disk,
                };
                texts.insert(path, text);
            }
            if self.open.keys().any(|name| !texts.contains_key(name)) {
                return Err(STALE.into());
            }
        } else {
            texts.insert(self.path.clone(), self.open[&self.path].0.clone());
        }
        Ok(texts)
    }
    fn analyze(self, command: Command, rename: Option<(Texts, String)>) -> Result<Results, String> {
        let texts = self.snapshot()?;
        let mut files = MemoryFiles::default();
        for (path, text) in &texts {
            files.insert(path, text.as_bytes());
        }
        let paths: Vec<_> = texts.keys().cloned().collect();
        let folder = libraries::root();
        let files = libraries::Files { base: &files, folder: folder.as_deref() };
        let mut language = Language::default();
        let mut changes = Texts::new();
        let found = if let Some((before, new)) = rename {
            if before != texts {
                return Err(STALE.into());
            }
            let found = language.rename(&files, &self.path, self.offset, &paths, &new)?;
            for place in found.places.iter().rev() {
                let text = changes.entry(place.path.clone()).or_insert_with(|| texts[&place.path].clone());
                text.replace_range(place.from..place.to, &new);
            }
            found
        } else if command == Command::Definition {
            language.definitions(&files, &self.path, self.offset, &paths)?
        } else {
            language.references(&files, &self.path, self.offset, &paths)?
        };
        if found.places.is_empty() {
            return Err("No matching location in this project.".into());
        }
        Ok(Results { query: self, found, texts, changes })
    }
}

pub(in crate::native) struct Results {
    query: Query,
    found: References,
    texts: Texts,
    changes: Texts,
}
impl Results {
    fn validate(&self, ws: &Workspace) -> Result<(), String> {
        let now = Query::new(ws)?;
        if now.document != self.query.document || now.path != self.query.path || now.open != self.query.open {
            return Err(STALE.into());
        }
        Ok(())
    }
    fn jump(&self, ws: &mut Workspace, place: &Reference) -> Result<(), String> {
        self.validate(ws)?;
        if !self.texts.contains_key(&place.path) {
            return Err("This definition is in a read-only library.".into());
        }
        if place.path != self.query.path {
            ws.active = if let Some(i) = ws.index(&place.path) {
                i
            } else {
                let p = ws.folder()?;
                let disk = p.read(&place.path)?;
                if disk != self.texts[&place.path] {
                    return Err(STALE.into());
                }
                ws.docs.push(Document::new(disk, Some(p.root().join(&place.path))));
                ws.docs.len() - 1
            };
        }
        ws.current_mut().editor.select_bytes(place.from..place.to);
        Ok(())
    }
    fn apply(self, ws: &mut Workspace) -> Result<(), String> {
        self.validate(ws)?;
        // Stage every replacement before changing any document or opening a new tab.
        let mut added = Vec::new();
        let mut edits = Vec::new();
        for (name, text) in self.changes {
            let i = if name == self.query.path {
                ws.active
            } else if let Some(i) = ws.index(&name) {
                i
            } else {
                let p = ws.folder()?;
                let disk = p.read(&name)?;
                if disk != self.texts[&name] {
                    return Err(STALE.into());
                }
                added.push(Document::new(disk, Some(p.root().join(&name))));
                ws.docs.len() + added.len() - 1
            };
            edits.push((i, text));
        }
        ws.docs.extend(added);
        for (i, text) in edits {
            let doc = &mut ws.docs[i];
            let editor = &mut doc.editor;
            let previous = std::mem::replace(&mut editor.source, text);
            editor.before_edit.push(previous);
            editor.selection = None;
            editor.suggestions = Default::default();
            editor.message.clear();
            doc.custom.invalidate();
        }
        Ok(())
    }
}

pub(in crate::native) enum Dialog {
    Pending(mpsc::Receiver<Result<Results, String>>, Command),
    Places(Box<Results>),
    Rename(Box<Results>, String, bool),
    Error(String),
}

impl Dialog {
    fn start(ctx: &egui::Context, query: Query, command: Command, rename: Option<(Texts, String)>) -> Self {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(query.analyze(command, rename));
            ctx.request_repaint();
        });
        Self::Pending(receive, command)
    }
}

impl Workspace {
    pub(in crate::native) fn symbol_menu(&mut self, ui: &mut Ui, focused: bool) {
        let commands = [
            (Command::References, "Find references   Shift+F12", Modifiers::SHIFT, Key::F12),
            (Command::Definition, "Go to definition   F12", Modifiers::NONE, Key::F12),
            (Command::Rename, "Rename symbol   F2", Modifiers::NONE, Key::F2),
        ];
        let mut selected = None;
        ui.menu_button("Code", |ui| {
            for (command, title, _, _) in commands {
                if ui.button(title).clicked() {
                    selected = Some(command);
                    ui.close();
                }
            }
        });
        if focused {
            for (command, _, mods, key) in commands {
                if ui.input_mut(|i| i.consume_key(mods, key)) {
                    selected = Some(command);
                    break;
                }
            }
        }
        if let Some(command) = selected {
            self.start_symbol(ui.ctx(), command);
        }
    }
    pub(in crate::native) fn start_symbol(&mut self, ctx: &egui::Context, command: Command) {
        self.symbols = Some(match Query::new(self) {
            Ok(q) => Dialog::start(ctx, q, command, None),
            Err(e) => Dialog::Error(e),
        });
    }
}

impl Workbench {
    pub(in crate::native) fn symbols(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.workspace.symbols.take() else { return };
        if let Dialog::Pending(rx, command) = &dialog {
            match rx.try_recv() {
                Ok(Ok(r)) if !r.changes.is_empty() => match r.apply(&mut self.workspace) {
                    Ok(()) => {
                        self.edited();
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => dialog = Dialog::Error(e),
                },
                Ok(Ok(r)) if *command == Command::Definition && r.found.places.len() == 1 => {
                    match r.jump(&mut self.workspace, &r.found.places[0]) {
                        Ok(()) => {
                            self.reset();
                            ctx.request_repaint();
                            return;
                        }
                        Err(e) => dialog = Dialog::Error(e),
                    }
                }
                Ok(Ok(r)) if *command == Command::Rename => {
                    let name = r.found.name.clone();
                    dialog = Dialog::Rename(Box::new(r), name, true)
                }
                Ok(Ok(r)) => dialog = Dialog::Places(Box::new(r)),
                Ok(Err(e)) => dialog = Dialog::Error(e),
                Err(mpsc::TryRecvError::Disconnected) => dialog = Dialog::Error("The language worker stopped.".into()),
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        let mut jump = None;
        let mut submit = false;
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("scad-symbols")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 60.).clamp(200., 530.));
            match &mut dialog {
                Dialog::Pending(..) => {
                    ui.spinner();
                    ui.label("Checking project files…");
                }
                Dialog::Error(message) => {
                    ui.label(message.as_str());
                }
                Dialog::Rename(r, name, focus) => {
                    ui.heading(format!("Rename '{}' in {} locations", r.found.name, r.found.places.len()));
                    let mut input = egui::TextEdit::singleline(name).desired_width(f32::INFINITY).show(ui);
                    if std::mem::take(focus) {
                        input.response.request_focus();
                        input.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(name.chars().count()),
                        )));
                        input.state.store(ctx, input.response.id);
                    }
                    let valid = !name.is_empty() && *name != r.found.name;
                    submit = ui.add_enabled(valid, egui::Button::new("Rename")).clicked()
                        || valid && input.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                }
                Dialog::Places(r) => {
                    ui.heading(format!("{} locations for '{}'", r.found.places.len(), r.found.name));
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
                        for (i, p) in r.found.places.iter().enumerate() {
                            let suffix = if p.is_definition { " · definition" } else { "" };
                            let text = format!("{} · line {}{suffix}\n{}", p.path, p.line, p.text.trim());
                            if ui
                                .add_enabled(r.texts.contains_key(&p.path), egui::Button::new(text).wrap())
                                .on_disabled_hover_text("Read-only library")
                                .clicked()
                            {
                                jump = Some(i);
                            }
                        }
                    });
                }
            }
            close = ui.button("Close").clicked();
        });
        if close || modal.should_close() {
            return;
        }
        if let (Some(i), Dialog::Places(r)) = (jump, &dialog) {
            match r.jump(&mut self.workspace, &r.found.places[i]) {
                Ok(()) => {
                    self.reset();
                    ctx.request_repaint();
                    return;
                }
                Err(e) => dialog = Dialog::Error(e),
            }
        } else if submit && let Dialog::Rename(r, name, _) = dialog {
            dialog = Dialog::start(ctx, r.query, Command::Rename, Some((r.texts, name)));
        }
        self.workspace.symbols = Some(dialog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("lib")).unwrap();
        fs::write(dir.path().join("lib/size.scad"), "// 部品\nwidth=3;").unwrap();
        fs::write(dir.path().join("main.scad"), "include <lib/size.scad>\ncube(width);").unwrap();
        let mut ws = Workspace::open(dir.path(), Some(&dir.path().join("main.scad"))).unwrap();
        let editor = &mut ws.current_mut().editor;
        editor.source = "// 🛠\ninclude <lib/size.scad>\ncube(width); sphere(width);".into();
        editor.cursor = editor.source[..editor.source.find("width").unwrap()].chars().count() + 1;
        (dir, ws)
    }
    fn rename(ws: &Workspace, new: &str) -> Result<Results, String> {
        let q = Query::new(ws)?;
        let before = q.snapshot()?;
        q.analyze(Command::Rename, Some((before, new.into())))
    }
    #[test]
    fn references_and_definition_follow_nested_include_and_unsaved_uses() {
        let (_dir, mut ws) = fixture();
        ws.pin("main.scad").unwrap();
        let r = Query::new(&ws).unwrap().analyze(Command::References, None).unwrap();
        assert_eq!(r.found.places.len(), 3);
        let r = Query::new(&ws).unwrap().analyze(Command::Definition, None).unwrap();
        assert_eq!(r.found.places.len(), 1);
        let place = &r.found.places[0];
        assert_eq!(place.path, "lib/size.scad");
        r.jump(&mut ws, place).unwrap();
        assert_eq!(ws.target().name(), "main.scad");
        assert_eq!(ws.current().editor.selection, Some(6..11));
    }
    #[test]
    fn rename_keeps_disk_unchanged_and_opens_undoable_drafts() {
        let (dir, mut ws) = fixture();
        rename(&ws, "span").unwrap().apply(&mut ws).unwrap();
        assert_eq!(ws.docs.len(), 2);
        assert!(ws.docs.iter().all(|d| d.dirty()));
        assert!(ws.current().editor.source.ends_with("cube(span); sphere(span);"));
        assert_eq!(fs::read_to_string(dir.path().join("lib/size.scad")).unwrap(), "// 部品\nwidth=3;");
        rename(&ws, "extent").unwrap().apply(&mut ws).unwrap();
        let editor = &mut ws.docs[1].editor;
        assert_eq!(editor.source, "// 部品\nextent=3;");
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| {
            let id = ui.make_persistent_id(("scad-source", editor.document));
            ui.memory_mut(|m| m.request_focus(id));
            editor.show(ui);
        })
        .textures_delta
        .clear();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
        ctx.run_ui(input.clone(), |ui| {
            editor.show(ui);
        })
        .textures_delta
        .clear();
        assert_eq!(editor.source, "// 部品\nspan=3;");
        ctx.run_ui(input, |ui| {
            editor.show(ui);
        })
        .textures_delta
        .clear();
        assert_eq!(editor.source, "// 部品\nwidth=3;");
    }
    #[test]
    fn scratch_and_project_names_do_not_collide() {
        let (_dir, mut ws) = fixture();
        let mut scratch = Document::new(String::new(), None);
        scratch.editor.source = "width=42;".into();
        ws.docs.push(scratch);
        rename(&ws, "span").unwrap().apply(&mut ws).unwrap();
        assert_eq!(ws.docs[1].editor.source, "width=42;");
        ws.active = 1;
        rename(&ws, "size").unwrap().apply(&mut ws).unwrap();
        assert_eq!(ws.docs[1].editor.source, "size=42;");
    }
    #[test]
    fn stale_results_do_not_partially_apply() {
        let (dir, mut ws) = fixture();
        let original = ws.current().editor.source.clone();
        let go = Query::new(&ws).unwrap().analyze(Command::Definition, None).unwrap();
        let r = rename(&ws, "span").unwrap();
        fs::write(dir.path().join("lib/size.scad"), "width=2;").unwrap();
        assert!(go.jump(&mut ws, &go.found.places[0]).is_err());
        assert_eq!(ws.docs.len(), 1);
        assert!(r.apply(&mut ws).is_err());
        assert_eq!(ws.docs.len(), 1);
        assert_eq!(ws.current().editor.source, original);
        let r = rename(&ws, "span").unwrap();
        ws.current_mut().editor.source.push_str("// edit");
        assert!(r.apply(&mut ws).is_err());
        assert_eq!(ws.docs.len(), 1);
        assert!(ws.current().editor.source.ends_with("// edit"));
    }
    #[test]
    fn scratch_rename_respects_shadowing_and_refuses_conflicts() {
        let mut ws = Workspace::scratch("x=2; y=1; function f(x)=x; cube(x+y);".into());
        assert!(rename(&ws, "y").is_err());
        assert!(rename(&ws, "two words").is_err());
        rename(&ws, "size").unwrap().apply(&mut ws).unwrap();
        assert_eq!(ws.current().editor.source, "size=2; y=1; function f(x)=x; cube(size+y);");
    }

    #[test]
    fn keyboard_shortcuts_open_the_correct_dialog_and_submit_rename() {
        let ctx = egui::Context::default();
        let mut wb = Workbench::new(ctx.clone());
        wb.set_source("width=4; cube(width);".into());
        let key =
            |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let frame = |wb: &mut Workbench, events| {
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                let focused = !wb.workspace.modal_open();
                wb.workspace.symbol_menu(ui, focused);
                wb.symbols(ui.ctx());
            })
            .textures_delta
            .clear();
        };
        let finish = |wb: &mut Workbench| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while matches!(wb.workspace.symbols, Some(Dialog::Pending(..))) {
                assert!(Instant::now() < deadline, "language worker timeout");
                std::thread::sleep(Duration::from_millis(2));
                frame(wb, vec![]);
            }
            if let Some(Dialog::Error(e)) = &wb.workspace.symbols {
                panic!("{e}")
            }
        };
        frame(&mut wb, vec![key(Key::F12, Modifiers::SHIFT)]);
        finish(&mut wb);
        assert!(matches!(wb.workspace.symbols, Some(Dialog::Places(_))));
        frame(&mut wb, vec![]);
        frame(&mut wb, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!wb.workspace.modal_open());
        frame(&mut wb, vec![key(Key::F2, Modifiers::NONE)]);
        finish(&mut wb);
        assert!(matches!(wb.workspace.symbols, Some(Dialog::Rename(..))));
        frame(&mut wb, vec![]);
        frame(&mut wb, vec![egui::Event::Text("diameter".into())]);
        frame(&mut wb, vec![key(Key::Enter, Modifiers::NONE)]);
        finish(&mut wb);
        assert_eq!(wb.workspace.current().editor.source, "diameter=4; cube(diameter);");
    }
}
