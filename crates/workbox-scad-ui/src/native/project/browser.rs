//! Suite-local project history. Forget removes a record and never touches the folder.
use super::*;
use archive::Input;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Recent {
    root: PathBuf,
    tabs: Vec<String>,
    active: Option<String>,
    pinned: Option<String>,
}
fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
impl Recent {
    fn current(ws: &Workspace) -> Option<Self> {
        let p = ws.project.as_ref()?;
        let relative = |doc: &Document| p.relative(doc.path.as_deref()?);
        Some(Self {
            root: p.root().to_owned(),
            tabs: ws.docs.iter().filter_map(relative).collect(),
            active: relative(ws.current()),
            pinned: ws.pinned.and_then(|i| relative(&ws.docs[i])),
        })
    }
    fn open(&self) -> Result<Workspace, String> {
        let mut ws = Workspace::open(&self.root, None)?;
        let mut docs = vec![];
        let p = ws.folder()?;
        for n in &self.tabs {
            if !editable(n) || !n.split('/').all(component) || p.relative(&p.root().join(n)).as_ref() != Some(n) {
                continue;
            }
            let path = p.root().join(n);
            if docs.iter().any(|d: &Document| d.path.as_ref() == Some(&path)) {
                continue;
            }
            if let Ok(text) = p.read(n) {
                docs.push(Document::new(text, Some(path)));
            }
        }
        if !docs.is_empty() {
            ws.docs = docs;
            ws.active = self.active.as_ref().and_then(|n| ws.index(n)).unwrap_or(0);
            ws.pinned = self.pinned.as_ref().filter(|n| source(n)).and_then(|n| ws.index(n));
        }
        Ok(ws)
    }
}
enum Done {
    Imported(archive::Created),
    Saved(PathBuf),
}
enum Action {
    Create,
    Import,
    Folder,
    Open(usize),
    Forget(usize),
    Examples,
}
#[derive(Default)]
pub(in crate::native) struct Browser {
    pub open: bool,
    query: String,
    sort: bool,
    new_name: String,
    focus_name: bool,
    recent: Vec<Recent>,
    path: Option<PathBuf>,
    busy: Option<mpsc::Receiver<Result<Done, String>>>,
    error: Option<String>,
    notice: Option<String>,
    pending_history: Option<Recent>,
}
impl Browser {
    fn follow_project(&mut self, ws: &Workspace) {
        if let Some(entry) = Recent::current(ws)
            && self.pending_history.as_ref() != Some(&entry)
            && let Err(e) = self.remember(entry)
        {
            self.notice = Some(format!("Could not save recent projects. {e}"));
        }
    }
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }
    pub fn load(&mut self, path: PathBuf) {
        self.recent = fs::read(&path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        self.recent.truncate(50);
        self.path = Some(path);
    }
    fn store(&self) -> Result<(), String> {
        if let Some(path) = &self.path {
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            write(path, &serde_json::to_vec_pretty(&self.recent).map_err(|e| e.to_string())?, None)?;
        }
        Ok(())
    }
    fn remember(&mut self, entry: Recent) -> Result<(), String> {
        self.pending_history = None;
        if self.recent.first() == Some(&entry) {
            return Ok(());
        }
        let previous = self.recent.clone();
        self.recent.retain(|r| r.root != entry.root);
        self.recent.insert(0, entry);
        self.recent.truncate(50);
        if let Err(e) = self.store() {
            self.pending_history = Some(self.recent[0].clone());
            self.recent = previous;
            return Err(e);
        }
        Ok(())
    }
    fn forget(&mut self, i: usize) -> Result<(), String> {
        let removed = self.recent.remove(i);
        if let Err(e) = self.store() {
            self.recent.insert(i, removed);
            return Err(e);
        }
        Ok(())
    }
    fn matches(&self) -> Vec<usize> {
        let filter = self.query.to_lowercase();
        let mut rows: Vec<_> = self
            .recent
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let path = r.root.to_string_lossy().to_lowercase();
                filter.split_whitespace().all(|w| path.contains(w)).then_some(i)
            })
            .collect();
        if self.sort {
            rows.sort_by_cached_key(|&i| name(&self.recent[i].root).to_lowercase());
        }
        rows
    }
    fn start(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Result<Done, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.error = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }
    fn draw(&mut self, ctx: &egui::Context, current: Option<&Path>) -> Option<Action> {
        let mut action = None;
        let id = egui::Id::unique("scad-projects");
        let modal = egui::Modal::new(id).area(egui::Modal::default_area(id).fade_in(false)).show(ctx, |ui| {
            icons::theme(ui);
            ui.set_width((ctx.content_rect().width() - 100.).clamp(320., 760.));
            ui.horizontal(|ui| {
                ui.heading("Projects");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        self.open = false;
                    }
                    if ui.button("Examples").clicked() {
                        action = Some(Action::Examples);
                    }
                });
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.new_name)
                        .hint_text("Name of a new project")
                        .desired_width(214.),
                );
                if std::mem::take(&mut self.focus_name) {
                    field.request_focus();
                }
                if ui.button("Create").clicked() || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    action = Some(Action::Create);
                }
                if ui.button("Import .scad or .zip").clicked() {
                    action = Some(Action::Import);
                }
                if ui.button("Open folder").clicked() {
                    action = Some(Action::Folder);
                }
            });
            ui.small("New projects and imports open in a separate folder under Documents / Maker Workbox / SCAD.");
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.add_space(8.);
            ui.strong("Recent projects");
            let mut enter = false;
            ui.horizontal_wrapped(|ui| {
                let search = ui
                    .add(egui::TextEdit::singleline(&mut self.query).hint_text("Search projects").desired_width(214.));
                enter = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.selectable_value(&mut self.sort, false, "Recent first");
                ui.selectable_value(&mut self.sort, true, "Name A–Z");
            });
            let rows = self.matches();
            if enter && rows.len() == 1 {
                action = Some(Action::Open(rows[0]));
            }
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 300.).clamp(120., 355.))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if rows.is_empty() {
                        ui.weak(if self.query.is_empty() { "No recent projects." } else { "No matching projects." });
                    }
                    for i in rows {
                        let r = &self.recent[i];
                        let active = Some(r.root.as_path()) == current;
                        let mut title = name(&r.root);
                        if active {
                            title.push_str(" · Current");
                        }
                        ui.horizontal(|ui| {
                            let path = r.root.to_string_lossy();
                            let w = (ui.available_width() - 78.).max(140.);
                            let mut job = egui::text::LayoutJob::default();
                            job.append(
                                &title,
                                0.,
                                egui::TextFormat::simple(egui::FontId::proportional(14.), ui.visuals().text_color()),
                            );
                            job.append(
                                &format!("\n{path}"),
                                0.,
                                egui::TextFormat::simple(
                                    egui::FontId::proportional(12.),
                                    ui.visuals().weak_text_color(),
                                ),
                            );
                            job.wrap.max_width = w - 30.;
                            job.wrap.max_rows = 2;
                            job.wrap.break_anywhere = true;
                            let text = ui.fonts_mut(|f| f.layout_job(job));
                            let button = egui::Button::selectable(active, text).right_text("");
                            if ui.add_sized([w, 44.], button).on_hover_text(path.as_ref()).clicked() {
                                action = Some(Action::Open(i));
                            }
                            if !active && ui.button("Forget").clicked() {
                                action = Some(Action::Forget(i));
                            }
                        });
                    }
                });
        });
        if modal.should_close() {
            self.open = false;
        }
        action
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        if let Some(entry) = self.pending_history.take() {
            let _ = self.remember(entry);
        }
    }
}
impl Workbench {
    pub fn project_busy(&self) -> bool {
        self.projects.busy()
    }
    /// Capture the last visible model. The UI and surrounding workspace never enter the image.
    pub fn export_picture(&mut self, ctx: &egui::Context, gpu: &RenderState, path: PathBuf) -> Result<(), String> {
        if self.project_busy() {
            return Err("Wait for the current file operation to finish.".into());
        }
        if !self.ready() && !self.controls.playing {
            return Err("Show the model first.".into());
        }
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
            return Err("Choose a .png file.".into());
        }
        let image = self.view.picture(gpu)?;
        self.projects.start(ctx, move || {
            use image::ImageEncoder;
            let ([w, h], pixels) = image.rgba()?;
            let mut data = Vec::new();
            image::codecs::png::PngEncoder::new(&mut data)
                .write_image(&pixels, w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            write(&path, &data, None)?;
            Ok(Done::Saved(path))
        });
        Ok(())
    }
    pub fn show_projects(&mut self) {
        self.projects.open = true;
        self.projects.query.clear();
        self.projects.new_name.clear();
        self.projects.error = None;
        self.projects.focus_name = false;
    }
    pub(in crate::native) fn new_project_dialog(&mut self) {
        self.show_projects();
        self.projects.focus_name = true;
    }
    pub(in crate::native) fn save_zip(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let title = self.workspace.project.as_ref().map_or_else(|| "Untitled".into(), |p| name(p.root()));
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Project ZIP", &["zip"])
            .set_file_name(format!("{title}.zip"))
            .save_file()
        else {
            return Ok(());
        };
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            return Err("Choose a .zip file.".into());
        }
        if let Some(p) = &self.workspace.project
            && rfd::MessageDialog::new()
                .set_title("Save the project as ZIP")
                .set_description(format!(
                    "Save changes and include all supported project files in this folder and its subfolders?\n{}",
                    p.root().display()
                ))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return Ok(());
        }
        let export = self.workspace.prepare_zip()?;
        self.projects.start(ctx, move || {
            export.save(&path)?;
            Ok(Done::Saved(path))
        });
        Ok(())
    }
    fn project_action(&mut self, ctx: &egui::Context, action: Action) -> Result<(), String> {
        match action {
            Action::Forget(i) => {
                if rfd::MessageDialog::new()
                    .set_title("Forget project")
                    .set_description(format!(
                        "Remove {} from recent projects? The files stay where they are.",
                        name(&self.projects.recent[i].root)
                    ))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    == rfd::MessageDialogResult::Yes
                {
                    self.projects.forget(i)?;
                }
            }
            Action::Examples => {
                self.projects.open = false;
                self.show_examples();
            }
            Action::Folder | Action::Open(_) => {
                let next = if let Action::Open(i) = action {
                    self.projects.recent[i].open()?
                } else {
                    let Some(root) = rfd::FileDialog::new().pick_folder() else {
                        return Ok(());
                    };
                    Workspace::open(&root, None)?
                };
                if self.can_close() {
                    self.use_project(next);
                }
            }
            Action::Create | Action::Import => {
                let input = if matches!(action, Action::Import) {
                    let Some(path) = rfd::FileDialog::new().add_filter("SCAD project", &["scad", "zip"]).pick_file()
                    else {
                        return Ok(());
                    };
                    Input::Import(path)
                } else {
                    Input::New(self.projects.new_name.clone())
                };
                if !self.can_close() {
                    return Ok(());
                }
                let parent = dirs::document_dir()
                    .map(|d| d.join("Maker Workbox/SCAD"))
                    .or_else(|| rfd::FileDialog::new().set_title("Choose a folder for the new project").pick_folder());
                if let Some(parent) = parent {
                    self.projects.start(ctx, move || input.create(&parent).map(Done::Imported));
                }
            }
        }
        Ok(())
    }
    pub(super) fn use_project(&mut self, ws: Workspace) {
        self.projects.follow_project(&ws);

        self.projects.open = false;
        self.workspace = ws;
        self.controls.nav.sidebar = true;
        self.reset();
    }
    pub(in crate::native) fn project_dialog(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.projects.busy {
            let result = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    egui::Modal::new(egui::Id::unique("project-progress")).show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparing files…");
                        });
                    });
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                Err(_) => Err("The project operation stopped.".to_string()),
                Ok(reply) => reply,
            };
            self.projects.busy = None;
            let done = result.and_then(|reply| match reply {
                Done::Imported(created) => {
                    self.use_project(created.open()?);
                    Ok(())
                }
                Done::Saved(path) => {
                    self.projects.notice = Some(format!("Saved {}", path.display()));
                    Ok(())
                }
            });
            if let Err(e) = done {
                if self.projects.open {
                    self.projects.error = Some(e);
                } else {
                    self.file_error = Some(e);
                }
            }
            ctx.request_repaint();
        }
        self.projects.follow_project(&self.workspace);
        if self.projects.open {
            let current = self.workspace.project.as_ref().map(Project::root);
            if let Some(action) = self.projects.draw(ctx, current)
                && let Err(e) = self.project_action(ctx, action)
            {
                self.projects.error = Some(e);
            }
        }
        if let Some(text) = &self.projects.notice {
            let popup = egui::Modal::new(egui::Id::unique("scad-file-saved")).show(ctx, |ui| {
                ui.set_max_width(420.);
                ui.label(text);
                ui.button("OK").clicked()
            });
            if popup.inner || popup.should_close() {
                self.projects.notice = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_tabs_survive_the_sidebar_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for i in 0..1000 {
            fs::write(root.join(format!("{i}.txt")), "").unwrap();
        }
        fs::create_dir(root.join("src")).unwrap();
        let main = root.join("src/main.scad");
        fs::write(&main, "cube(1);").unwrap();
        let mut ws = Workspace::open(root, Some(&main)).unwrap();
        assert!(!ws.files.contains(&"src/main.scad".into()));
        ws.pin("src/main.scad").unwrap();
        let mut saved = Recent::current(&ws).unwrap();
        saved.tabs.push("../escape.scad".into());
        let restored = saved.open().unwrap();
        assert_eq!(restored.target().path, Some(main));
        assert_eq!(restored.pinned, Some(0));
        assert_eq!(restored.docs.len(), 1);
        assert_eq!(ws.folder().unwrap().archive_files(1001).unwrap().len(), 1001);
        assert!(ws.folder().unwrap().archive_files(1000).is_err());
    }
    #[test]
    fn history_rolls_back_on_failed_writes_and_retries_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut browser = Browser::default();
        browser.load(path.clone());
        let ws = Input::New("Plate".into()).create(dir.path()).unwrap().open().unwrap();
        fs::create_dir(&path).unwrap();
        browser.follow_project(&ws);
        assert!(browser.pending_history.is_some() && browser.recent.is_empty());
        fs::remove_dir(&path).unwrap();
        drop(browser);
        let mut loaded = Browser::default();
        loaded.load(path);
        assert_eq!(loaded.recent.len(), 1);
        loaded.path = Some(dir.path().to_owned());
        assert!(loaded.forget(0).is_err());
        assert_eq!(loaded.recent.len(), 1);
    }
    #[test]
    fn history_restores_tabs_and_pin_and_forget_leaves_files_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("settings/projects.json");
        let mut browser = Browser::default();
        browser.load(list.clone());
        for title in ["Alpha", "Zeta gear", "Alpha"] {
            let main = Input::New(title.into()).create(dir.path()).unwrap().main;
            let root = main.parent().unwrap();
            let mut ws = Workspace::open(root, Some(&main)).unwrap();
            ws.pin("main.scad").unwrap();
            ws.add("dims.scad", b"w=1;").unwrap();
            ws.activate("dims.scad").unwrap();
            browser.remember(Recent::current(&ws).unwrap()).unwrap();
        }
        let mut loaded = Browser::default();
        loaded.load(list.clone());
        assert_eq!(loaded.recent, browser.recent);
        let ws = loaded.recent[0].open().unwrap();
        assert_eq!(ws.docs.len(), 2);
        assert_eq!(ws.target().name(), "main.scad");
        assert_eq!(ws.current().name(), "dims.scad");
        loaded.sort = true;
        assert_eq!(loaded.matches(), [2, 0, 1]);
        loaded.query = "GEAR ze".into();
        assert_eq!(loaded.matches(), [1]);
        loaded.forget(1).unwrap();
        loaded.load(list);
        assert!(loaded.matches().is_empty());
        assert!(dir.path().join("Zeta gear/main.scad").is_file());
    }
}
