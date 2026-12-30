use super::SourceEditor;
use egui::{Key, Modifiers, Ui};
use egui_wgpu::RenderState;
use scad_engine::{DiskFiles, Geometry, LogLine, MemoryFiles, MessageKind, normalize_path};
use scad_service::{RunSettings, Service};
mod console;
mod modeling;
mod status;
use console::Log;
mod commands;
mod controls;
mod examples;
mod icons;
mod libraries;
pub mod shell;
pub use icons::Icon;
pub use libraries::model_files;
mod navigation;
mod parameters;
mod preferences;
mod print;
mod project;
pub use project::EditorModel;
mod queue;
pub use queue::PrintPart;
mod surface;
use controls::Controls;
use project::{
    Workspace,
    symbols::{assist, completion},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use surface::Request;
use workbox_cad_ui::SolidView;

fn component(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !((device.starts_with("COM") || device.starts_with("LPT"))
            && device[3..].chars().count() == 1
            && device.ends_with(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³']))
}

struct Document {
    custom: parameters::Customizer,
    editor: SourceEditor,
    path: Option<PathBuf>,
    saved: String,
}

impl Document {
    fn new(text: String, path: Option<PathBuf>) -> Self {
        let mut doc =
            Self { custom: Default::default(), editor: SourceEditor::default(), path: None, saved: String::new() };
        doc.load(text, path);
        doc
    }
    fn load(&mut self, text: String, path: Option<PathBuf>) {
        self.saved = text.clone();
        self.path = path;
        self.custom = Default::default();
        self.editor.load(text);
    }
    fn dirty(&self) -> bool {
        self.editor.source() != self.saved
    }
    fn save(&mut self, path: PathBuf) -> Result<(), String> {
        let text = self.editor.source();
        let same_file = self.path.as_ref().is_some_and(|old| {
            old == &path || old.canonicalize().is_ok_and(|p| path.canonicalize().as_ref().ok() == Some(&p))
        });
        let expected = if same_file { Some(self.saved.as_bytes()) } else { None };
        write(&path, text.as_bytes(), expected)?;
        self.saved = text.to_owned();
        self.path = Some(path);
        Ok(())
    }
    fn refresh(&mut self) -> Result<bool, String> {
        let Some(path) = &self.path else { return Ok(false) };
        let next = fs::read_to_string(path).map_err(|e| e.to_string())?;
        if next == self.saved {
            return Ok(false);
        }
        if self.dirty() {
            return Err("File changed on disk. Save a copy or reopen the file.".into());
        }
        self.load(next, Some(path.clone()));
        Ok(true)
    }
}

fn write(path: &Path, data: &[u8], expected: Option<&[u8]>) -> Result<(), String> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Select a file.")?).map_err(|e| e.to_string())?;
    tmp.write_all(data).and_then(|_| tmp.as_file().sync_all()).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let guard = if expected.is_some() {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclude in-place writers while comparing the on-disk contents.
        Some(fs::OpenOptions::new().read(true).share_mode(1 | 4).open(path).map_err(|e| e.to_string())?)
    } else {
        None
    };
    if let Some(old) = expected
        && fs::read(path).map_err(|e| e.to_string())? != old
    {
        return Err("File changed on disk. Save a copy instead.".into());
    }
    #[cfg(windows)]
    if guard.is_some() {
        // std can rename over a shared destination while the guard is held.
        // Clear FILE_ATTRIBUTE_TEMPORARY before handing the file to std.
        let (file, staged) = tmp.keep().map_err(|e| e.to_string())?;
        drop(file);
        if let Err(e) = fs::rename(&staged, path) {
            let _ = fs::remove_file(staged);
            return Err(e.to_string());
        }
        return Ok(());
    }
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

struct Model {
    elapsed: Duration,
    preview: bool,
    dependencies: u64,
    geometry: Arc<Geometry>,
    outline: Vec<scad_engine::Call>,
    complete_outline: bool,
    export: Option<(PathBuf, Vec<u8>)>,
    report: Option<scad_check::Report>,
}
type Output = Result<Model, String>;

#[cfg(test)]
fn build(engine: &mut Service, input: JobInput, cancelled: &(dyn Fn() -> bool + Sync)) -> Output {
    render(engine, input, cancelled, &mut Log::default()).map(|(model, _)| model)
}

fn render(
    engine: &mut Service,
    input: JobInput,
    cancelled: &(dyn Fn() -> bool + Sync),
    log: &mut Log,
) -> Result<(Model, scad_engine::Outcome), String> {
    let started = Instant::now();
    let JobInput { text, path, settings, export, check, root, drafts, .. } = input;
    let libraries = input.libraries;
    let mut memory = MemoryFiles::default();
    let mut disk;
    let name;
    let files: &(dyn scad_engine::FileSource + Sync) = if let Some(path) = path.as_deref() {
        disk = DiskFiles::new()
            .restricted_to(root.as_deref().or_else(|| path.parent()).ok_or("Missing project folder.")?)
            .map_err(|e| e.to_string())?;
        name = normalize_path(&path.to_string_lossy());
        for (path, bytes) in drafts {
            disk.unsaved.insert(&normalize_path(&path.to_string_lossy()), bytes);
        }
        disk.unsaved.insert(&name, text.into_bytes());
        &disk
    } else {
        name = String::from("model.scad");
        memory.insert(&name, text.into_bytes());
        &memory
    };
    let files = libraries::Files { base: files, folder: libraries.as_deref() };
    let mut outcome = engine.run(&files, &name, &settings, cancelled);
    let failed = outcome.has_errors();
    if failed || outcome.aborted {
        *log = Log::collect(&outcome);
        return Err(if failed { "Run failed." } else { "Preview canceled." }.into());
    }
    // STEP conversion can add messages even if the export fails.
    let export = export.map(|(path, format)| {
        let mut bytes = engine.export(&mut outcome, format, cancelled)?;
        if format == "3mf"
            && let Some(apply) = input.profile
        {
            bytes = apply(bytes)?;
        }
        Ok::<_, String>((path, bytes))
    });
    *log = Log::collect(&outcome);
    let export = export.transpose()?;
    let (outline, complete_outline) = outcome.outline(3000);
    let geometry = outcome.rendered.geometry.clone().ok_or("No geometry.")?;
    let report = if let Some(printer) = check {
        printer.validate()?;
        let Geometry::Solid(mesh) = geometry.as_ref() else { return Err("Print check requires a solid.".into()) };
        scad_check::check(mesh, &printer, cancelled)
    } else {
        None
    };
    let dependencies = queue::dependency_stamp(&outcome);
    Ok((
        Model {
            elapsed: started.elapsed(),
            preview: settings.preview,
            geometry,
            outline,
            complete_outline,
            export,
            report,
            dependencies,
        },
        outcome,
    ))
}

#[derive(Clone, Default)]
struct JobInput {
    libraries: Option<PathBuf>,
    root: Option<PathBuf>,
    drafts: Vec<(PathBuf, Vec<u8>)>,
    settings: RunSettings,
    export: Option<(PathBuf, &'static str)>,
    profile: Option<queue::Profile>,
    check: Option<scad_check::Settings>,
    revision: u64,
    text: String,
    path: Option<PathBuf>,
}

pub struct Workbench {
    assist: assist::Help,
    completion: completion::Menu,
    palette: Option<commands::Palette>,
    pending_command: Option<commands::Action>,
    prefs: preferences::Preferences,
    controls: Controls,
    queue: queue::Queue,
    print: print::Panel,
    assistant: project::assistant::Setup,
    share: Option<project::share::Dialog>,
    projects: project::browser::Browser,
    examples: examples::Browser,
    libraries: libraries::Browser,
    workspace: Workspace,
    view: SolidView,
    displayed_document: Option<u64>,
    current: Option<Model>,
    error: Option<String>,
    file_error: Option<String>,
    disk_error: Option<String>,
    next_check: Instant,
    pending: Option<Instant>,
    started: Option<Instant>,
    revision: Arc<AtomicU64>,
    sender: mpsc::Sender<Request>,
    inspector: Option<surface::Inspector>,
    modeling: Option<modeling::Tool>,
    log: Log,
    replies: mpsc::Receiver<(u64, Output, Log)>,
}

impl Workbench {
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_starter(ctx, examples::starter().into())
    }

    /// Create an untitled document with a clean baseline for the host's starter model.
    pub fn with_starter(ctx: egui::Context, text: String) -> Self {
        let revision = Arc::new(AtomicU64::new(0));
        let live = revision.clone();
        let (sender, requests) = mpsc::channel::<Request>();
        let (results, replies) = mpsc::channel();
        std::thread::spawn(move || surface::worker(ctx, live, requests, results));
        let mut view = SolidView::default();
        Self {
            assist: Default::default(),
            completion: Default::default(),
            palette: None,
            pending_command: None,
            prefs: preferences::Preferences::init(&mut view),
            inspector: None,
            modeling: None,
            controls: Controls::default(),
            queue: Default::default(),
            print: Default::default(),
            assistant: Default::default(),
            share: None,
            projects: Default::default(),
            examples: Default::default(),
            libraries: Default::default(),
            workspace: Workspace::scratch(text),
            view,
            displayed_document: None,
            current: None,
            error: None,
            file_error: None,
            disk_error: None,
            next_check: Instant::now(),
            pending: Some(Instant::now()),
            started: None,
            revision,
            sender,
            log: Log::default(),
            replies,
        }
    }

    /// Register a bundled host typeface before the first frame. The render
    /// worker processes fonts and render requests in submission order.
    pub fn add_font(&self, bytes: Vec<u8>) -> Result<(), String> {
        self.sender.send(Request::Font(bytes)).map_err(|_| "SCAD worker stopped.".into())
    }

    pub fn ready(&self) -> bool {
        self.current.is_some()
    }
    pub fn solid_size(&self) -> Option<[f64; 3]> {
        let Geometry::Solid(mesh) = self.current.as_ref()?.geometry.as_ref() else { return None };
        Some(mesh.bounds()?.size())
    }
    pub fn dirty(&self) -> bool {
        self.workspace.dirty()
    }

    pub fn can_close(&self) -> bool {
        if self.projects.busy() {
            return false;
        }
        !self.dirty()
            || rfd::MessageDialog::new()
                .set_title("Unsaved SCAD changes")
                .set_description("Discard unsaved changes in all SCAD tabs?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
    }

    /// Open Find using a literal query or the active selection.
    pub fn show_find(&mut self, text: Option<&str>) {
        self.workspace.current_mut().editor.request_find(text);
    }

    pub fn set_source(&mut self, text: String) {
        self.workspace = Workspace::scratch(String::new());
        self.workspace.current_mut().editor.load(text);
        self.reset();
    }

    fn reset(&mut self) {
        self.assist.clear();
        self.prefs.follow = None;
        self.file_error = None;
        self.disk_error = None;
        if self.displayed_document != Some(self.model_target().0) {
            let options = *self.view.options();
            self.view = Default::default();
            *self.view.options() = options;
            self.displayed_document = None;
        }
        self.print.invalidate(&mut self.view);
        self.print = Default::default();
        self.controls.reset();
        self.schedule(Duration::ZERO);
    }

    fn stop(&mut self) {
        self.prefs.follow = None;
        self.inspector = None;
        self.modeling = None;
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.pending = None;
        self.controls.running = false;
        self.controls.export = None;
        self.controls.check = false;
        self.controls.playing = false;
    }
    fn schedule(&mut self, delay: Duration) {
        self.print.invalidate(&mut self.view);
        self.log = Log::default();
        self.inspector = None;
        self.modeling = None;
        if !self.workspace.runnable() {
            self.stop();
            self.current = None;
            self.error = None;
            return;
        }
        self.controls.running = true;
        self.controls.preview = true;
        self.controls.export = None;
        self.controls.check = false;
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.started = None;
        self.pending = Some(Instant::now() + delay);
        self.current = None;
        self.error = None;
    }

    fn tick(&mut self, ctx: &egui::Context, gpu: &RenderState) {
        if self.workspace.docs.iter().any(|d| d.path.is_some()) {
            if Instant::now() >= self.next_check {
                self.next_check = Instant::now() + Duration::from_secs(1);
                // Refresh reloads the existing paths and assigns fresh editor IDs.
                let displayed = self.displayed_document == Some(self.model_target().0);
                let (changed, error) = self.workspace.refresh();
                if changed {
                    if displayed {
                        self.displayed_document = Some(self.model_target().0);
                    }
                    self.reset();
                }
                self.disk_error = error;
            }
            ctx.request_repaint_after(self.next_check.saturating_duration_since(Instant::now()));
        }
        let revision = self.revision.load(Ordering::Acquire);
        if let Some(deadline) = self.pending {
            if Instant::now() >= deadline {
                self.pending = None;
                self.started = Some(Instant::now());
                let job = self.workspace.job(self.controls.settings());
                if self
                    .sender
                    .send(Request::Render(Box::new(JobInput {
                        export: self.controls.export.take(),
                        profile: self.queue.profile.clone(),
                        check: self.controls.check.then(|| self.controls.printer.clone()),
                        revision,
                        libraries: libraries::root(),
                        ..job
                    })))
                    .is_err()
                {
                    self.controls.running = false;
                    self.error = Some("The SCAD worker stopped.".into());
                }
            } else {
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            }
        }
        if self.controls.running && self.error.is_none() && self.pending.is_none() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        loop {
            let (id, result, log) = match self.replies.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error = Some("The SCAD worker stopped.".into());
                    break;
                }
            };
            if id != revision {
                continue;
            }
            self.controls.running = false;
            self.log = log;
            match result.and_then(|mut model| {
                if let Some((path, data)) = model.export.take() {
                    self.file_error = write(&path, &data, None).err();
                }
                self.view.replace_model(gpu, model.geometry.clone())?;
                // Only initial display and explicit camera actions should frame the model.
                self.view.set_fixed_frame(true);
                self.displayed_document = Some(self.model_target().0);
                Ok(model)
            }) {
                Ok(mut model) => {
                    if let Some(report) = model.report.take() {
                        self.print.set(report);
                    }
                    self.controls.flat = matches!(model.geometry.as_ref(), Geometry::Flat(_));
                    self.controls.frame_ready(Instant::now());
                    self.current = Some(model);
                }
                Err(message) => self.error = Some(message),
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, gpu: &RenderState) {
        let key = egui::Id::unique("standalone-mark");
        let logo = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
            let mark = shell::standalone_mark(ui.ctx());
            ui.ctx().data_mut(|d| d.insert_temp(key, mark.clone()));
            mark
        });
        self.show_hosted(
            ui,
            gpu,
            &shell::Host {
                navigation: None,
                thumbnail: None,
                mark: logo.id(),
                apps: &[shell::SCAD],
                utilities: &[],
                version: env!("CARGO_PKG_VERSION"),
            },
        );
    }
    pub fn show_hosted(&mut self, ui: &mut Ui, gpu: &RenderState, host: &shell::Host<'_>) {
        self.toolbar(ui, gpu, host);
        icons::theme(ui);
        self.status_bar(ui);
        use workbox_cad_ui::theme::{SINGLE_PANE_WIDTH, pane_tabs};
        let narrow = ui.available_width() < SINGLE_PANE_WIDTH;
        let key = egui::Id::unique("scad-compact-pane");
        let mut page = ui.data(|data| data.get_temp::<usize>(key)).unwrap_or(0);
        if narrow {
            let names: &[&str] =
                if self.workspace.runnable() { &["Code", "Model", "Parameters"] } else { &["Code", "Model"] };
            if page >= names.len() {
                page = 0;
            }
            let status = (self.print.open, self.file_error.is_some() || self.disk_error.is_some());
            let previous = ui.data_mut(|data| {
                let id = key.with("status");
                let old = data.get_temp::<(bool, bool)>(id).unwrap_or_default();
                data.insert_temp(id, status);
                old
            });
            if status.1 && !previous.1 {
                page = 0;
            } else if status.0 && !previous.0 {
                page = 1;
            }
            page = pane_tabs(ui, "scad-pane-tabs", names, page);
            ui.data_mut(|data| data.insert_temp(key, page));
        }
        if !narrow || page == 0 {
            self.navigation(ui);
            self.reference(ui);
        }
        if !narrow {
            self.customizer(ui);
        } else if page == 2 {
            self.parameter_panel(ui, true);
        }
        if !narrow || page == 0 {
            let editor = |ui: &mut Ui| {
                self.console(ui);
                let id = ui.make_persistent_id(("scad-source", self.workspace.current().editor.document));
                let focused = ui.memory(|m| m.has_focus(id)) && !self.modal_open();
                ui.horizontal(|ui| {
                    self.workspace.symbol_menu(ui, focused);
                    self.tabs(ui);
                });
                let (size, wrap) = self.prefs.editor();
                let enabled = !self.modal_open() && self.workspace.edits_source();
                let (changed, moved, anchor) = self.completion.editor(ui, &mut self.workspace, size, wrap, enabled);
                let doc = self.workspace.current().editor.document;
                if changed {
                    self.edited();
                }
                if !enabled || self.completion.visible() {
                    self.assist.clear();
                } else {
                    self.assist.update(ui, &mut self.workspace, anchor, changed, moved);
                }
                if self.prefs.follows() && (moved || changed) && self.workspace.active == self.workspace.main() {
                    self.prefs.follow = Some((doc, Instant::now() + Duration::from_millis(200)));
                }
            };
            if narrow {
                egui::CentralPanel::default().show(ui, editor);
            } else {
                egui::Panel::left("scad-editor")
                    .default_size(445.0_f32.min(ui.available_width() * 0.48))
                    .resizable(true)
                    .size_range(235.0..=ui.available_width().max(470.) * 0.55)
                    .show(ui, editor);
            }
        }
        self.tick(ui.ctx(), gpu);
        self.follow_cursor(ui.ctx());
        if !narrow || page == 1 {
            self.panels(ui, gpu);
        }
        self.project_dialog(ui.ctx());
        self.examples_dialog(ui);
        self.libraries_dialog(ui.ctx());
        self.symbols(ui.ctx());
        self.settings_dialog(ui.ctx());
        self.share_dialog(ui.ctx());
        self.command_dialog(ui.ctx());
        self.assistant_dialog(ui.ctx());
    }
}

impl Drop for Workbench {
    fn drop(&mut self) {
        self.revision.store(u64::MAX, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_edits_reload_clean_documents_and_protect_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.scad");
        let mut doc = Document::new("cube(1);".into(), None);
        doc.save(path.clone()).unwrap();
        doc.editor.load("cube(1.5);".into());
        doc.save(path.clone()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "cube(1.5);");
        fs::write(&path, "cube(2);").unwrap();
        assert!(doc.refresh().unwrap());
        assert_eq!(doc.editor.source(), "cube(2);");
        doc.editor.load("cube(3);".into());
        fs::write(&path, "cube(4);").unwrap();
        assert!(doc.refresh().is_err());
        assert!(doc.save(path.clone()).is_err());
        assert_eq!(doc.editor.source(), "cube(3);");
        assert_eq!(fs::read_to_string(path).unwrap(), "cube(4);");
    }
    #[test]
    fn starter_is_clean_but_replacing_its_source_requires_confirmation() {
        let mut wb = Workbench::with_starter(Default::default(), "cube(1);".into());
        assert!(!wb.dirty());
        wb.set_source("cube(2);".into());
        assert!(wb.dirty());
    }
    #[test]
    fn preview_render_export_and_printer_use_the_same_service() {
        let mut service = Service::default();
        for preview in [true, false] {
            let model = build(
                &mut service,
                JobInput {
                    text: "width=1;cube([$preview?2:4,width,10*$t]);".into(),
                    settings: RunSettings {
                        preview,
                        time: 0.5,
                        overrides: vec![("width".into(), "8".into())],
                        ..Default::default()
                    },
                    check: Some(scad_check::Settings { bed: [1.; 3], ..Default::default() }),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
            let Geometry::Solid(mesh) = model.geometry.as_ref() else { panic!() };
            assert_eq!(mesh.bounds().unwrap().size(), [if preview { 2. } else { 4. }, 8., 5.]);
            assert!(model.report.unwrap().has_errors());
        }
        for (source, formats) in [("cube(2);", controls::SOLID), ("square(4);", controls::FLAT)] {
            for &format in formats {
                let model = build(
                    &mut service,
                    JobInput { text: source.into(), export: Some((PathBuf::new(), format)), ..Default::default() },
                    &|| false,
                )
                .unwrap();
                assert!(!model.export.unwrap().1.is_empty(), "{format}");
            }
        }
    }
    #[test]
    fn only_3mf_uses_the_host_printer_profile() {
        let mut service = Service::default();
        for format in ["stl", "3mf"] {
            let model = build(
                &mut service,
                JobInput {
                    text: "cube(4);".into(),
                    export: Some((PathBuf::new(), format)),
                    profile: Some(Arc::new(|_| Ok(vec![1]))),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
            assert_eq!(model.export.unwrap().1 == [1], format == "3mf");
        }
    }
    #[test]
    fn outline_paths_hide_nested_calls_only_in_the_preview() {
        let mut service = Service::default();
        let mut controls = Controls::default();
        let text = "union(){cube(2);translate([4,0,0])cube(3);}";
        let render = |service: &mut Service, c: &Controls| {
            build(service, JobInput { text: text.into(), settings: c.settings(), ..Default::default() }, &|| false)
                .unwrap()
        };
        let full = render(&mut service, &controls);
        let parent = &full.outline[0];
        let target = &parent.children[1];
        assert!(text[target.place.from..target.place.to].starts_with("translate"));
        controls.nav.hidden.push([parent.nodes.clone(), target.nodes.clone()].concat());
        let partial = render(&mut service, &controls);
        let Geometry::Solid(m) = partial.geometry.as_ref() else { panic!() };
        assert_eq!(m.bounds().unwrap().size(), [2.; 3]);
        controls.export = Some((PathBuf::new(), "stl"));
        let all = render(&mut service, &controls);
        let Geometry::Solid(m) = all.geometry.as_ref() else { panic!() };
        assert_eq!(m.bounds().unwrap().size(), [7., 3., 3.]);
    }
    #[test]
    fn local_includes_use_unsaved_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.scad");
        fs::write(&path, "cube(1);").unwrap();
        fs::write(dir.path().join("sizes.scad"), "width=24;").unwrap();
        let model = build(
            &mut Service::default(),
            JobInput { text: "include <sizes.scad>\ncube(width);".into(), path: Some(path), ..Default::default() },
            &|| false,
        )
        .unwrap();
        let Geometry::Solid(mesh) = &*model.geometry else { panic!() };
        assert_eq!(mesh.bounds().unwrap().size(), [24.; 3]);
    }
}
