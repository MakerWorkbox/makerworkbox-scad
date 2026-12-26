//! A host can request one complete render for its print queue.
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

pub struct PrintPart {
    pub name: String,
    pub source: u64,
    pub version: u64,
    pub geometry: Arc<Geometry>,
}

pub(super) type Profile = Arc<dyn Fn(Vec<u8>) -> Result<Vec<u8>, String> + Send + Sync>;
#[derive(Default)]
pub(super) struct Queue {
    pub profile: Option<Profile>,
    pub printer: String,
    pub edit_printer: bool,
    pub enabled: bool,
    requested: Option<u64>,
}

fn stamp(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

pub(super) fn dependency_stamp(outcome: &scad_engine::Outcome) -> u64 {
    let mut hash = DefaultHasher::new();
    for file in outcome.program.files().skip(1) {
        file.path.hash(&mut hash);
        file.text.hash(&mut hash);
    }
    hash.finish()
}

impl Workbench {
    /// Capture the project settings with each export sent to the worker.
    pub fn set_project_printer(
        &mut self,
        name: &str,
        bed: [f64; 3],
        nozzle: f64,
        profile: impl Fn(Vec<u8>) -> Result<Vec<u8>, String> + Send + Sync + 'static,
    ) {
        let p = &mut self.controls.printer;
        if p.bed != bed || p.nozzle != nozzle {
            p.bed = bed;
            p.nozzle = nozzle;
            self.print.invalidate(&mut self.view);
            if self.controls.running && self.controls.check {
                self.stop();
            }
        }
        self.queue.profile = Some(Arc::new(profile));
        self.queue.printer = name.to_owned();
    }
    pub fn take_printer_request(&mut self) -> bool {
        std::mem::take(&mut self.queue.edit_printer)
    }
    pub fn enable_print_queue(&mut self) {
        self.queue.enabled = true;
    }

    pub(super) fn can_queue(&self) -> bool {
        self.queue.enabled
            && self.workspace.runnable()
            && !self.controls.running
            && !self.controls.playing
            && self.modeling.is_none()
    }

    /// Use the same path as Render, including current drafts, overrides and animation time.
    pub fn request_print_part(&mut self) -> Result<(), String> {
        if !self.can_queue() {
            return Err("Finish editing and render a solid before adding it to the queue.".into());
        }
        self.run(false);
        self.queue.requested = Some(self.revision.load(Ordering::Acquire));
        Ok(())
    }

    /// Compare the active target without exposing its absolute path or source in the queue.
    pub fn print_version(&self) -> (u64, u64) {
        let target = self.workspace.target();
        let source = match &target.path {
            Some(path) => stamp(path),
            None => {
                static SESSION: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();
                stamp((SESSION.get_or_init(std::time::SystemTime::now), target.editor.document))
            }
        };
        let mut version = DefaultHasher::new();
        target.editor.source().hash(&mut version);
        target.custom.overrides().hash(&mut version);
        self.controls.settings().time.to_bits().hash(&mut version);
        self.current.as_ref().map(|m| m.dependencies).hash(&mut version);
        (source, version.finish())
    }

    /// Consume at most one result, and only for the exact run the user requested.
    pub fn take_print_part(&mut self) -> Option<PrintPart> {
        let revision = self.queue.requested?;
        if self.revision.load(Ordering::Acquire) != revision || self.error.is_some() {
            self.queue.requested = None;
            return None;
        }
        if self.controls.running {
            return None;
        }
        self.queue.requested = None;
        let model = self.current.as_ref()?;
        if !matches!(model.geometry.as_ref(), Geometry::Solid(_)) {
            self.file_error = Some("The print queue needs a 3D solid. Extrude the drawing first.".into());
            return None;
        }
        let (source, version) = self.print_version();
        Some(PrintPart {
            name: self
                .workspace
                .target()
                .path
                .as_deref()
                .and_then(Path::file_stem)
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled")
                .into(),
            source,
            version,
            geometry: model.geometry.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_the_project_printer_cancels_only_stale_checks() {
        let mut wb = Workbench::new(Default::default());
        wb.set_project_printer("A", [300.; 3], 0.4, Ok);
        wb.controls.running = true;
        wb.controls.check = true;
        wb.set_project_printer("A", [300.; 3], 0.4, Ok);
        assert!(wb.controls.running);
        wb.set_project_printer("B", [200.; 3], 0.4, Ok);
        assert!(!wb.controls.running && !wb.controls.check);
        assert_eq!(wb.controls.printer.bed, [200.; 3]);
    }

    #[test]
    fn included_file_changes_survive_save() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.scad");
        let input = dir.path().join("size.scad");
        fs::write(&main, "include <size.scad>\ncube(width);").unwrap();
        fs::write(&input, "width=2;").unwrap();
        let mut wb = Workbench::new(Default::default());
        wb.open_folder(dir.path(), Some(&main)).unwrap();
        let mut run = |value| {
            fs::write(&input, format!("width={value};")).unwrap();
            wb.current = Some(build(&mut Service::default(), wb.workspace.job(Default::default()), &|| false).unwrap());
            wb.print_version()
        };
        let a = run(2);
        let b = run(5);
        assert_eq!(a.0, b.0);
        assert_ne!(a.1, b.1);
    }

    #[test]
    fn full_render_once_and_cancel_on_edit() {
        let mut wb = Workbench::with_starter(Default::default(), "cube($preview ? 2 : 12);".into());
        wb.stop();
        assert!(wb.request_print_part().is_err());
        wb.enable_print_queue();
        wb.controls.flat = true;
        wb.controls.nav.hidden.push(vec![0]);
        wb.request_print_part().unwrap();
        assert!(wb.take_print_part().is_none());
        let settings = wb.controls.settings();
        assert!(!settings.preview && settings.hidden.is_empty());
        wb.current = Some(build(&mut Service::default(), wb.workspace.job(settings), &|| false).unwrap());
        wb.controls.running = false;
        let part = wb.take_print_part().unwrap();
        let Geometry::Solid(mesh) = &*part.geometry else { panic!() };
        assert_eq!(mesh.bounds().unwrap().size(), [12.; 3]);
        assert!(wb.take_print_part().is_none());
        wb.request_print_part().unwrap();
        wb.workspace.current_mut().editor.source = "cube(1);".into();
        wb.edited();
        assert_ne!(part.version, wb.print_version().1);
        assert!(wb.take_print_part().is_none());
        assert!(wb.queue.requested.is_none());
    }
}
