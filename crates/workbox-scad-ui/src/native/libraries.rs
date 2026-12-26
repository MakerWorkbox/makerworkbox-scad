//! Suite-managed SCAD libraries. Installed folders are separate from OpenSCAD's own libraries.
use super::*;
use scad_engine::FileSource;
mod install;
use install::Source;

const MARKER: &str = ".workbox-library";
const PREFIX: &str = "@libraries";
pub(super) fn root() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("MakerWorkbox/Desktop/scad/libraries"))
}
fn managed(root: &Path, name: &str) -> bool {
    let path = root.join(name);
    install::valid_folder(name)
        && path.symlink_metadata().is_ok_and(|m| m.is_dir())
        && path.join(MARKER).symlink_metadata().is_ok_and(|m| m.is_file())
        && path.canonicalize().is_ok_and(|p| p.parent() == root.canonicalize().ok().as_deref())
}
fn installed(root: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| managed(root, name))
        .collect();
    names.sort();
    names
}
fn remove(root: &Path, name: &str) -> Result<(), String> {
    if !managed(root, name) {
        return Err("Only libraries installed by Maker Workbox Desktop can be removed.".into());
    }
    let bin = tempfile::Builder::new().prefix(".remove-").tempdir_in(root).map_err(|e| e.to_string())?;
    fs::rename(root.join(name), bin.path().join("library")).map_err(|e| e.to_string())?;
    bin.close().map_err(|e| e.to_string())
}

pub(super) struct Files<'a> {
    pub base: &'a (dyn FileSource + Sync),
    pub folder: Option<&'a Path>,
}
impl FileSource for Files<'_> {
    fn library_paths(&self) -> Vec<String> {
        let mut paths = self.base.library_paths();
        if self.folder.is_some() {
            paths.insert(0, PREFIX.into());
        }
        paths
    }
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        if let Some(bytes) = self.base.read(path) {
            return Some(bytes);
        }
        let relative = path.strip_prefix("@libraries/")?;
        let (name, part) = relative.split_once('/')?;
        let root = self.folder?;
        if !managed(root, name) {
            return None;
        }
        let project = scad_project::Project::new(&root.join(name)).ok()?;
        project.read_data(part).ok().map(Into::into)
    }
}

/// Use the same managed library lookup for server requests and interactive previews.
struct Installed {
    base: DiskFiles,
    folder: Option<PathBuf>,
}
impl Installed {
    fn files(&self) -> Files<'_> {
        Files { base: &self.base, folder: self.folder.as_deref() }
    }
}
impl FileSource for Installed {
    fn library_paths(&self) -> Vec<String> {
        self.files().library_paths()
    }
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        self.files().read(path)
    }
}
pub fn model_files(base: DiskFiles) -> Box<dyn FileSource + Sync> {
    Box::new(Installed { base, folder: root() })
}

enum Event {
    Progress(String),
    Complete(Result<String, String>),
}
#[derive(Default)]
pub(super) struct Browser {
    pub open: bool,
    installed: Vec<String>,
    repo: String,
    revision: String,
    suggested: Option<(String, Source)>,
    remove: Option<String>,
    status: String,
    task: Option<mpsc::Receiver<Event>>,
}
impl Browser {
    fn refresh(&mut self) {
        self.installed = root().map_or_else(Vec::new, |r| installed(&r));
    }
    fn start(&mut self, ctx: &egui::Context, name: String, source: Option<Source>) {
        let Some(root) = root() else {
            self.status = "The local data folder is unavailable.".into();
            return;
        };
        let (send, receive) = mpsc::channel();
        self.task = Some(receive);
        self.status = "Starting…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if let Some(source) = source {
                install::install(&root, &name, source, |text| {
                    let _ = send.send(Event::Progress(text));
                    ctx.request_repaint();
                })
                .map(|()| format!("Added {name}"))
            } else {
                remove(&root, &name).map(|()| format!("Removed {name}"))
            };
            let _ = send.send(Event::Complete(result));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) -> bool {
        while let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(Event::Progress(text)) => self.status = text,
                Ok(Event::Complete(result)) => {
                    self.task = None;
                    self.refresh();
                    let ok = result.is_ok();
                    self.status = result.unwrap_or_else(|e| e);
                    return ok;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task = None;
                    self.status = "The library worker stopped.".into();
                }
            }
        }
        false
    }

    fn content(&mut self, ui: &mut Ui) {
        if let Some((name, source)) = &mut self.suggested {
            ui.label("Library folder name");
            ui.text_edit_singleline(name);
            ui.monospace(format!("include <{name}/file.scad>"));
            let valid = install::valid_folder(name);
            if !valid {
                ui.label("Use letters, numbers, spaces, dots, underscores, or dashes.");
            }
            if matches!(source, Source::Github(..)) {
                ui.label("GitHub will receive the repository and revision.");
            }
            if ui.add_enabled(valid, egui::Button::new("Add library")).clicked() {
                let (name, source) = self.suggested.take().unwrap();
                self.start(ui.ctx(), name, Some(source));
            } else if ui.button("Cancel").clicked() {
                self.suggested = None;
            }
            return;
        }
        if let Some(name) = &self.remove {
            ui.label(format!("Remove {name} from Maker Workbox Desktop? This deletes the installed files."));
            if ui.button("Remove library").clicked() {
                let name = self.remove.take().unwrap();
                self.start(ui.ctx(), name, None);
            } else if ui.button("Cancel").clicked() {
                self.remove = None;
            }
            return;
        }
        let catalog: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../app/src/lib/library-catalog.json"))
                .expect("bundled catalog");
        for item in &catalog {
            let name = item["name"].as_str().unwrap();
            ui.horizontal(|ui| {
                let name_width = (ui.available_width() * 0.24).clamp(88., 126.);
                ui.allocate_ui_with_layout(
                    egui::vec2(name_width, 26.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(name_width);
                        ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate()).on_hover_text(name);
                    },
                );
                let description = (ui.available_width() - 80. - ui.spacing().item_spacing.x).max(70.);
                ui.allocate_ui_with_layout(
                    egui::vec2(description, 26.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(description);
                        ui.add(egui::Label::new(item["description"].as_str().unwrap()).wrap());
                    },
                );
                let existing = self.installed.iter().find(|n| n.eq_ignore_ascii_case(name));
                if let Some(folder) = existing {
                    if ui.button("Remove").clicked() {
                        self.remove = Some(folder.clone())
                    }
                } else if ui.add_sized([64., 25.], egui::Button::new("Add")).clicked() {
                    self.start(ui.ctx(), name.into(), Some(Source::Catalog(item["source"].as_str().unwrap().into())));
                }
            });
            ui.separator();
        }
        for name in &self.installed {
            if !catalog.iter().any(|e| e["name"].as_str().unwrap().eq_ignore_ascii_case(name)) {
                ui.horizontal(|ui| {
                    if ui.button("Remove").clicked() {
                        self.remove = Some(name.clone());
                    }
                    ui.strong(name);
                });
            }
        }
        ui.strong("Public GitHub repository");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.repo)
                    .desired_width(275.)
                    .hint_text("https://github.com/owner/repository"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.revision).desired_width(156.).hint_text("Branch, tag, or commit"),
            );
            if ui.add_enabled(!self.repo.trim().is_empty(), egui::Button::new("Add from GitHub")).clicked() {
                match install::repository(&self.repo) {
                    Ok(repo) => {
                        let name = repo.split_once('/').unwrap().1.to_string();
                        self.suggested = Some((name, Source::Github(repo, self.revision.clone())));
                        self.status.clear();
                    }
                    Err(e) => self.status = e,
                }
            }
        });
        if ui.button("Add from a ZIP file…").clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter("ZIP", &["zip"]).pick_file()
        {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let name = stem.strip_suffix("-main").or_else(|| stem.strip_suffix("-master")).unwrap_or(&stem);
            self.suggested = Some((name.into(), Source::Zip(path)));
            self.status.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ui.monospace("include <BOSL2/std.scad>");
            ui.weak("Catalog versions from jsDelivr. Downloads from GitHub.");
        });
    }
}

impl Workbench {
    pub fn show_libraries(&mut self) {
        self.libraries.open = true;
        self.libraries.refresh();
    }
    pub(super) fn libraries_dialog(&mut self, ctx: &egui::Context) {
        if self.libraries.poll() {
            self.schedule(Duration::ZERO);
        }
        let browser = &mut self.libraries;
        if !browser.open {
            return;
        }
        let mut close = false;
        let id = egui::Id::unique("scad-libraries");
        let modal = egui::Modal::new(id).area(egui::Modal::default_area(id).fade_in(false)).show(ctx, |ui| {
            icons::theme(ui);
            let size = ctx.content_rect().size();
            ui.set_width((size.x - 80.).clamp(300., 615.));
            ui.horizontal(|ui| {
                ui.heading("Libraries");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked()
                });
            });
            if browser.task.is_some() {
                ui.spinner();
            }
            if !browser.status.is_empty() {
                ui.label(&browser.status);
            }
            egui::ScrollArea::vertical().max_height((size.y - 115.).max(130.)).show(ui, |ui| {
                ui.add_enabled_ui(browser.task.is_none(), |ui| browser.content(ui));
            });
        });
        if close || modal.should_close() {
            browser.open = false;
            browser.suggested = None;
            browser.remove = None;
        }
    }
}
