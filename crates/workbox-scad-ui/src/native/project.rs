//! Project-backed editor tabs. The active document and the render target can differ.
use super::*;
use scad_engine::syntax::customizer::Literal;
use scad_project::Project;
use std::collections::BTreeMap;
mod archive;
pub(super) mod assistant;
pub(super) mod browser;
mod picked;
pub(super) mod share;
pub(super) mod symbols;

/// Source buffers for one open model. Names are relative to the editor project.
pub struct EditorModel<'a> {
    pub document: u64,
    pub root: Option<&'a Path>,
    pub entry: String,
    pub buffers: BTreeMap<String, &'a [u8]>,
    pub values: &'a BTreeMap<String, Literal>,
}

pub(super) struct Workspace {
    pub symbols: Option<symbols::Dialog>,
    project: Option<Project>,
    files: Vec<String>,
    pub docs: Vec<Document>,
    pub active: usize,
    pinned: Option<usize>,
    filter: String,
    asset: Option<String>,
    rename: Option<(String, String, bool)>,
}

fn file_icon(path: &str) -> Icon {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "scad" => Icon::FileCode,
        "stl" | "off" | "obj" | "amf" | "3mf" | "csg" => Icon::FileBox,
        "png" | "svg" | "dxf" => Icon::FileImage,
        "ttf" | "otf" => Icon::FileType,
        _ => Icon::FileText,
    }
}
fn asset_usage(path: &str) -> String {
    let name = path.replace('\\', "\\\\").replace('"', "\\\"");
    match file_icon(path) {
        Icon::FileType => r#"text("…", font = "Font name");"#.into(),
        Icon::FileImage if path.to_ascii_lowercase().ends_with(".png") => format!(r#"surface("{name}");"#),
        _ => format!(r#"import("{name}");"#),
    }
}
fn source(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".scad")
}
fn editable(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(ext.to_ascii_lowercase().as_str(), "scad" | "json" | "txt" | "csv" | "dat" | "svg" | "md")
    })
}

impl Document {
    pub(super) fn name(&self) -> &str {
        self.path.as_deref().and_then(Path::file_name).and_then(|n| n.to_str()).unwrap_or("Untitled.scad")
    }
    fn confirm_close(&self) -> bool {
        !self.dirty()
            || rfd::MessageDialog::new()
                .set_title("Unsaved changes")
                .set_description(format!("Discard changes to {}?", self.name()))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
    }
}

impl Workspace {
    pub fn scratch(text: String) -> Self {
        Self {
            symbols: None,
            project: None,
            files: vec![],
            docs: vec![Document::new(text, None)],
            active: 0,
            pinned: None,
            filter: String::new(),
            asset: None,
            rename: None,
        }
    }
    pub fn open(root: &Path, wanted: Option<&Path>) -> Result<Self, String> {
        let project = Project::new(root).map_err(|e| e.to_string())?.with_markdown();
        let files = project.list();
        let first = if let Some(path) = wanted {
            Some(project.relative(path).ok_or("Choose a supported project file.")?)
        } else {
            files.iter().filter(|f| source(f)).min_by_key(|f| f.contains('/')).cloned()
        };
        let mut state = Self::scratch(String::new());
        state.files = files;
        state.project = Some(project);
        if let Some(name) = first {
            state.activate(&name)?;
        }
        Ok(state)
    }
    fn customizer_models(&mut self) -> Vec<(usize, String)> {
        let mut models = vec![];
        for (i, doc) in self.docs.iter_mut().enumerate() {
            if !source(doc.name()) || (doc.path.is_none() && !doc.dirty()) {
                continue;
            }
            doc.custom.refresh(doc.editor.source());
            if doc.custom.has_parameters() {
                let name = match (&self.project, &doc.path) {
                    (Some(project), Some(path)) => {
                        let Some(name) = project.relative(path) else { continue };
                        name
                    }
                    _ => doc.name().to_owned(),
                };
                models.push((i, name));
            }
        }
        models
    }

    fn editor_model(&mut self, index: usize) -> Result<EditorModel<'_>, String> {
        let doc = self.docs.get_mut(index).ok_or("The editor tab was closed.")?;
        doc.custom.invalidate();
        doc.custom.refresh(doc.editor.source());
        let doc = &self.docs[index];
        if !source(doc.name()) {
            return Err("Select a SCAD file.".into());
        }
        let mut buffers = BTreeMap::new();
        let (root, entry) = if let Some(path) = &doc.path {
            let project = self.folder()?;
            for other in &self.docs {
                if let Some(path) = &other.path {
                    let name = project.relative(path).ok_or("Invalid editor source path.")?;
                    buffers.insert(name, other.editor.source().as_bytes());
                }
            }
            (Some(project.root()), project.relative(path).ok_or("Invalid editor source path.")?)
        } else {
            buffers.insert(doc.name().to_owned(), doc.editor.source().as_bytes());
            (None, doc.name().to_owned())
        };
        Ok(EditorModel { document: doc.editor.document, root, entry, buffers, values: doc.custom.values() })
    }

    pub fn main(&self) -> usize {
        self.pinned.unwrap_or(self.active)
    }
    pub fn target(&self) -> &Document {
        &self.docs[self.main()]
    }
    pub fn target_mut(&mut self) -> &mut Document {
        let i = self.main();
        &mut self.docs[i]
    }
    pub fn current(&self) -> &Document {
        &self.docs[self.active]
    }
    pub fn current_mut(&mut self) -> &mut Document {
        &mut self.docs[self.active]
    }
    pub fn owns(&self, location: &surface::Location) -> bool {
        self.owns_path(&location.place.path)
    }
    pub fn owns_path(&self, path: &str) -> bool {
        if self.target().path.is_none() {
            return path == "model.scad";
        }
        self.project.as_ref().and_then(|p| p.relative(Path::new(path))).is_some()
    }

    pub fn open_surface(&mut self, location: &surface::Location) -> Result<(), String> {
        let place = &location.place;
        let statement = location.source.get(place.from..place.to).ok_or("Invalid source range.")?;
        let end = if statement.starts_with(&place.name) { place.from + place.name.len() } else { place.from };
        self.open_source(&place.path, &location.source, place.from..end)
    }

    pub fn open_source(&mut self, path: &str, text: &str, range: std::ops::Range<usize>) -> Result<(), String> {
        let stale = "The source changed. Run the model again.";
        if !self.owns_path(path) || text.get(range.clone()).is_none() {
            return Err(stale.into());
        }
        let main = self.main();
        let i = if self.target().path.is_none() {
            main
        } else {
            let project = self.folder()?;
            let name = project.relative(Path::new(path)).ok_or(stale)?;
            if let Some(i) = self.index(&name) {
                i
            } else {
                let disk = project.read(&name)?;
                if disk != text {
                    return Err(stale.into());
                }
                self.docs.push(Document::new(disk, Some(project.root().join(&name))));
                self.docs.len() - 1
            }
        };
        if self.docs[i].editor.source() != text {
            return Err(stale.into());
        }
        // Keep the clicked assembly visible when drilling into an included module.
        if i != main {
            self.pinned = Some(main);
        }
        self.active = i;
        self.current_mut().editor.select_bytes(range);
        Ok(())
    }
    pub fn edits_source(&self) -> bool {
        source(self.current().name())
    }
    pub fn runnable(&self) -> bool {
        source(self.target().name()) && !self.target().editor.source().trim().is_empty()
    }
    pub fn dirty(&self) -> bool {
        self.docs.iter().any(Document::dirty)
    }
    pub fn modal_open(&self) -> bool {
        self.symbols.is_some() || self.rename.is_some()
    }
    fn folder(&self) -> Result<&Project, String> {
        self.project.as_ref().ok_or_else(|| "Open a project folder first.".into())
    }
    fn asset_code(&self, name: &str) -> String {
        let active = self.current().path.as_deref().and_then(|path| self.project.as_ref()?.relative(path));
        let Some((folder, _)) = active.as_deref().and_then(|p| p.rsplit_once('/')) else {
            return asset_usage(name);
        };
        let common = folder.split('/').zip(name.split('/')).take_while(|(a, b)| a == b).count();
        let path = std::iter::repeat_n("..", folder.split('/').count() - common)
            .chain(name.split('/').skip(common))
            .collect::<Vec<_>>()
            .join("/");
        asset_usage(&path)
    }
    fn index(&self, name: &str) -> Option<usize> {
        let path = self.project.as_ref()?.root().join(name);
        self.docs.iter().position(|d| d.path.as_ref() == Some(&path))
    }
    fn ensure_open(&mut self, name: &str) -> Result<usize, String> {
        if let Some(index) = self.index(name) {
            return Ok(index);
        }
        let project = self.folder()?;
        let doc = Document::new(project.read(name)?, Some(project.root().join(name)));
        if self.docs.len() == 1 && self.docs[0].path.is_none() && !self.docs[0].dirty() {
            self.docs[0] = doc;
            return Ok(0);
        }
        self.docs.push(doc);
        Ok(self.docs.len() - 1)
    }
    fn activate(&mut self, name: &str) -> Result<(), String> {
        self.active = self.ensure_open(name)?;
        Ok(())
    }
    fn pin(&mut self, name: &str) -> Result<(), String> {
        if !source(name) {
            return Err("Choose a SCAD file to run.".into());
        }
        let i = self.ensure_open(name)?;
        self.pinned = if self.pinned == Some(i) { None } else { Some(i) };
        Ok(())
    }
    fn close(&mut self, i: usize) {
        self.docs.remove(i);
        if self.docs.is_empty() {
            self.docs.push(Document::new(String::new(), None));
        }
        if self.active > i {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.pinned = self.pinned.filter(|&p| p != i).map(|p| if p > i { p - 1 } else { p });
    }
    pub fn refresh(&mut self) -> (bool, Option<String>) {
        let mut changed = false;
        let mut error = None;
        for doc in &mut self.docs {
            let status = if let (Some(project), Some(path)) = (&self.project, &doc.path) {
                project
                    .relative(path)
                    .ok_or_else(|| "Invalid project file.".to_string())
                    .and_then(|name| project.program(&name))
                    .map(|_| ())
            } else {
                Ok(())
            };
            match status.and_then(|_| doc.refresh()) {
                Ok(reloaded) => changed |= reloaded,
                Err(e) => error = Some(format!("{} · {e}", doc.name())),
            }
        }
        (changed, error)
    }
    pub fn job(&mut self, mut settings: RunSettings) -> JobInput {
        let main = self.main();
        let target = self.target_mut();
        target.custom.refresh(target.editor.source());
        settings.overrides = target.custom.overrides();
        JobInput {
            settings,
            path: self.target().path.clone(),
            text: self.target().editor.source().to_owned(),
            root: self.project.as_ref().map(|p| p.root().to_path_buf()),
            drafts: self
                .docs
                .iter()
                .enumerate()
                .filter(|(i, d)| *i != main && d.dirty())
                .filter_map(|(_, d)| Some((d.path.clone()?, d.editor.source().as_bytes().to_vec())))
                .collect(),
            ..Default::default()
        }
    }
    fn reload_list(&mut self) {
        if let Some(p) = &self.project {
            self.files = p.list();
        }
    }
    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        let project = self.folder()?;
        let path = project.root().join(name);
        if path.parent() != Some(project.root()) || project.relative(&path).is_none() || name.contains([':', '/', '\\'])
        {
            return Err("Choose a supported project filename.".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(project.root()).map_err(|e| e.to_string())?;
        tmp.write_all(data).and_then(|_| tmp.as_file().sync_all()).map_err(|e| e.to_string())?;
        tmp.persist_noclobber(&path).map_err(|e| format!("Cannot add {name}. {e}"))?;
        Ok(())
    }
    fn new_source(&mut self) -> Result<(), String> {
        let root = self.folder()?.root();
        let name = (1..=10000)
            .map(|i| if i == 1 { "untitled.scad".to_owned() } else { format!("untitled-{i}.scad") })
            .find(|n| !root.join(n).exists())
            .ok_or("Choose a different name.")?;
        self.add(&name, &[])?;
        self.reload_list();
        self.filter.clear();
        self.activate(&name)
    }
    pub fn save_all(&mut self) -> Result<(), String> {
        for d in &mut self.docs {
            if d.dirty() {
                let path = d.path.clone().ok_or("Save the new source first.")?;
                if let Some(p) = &self.project {
                    p.program(&p.relative(&path).ok_or("Invalid project path.")?)?;
                }
                d.save(path)?;
            }
        }
        Ok(())
    }
    pub fn save_as(&mut self, path: PathBuf) -> Result<(), String> {
        if !editable(&path.to_string_lossy()) {
            return Err("Choose a supported text file.".into());
        }
        let canonical = path.canonicalize().ok();
        if self.docs.iter().enumerate().any(|(i, d)| {
            i != self.active
                && d.path
                    .as_ref()
                    .is_some_and(|p| p == &path || canonical.is_some() && p.canonicalize().ok() == canonical)
        }) {
            return Err("That file is already open in another tab.".into());
        }
        let inside = self.project.as_ref().and_then(|p| p.relative(&path)).is_some();
        if !inside {
            if self.docs.iter().enumerate().any(|(i, d)| i != self.active && d.dirty()) {
                return Err("Save changes in the other tabs before switching project folders.".into());
            }
            let project = Project::new(path.parent().ok_or("Missing project folder.")?)
                .map_err(|e| e.to_string())?
                .with_markdown();
            self.current_mut().save(path)?;
            let active = self.docs.remove(self.active);
            self.docs = vec![active];
            self.active = 0;
            self.pinned = None;
            self.project = Some(project);
            self.filter.clear();
            self.rename = None;
        } else {
            self.current_mut().save(path)?;
            if self.pinned == Some(self.active) && !source(self.current().name()) {
                self.pinned = None;
            }
        }
        self.reload_list();
        Ok(())
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if to.split(['/', '\\']).any(|c| c.is_empty() || c == "." || c == ".." || c.contains(':'))
            || !editable(to) && editable(from)
        {
            return Err("Choose a valid relative project filename.".into());
        }
        let i = self.index(from);
        let project = self.folder()?;
        let new = project.root().join(to);
        if project.relative(&new).is_none() {
            return Err("Choose a supported filename.".into());
        }
        project.rename(from, to)?;
        if self.asset.as_deref() == Some(from) {
            self.asset = None;
        }
        self.filter.clear();
        if let Some(i) = i {
            self.docs[i].path = Some(new);
            if !source(to) && self.pinned == Some(i) {
                self.pinned = None;
            }
        }
        self.reload_list();
        Ok(())
    }
}

#[derive(Debug)]
enum Action {
    Open(String),
    Pin(String),
    Delete(String),
    Rename(String),
    New,
    Add,
    Refresh,
}

impl Workbench {
    /// Tab indices are valid until the next change to the editor's tabs.
    pub fn customizer_models(&mut self) -> Vec<(usize, String)> {
        self.workspace.customizer_models()
    }

    /// Borrow any SCAD file by tab index, including files without parameters. Leave the selection and pin unchanged.
    pub fn editor_model(&mut self, index: usize) -> Result<EditorModel<'_>, String> {
        self.workspace.editor_model(index)
    }

    /// Current render target, including any unsaved buffers and parameter overrides.
    pub fn current_model(&mut self) -> Result<EditorModel<'_>, String> {
        self.workspace.editor_model(self.workspace.main())
    }

    /// Document identity is valid only in this process. Never save it in a project.
    pub fn model_target(&self) -> (u64, &str) {
        let doc = self.workspace.target();
        (doc.editor.document, doc.name())
    }

    /// Prompt before the host writes an editable copy or switches the source tree.
    /// Returning false leaves the existing editor and destination folder untouched.
    pub fn open_model_project(
        &mut self,
        prepare: impl FnOnce() -> Result<(PathBuf, PathBuf), String>,
    ) -> Result<bool, String> {
        if self.projects.busy() {
            return Err("Wait for the current project to finish opening.".into());
        }
        if (self.dirty() || self.workspace.docs.iter().any(|d| !d.custom.values().is_empty()))
            && rfd::MessageDialog::new()
                .set_title("Open a different SCAD project?")
                .set_description("This closes all SCAD tabs and discards any unsaved code and preview values.")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return Ok(false);
        }
        let (folder, path) = prepare()?;
        let next = Workspace::open(&folder, Some(&path))?;
        self.use_project(next);
        Ok(true)
    }

    pub fn open_folder(&mut self, root: &Path, wanted: Option<&Path>) -> Result<(), String> {
        let next = Workspace::open(root, wanted)?;
        if self.can_close() {
            self.use_project(next);
        }
        Ok(())
    }
    pub fn new_source(&mut self) -> Result<(), String> {
        if self.workspace.project.is_some() {
            self.workspace.new_source()?;
        } else if self.can_close() {
            self.workspace = Workspace::scratch(String::new());
        } else {
            return Ok(());
        }
        self.reset();
        Ok(())
    }
    fn file_action(&mut self, action: Action) -> Result<(), String> {
        let ws = &mut self.workspace;
        match action {
            Action::Open(name) if !editable(&name) => {
                ws.asset = (ws.asset.as_ref() != Some(&name)).then_some(name);
                return Ok(());
            }
            Action::Open(name) => {
                ws.asset = None;
                ws.activate(&name)?;
            }
            Action::Pin(name) => ws.pin(&name)?,
            Action::New => return self.new_source(),
            Action::Refresh => ws.reload_list(),
            Action::Add => {
                let Some(files) = rfd::FileDialog::new().pick_files() else {
                    return Ok(());
                };
                let mut changed = false;
                let result = ws.add_picked(&files, &mut changed);
                if changed {
                    self.reset();
                }
                return result;
            }
            Action::Rename(name) => {
                ws.rename = Some((name.clone(), name, true));
                return Ok(());
            }
            Action::Delete(name) => {
                let i = ws.index(&name);
                if rfd::MessageDialog::new()
                    .set_title("Delete project file")
                    .set_description(format!("Delete {name} and discard any unsaved changes? This cannot be undone."))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    != rfd::MessageDialogResult::Yes
                {
                    return Ok(());
                }
                ws.folder()?.remove(&name)?;
                if let Some(i) = i {
                    ws.close(i);
                }
                ws.reload_list();
            }
        }
        self.reset();
        Ok(())
    }
    pub(super) fn file_list(&mut self, ui: &mut Ui) {
        let ws = &mut self.workspace;
        let Some(p) = &ws.project else {
            ui.strong("Files");
            let name = ws.current().name();
            let button =
                egui::Button::new((file_icon(name).image(ui), name, egui::Atom::grow())).selected(true).truncate();
            if ui.add_sized([ui.available_width(), 25.], button).on_hover_text(name).clicked() {
                ws.current_mut().editor.focus_requested = true;
            }
            return;
        };
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Files");
            if Icon::FilePlus.tool(ui, "New file").clicked() {
                action = Some(Action::New);
            }
            if Icon::Upload.tool(ui, "Add files").clicked() {
                action = Some(Action::Add);
            }
            if Icon::RefreshCw.tool(ui, "Refresh").clicked() {
                action = Some(Action::Refresh);
            }
        });
        ui.small(p.root().file_name().unwrap_or_default().to_string_lossy());
        if ws.files.len() > 4 || !ws.filter.is_empty() {
            ui.add(egui::TextEdit::singleline(&mut ws.filter).hint_text("Filter files").desired_width(f32::INFINITY));
        }
        let filter = ws.filter.trim().to_lowercase();
        for name in ws.files.iter().filter(|n| n.to_lowercase().contains(&filter)) {
            let index = ws.index(name);
            let pinned = index.is_some() && index == ws.pinned;
            let dirty = index.is_some_and(|i| ws.docs[i].dirty());
            ui.horizontal(|ui| {
                let label = format!("{}{}", name, if dirty { " •" } else { "" });
                let width = (ui.available_width() - if pinned { 54. } else { 33. }).max(30.);
                let button = egui::Button::new((file_icon(name).image(ui), label, egui::Atom::grow()))
                    .selected(index == Some(ws.active))
                    .frame_when_inactive(index == Some(ws.active))
                    .truncate();
                let r = ui.add_sized([width, 25.], button).on_hover_text(name);
                if pinned {
                    ui.add(Icon::Pin.image(ui)).on_hover_text("Always run this file");
                }
                if r.double_clicked() {
                    action = Some(Action::Rename(name.clone()));
                } else if r.clicked() {
                    action = Some(Action::Open(name.clone()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("···", |ui| {
                        if source(name)
                            && ui
                                .button(if pinned { "Run the open file again" } else { "Always run this file" })
                                .clicked()
                        {
                            action = Some(Action::Pin(name.clone()));
                            ui.close();
                        }
                        if ui.button("Rename").clicked() {
                            action = Some(Action::Rename(name.clone()));
                            ui.close();
                        }
                        if ui.button("Delete").clicked() {
                            action = Some(Action::Delete(name.clone()));
                            ui.close();
                        }
                    });
                });
            });
            if ws.asset.as_ref() == Some(name) {
                let code = ws.asset_code(name);
                ui.add(egui::Label::new(egui::RichText::new(&code).monospace()).wrap());
                if ui.small_button("Copy code").clicked() {
                    ui.ctx().copy_text(code);
                }
            }
        }
        if !filter.is_empty() && !ws.files.iter().any(|n| n.to_lowercase().contains(&filter)) {
            ui.small("No matching files.");
        }
        if let Some(action) = action {
            self.file_error = self.file_action(action).err();
        }
    }
    pub(super) fn tabs(&mut self, ui: &mut Ui) {
        let ws = &mut self.workspace;
        let mut select = None;
        let mut close = None;
        egui::ScrollArea::horizontal().id_salt("scad-tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, d) in ws.docs.iter().enumerate() {
                    let label = format!(
                        "{}{}{}",
                        if ws.pinned == Some(i) { "▶ " } else { "" },
                        d.name(),
                        if d.dirty() { " •" } else { "" }
                    );
                    if ui
                        .selectable_label(i == ws.active, label)
                        .on_hover_text(
                            d.path.as_deref().unwrap_or_else(|| Path::new("Untitled.scad")).to_string_lossy(),
                        )
                        .clicked()
                    {
                        select = Some(i);
                    }
                    if ui.small_button("×").on_hover_text(format!("Close {}", d.name())).clicked() {
                        close = Some(i);
                    }
                }
            });
        });
        if let Some(i) = close
            && ws.docs[i].confirm_close()
        {
            ws.close(i);
            self.reset();
        } else if let Some(i) = select
            && ws.active != i
        {
            ws.active = i;
            self.reset();
        }
        if let Some((from, to, focus)) = &mut self.workspace.rename {
            let mut submit = false;
            let mut cancel = false;
            let dialog = egui::Modal::new(egui::Id::unique("rename-project-file")).show(ui.ctx(), |ui| {
                ui.heading("New name");
                let mut input = egui::TextEdit::singleline(to).desired_width(300.).show(ui);
                if std::mem::take(focus) {
                    input.response.request_focus();
                    let base = to.rsplit('/').next().unwrap_or(to);
                    let start = to.chars().count() - base.chars().count();
                    let stem = Path::new(base).file_stem().and_then(|s| s.to_str()).unwrap_or(base);
                    input.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(start),
                        egui::text::CCursor::new(start + stem.chars().count()),
                    )));
                    input.state.store(ui.ctx(), input.response.id);
                }
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    submit = ui.button("Rename").clicked()
                        || input.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
            });
            if submit {
                let (from, to) = (from.clone(), to.trim().replace('\\', "/"));
                self.workspace.rename = None;
                match self.workspace.rename(&from, &to) {
                    Ok(()) => self.reset(),
                    Err(e) => self.file_error = Some(e),
                }
            } else if cancel || dialog.should_close() {
                self.workspace.rename = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customizer_lists_open_models_and_preserves_editor_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("parts")).unwrap();
        fs::write(root.join("parts/main.scad"), "width=2; cube(width);").unwrap();
        fs::write(root.join("main.scad"), "height=3; cube(height);").unwrap();
        fs::write(root.join("plain.scad"), "cube(1);").unwrap();
        let mut ws = Workspace::open(root, Some(&root.join("parts/main.scad"))).unwrap();
        ws.pin("parts/main.scad").unwrap();
        ws.target_mut().custom.set_test_width(7.);
        ws.activate("main.scad").unwrap();
        ws.current_mut().editor.source = "height=5; cube(height);".into();
        ws.activate("plain.scad").unwrap();
        assert_eq!(ws.customizer_models(), vec![(0, "parts/main.scad".into()), (1, "main.scad".into())]);
        let model = ws.editor_model(0).unwrap();
        assert_eq!(model.entry, "parts/main.scad");
        assert_eq!(model.values["width"], Literal::Number(7.));
        assert_eq!(model.buffers["main.scad"], b"height=5; cube(height);");
        assert_eq!((ws.main(), ws.active), (0, 2));
        assert!(ws.dirty());
    }

    #[test]
    fn only_user_edits_make_the_starter_a_customizer_model() {
        let mut ws = Workspace::scratch("width=1; cube(width);".into());
        assert!(ws.customizer_models().is_empty());
        ws.current_mut().editor.source = "width=2; cube(width);".into();
        assert_eq!(ws.customizer_models(), vec![(0, "Untitled.scad".into())]);
        assert!(ws.editor_model(0).unwrap().root.is_none());
        ws.current_mut().editor.source = "cube(4);".into();
        assert!(ws.editor_model(0).unwrap().values.is_empty());
        assert!(ws.customizer_models().is_empty());
    }

    #[test]
    fn pinned_source_renders_all_drafts_with_the_project_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("parts")).unwrap();
        let source = root.join("parts/main.scad");
        let data = root.join("dims.scad");
        fs::write(&source, "include <../dims.scad>\ncube(width);").unwrap();
        fs::write(&data, "width=3;").unwrap();
        let mut ws = Workspace::open(root, Some(&source)).unwrap();
        ws.pin("parts/main.scad").unwrap();
        ws.current_mut().editor.source = "include <../dims.scad>\ncube([width,4,6]);".into();
        ws.activate("dims.scad").unwrap();
        ws.current_mut().editor.source = "width=12;".into();
        assert_eq!(ws.docs.len(), 2);
        assert_ne!(ws.docs[0].editor.document, ws.docs[1].editor.document);
        let mut w = Workbench::new(egui::Context::default());
        w.workspace = ws;
        let id = w.model_target().0;
        let preview = w.current_model().unwrap();
        assert_eq!(preview.document, id);
        assert_eq!(preview.entry, "parts/main.scad");
        assert!(preview.values.is_empty());
        assert_eq!(preview.buffers["dims.scad"], b"width=12;");
        assert_eq!(w.workspace.current().name(), "dims.scad");
        let ws = &mut w.workspace;
        let mut engine = Service::default();
        let check = |engine: &mut Service, ws: &mut Workspace| {
            let model = build(engine, ws.job(Default::default()), &|| false).unwrap();
            let Geometry::Solid(m) = model.geometry.as_ref() else { panic!() };
            m.bounds().unwrap().size()
        };
        assert_eq!(check(&mut engine, ws), [12., 4., 6.]);
        assert_eq!(fs::read_to_string(&data).unwrap(), "width=3;");
        assert!(ws.dirty());
        ws.save_all().unwrap();
        assert!(!ws.dirty());
        assert_eq!(fs::read_to_string(&data).unwrap(), "width=12;");
        fs::write(&data, "width=18;").unwrap();
        assert_eq!(ws.refresh(), (true, None));
        assert_eq!(check(&mut engine, ws), [18., 4., 6.]);
        ws.current_mut().editor.source = "width=8;".into();
        ws.activate("parts/main.scad").unwrap();
        fs::write(&data, "width=22;").unwrap();
        assert!(ws.refresh().1.unwrap().contains("dims.scad"));
        assert!(ws.save_all().is_err());
        assert_eq!(fs::read_to_string(&data).unwrap(), "width=22;");
        assert_eq!(check(&mut engine, ws), [8., 4., 6.]);
        ws.close(1);
        assert_eq!(check(&mut engine, ws), [22., 4., 6.]);
    }

    #[test]
    fn project_file_operations_preserve_drafts_and_tab_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path(), None).unwrap();
        ws.new_source().unwrap();
        ws.current_mut().editor.source = "cube(1);".into();
        ws.rename("untitled.scad", "sub/部品.scad").unwrap();
        ws.add("other.scad", b"cube(2);").unwrap();
        assert!(ws.add("other.scad", b"cube(3);").is_err());
        assert!(ws.add("../outside.scad", b"").is_err());
        assert!(ws.rename("other.scad", "../outside.scad").is_err());
        ws.pin("other.scad").unwrap();
        assert!(ws.save_as(dir.path().join("other.scad")).is_err());
        assert_eq!(ws.target().name(), "other.scad");
        assert_eq!(ws.current().editor.source(), "cube(1);");
        ws.save_all().unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("sub/部品.scad")).unwrap(), "cube(1);");
        ws.close(0);
        assert_eq!(ws.pinned, Some(0));
        assert_eq!(ws.current().name(), "other.scad");
        ws.close(0);
        assert_eq!(ws.pinned, None);
        assert!(!ws.runnable());
    }

    #[test]
    fn save_as_switches_projects_only_when_other_tabs_are_clean() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("new.scad");
        let mut ws = Workspace::open(dir.path(), None).unwrap();
        ws.new_source().unwrap();
        ws.current_mut().editor.source = "cube(1);".into();
        ws.add("other.scad", b"cube(2);").unwrap();
        ws.activate("other.scad").unwrap();
        ws.current_mut().editor.source = "cube(3);".into();
        assert!(ws.save_as(dest.clone()).is_err());
        assert!(!dest.exists());
        ws.activate("untitled.scad").unwrap();
        ws.current_mut().save(dir.path().join("untitled.scad")).unwrap();
        ws.activate("other.scad").unwrap();
        ws.save_as(dest.clone()).unwrap();
        assert_eq!(ws.docs.len(), 1);
        assert!(!ws.dirty());
        ws.current_mut().editor.source = "cube(4);".into();
        ws.save_all().unwrap();
        assert_eq!(fs::read_to_string(dest).unwrap(), "cube(4);");
        assert_eq!(fs::read_to_string(dir.path().join("other.scad")).unwrap(), "cube(2);");
        ws.pin("new.scad").unwrap();
        ws.save_as(out.path().join("notes.txt")).unwrap();
        assert_eq!(ws.pinned, None);
    }
}
