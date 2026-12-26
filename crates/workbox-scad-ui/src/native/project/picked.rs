//! Preflight the complete file selection before asking to replace project files.
use super::*;
use std::{collections::HashSet, io::Read};

struct Picked {
    name: String,
    bytes: Vec<u8>,
    previous: Option<Vec<u8>>,
}

fn read(path: &Path, remaining: &mut u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Select regular files.".into());
    }
    let count = file.take(*remaining + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    *remaining = remaining
        .checked_sub(count as u64)
        .ok_or("Add a smaller group of files. The selection and existing copies exceed 512 MiB.")?;
    Ok(bytes)
}

fn existing(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() && !m.permissions().readonly() => Ok(true),
        Ok(_) => Err(format!("Cannot replace {}. Choose a writable file without links.", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}
impl Workspace {
    fn picked_tab(&self, name: &str) -> Option<usize> {
        self.index(name).or_else(|| {
            let actual = self.project.as_ref()?.root().join(name).canonicalize().ok()?;
            self.docs
                .iter()
                .position(|d| d.path.as_ref().is_some_and(|p| p.canonicalize().ok().as_ref() == Some(&actual)))
        })
    }
    fn prepare(&self, files: &[PathBuf]) -> Result<Vec<Picked>, String> {
        let project = self.folder()?;
        let mut seen = HashSet::new();
        let mut remaining = 512 << 20;
        let mut batch = vec![];
        for file in files {
            let name = file.file_name().and_then(|n| n.to_str()).ok_or("Invalid filename.")?;
            let dest = project.root().join(name);
            if !component(name) || project.relative(&dest).is_none() {
                return Err(format!("Unsupported project filename: {name}."));
            }
            if !seen.insert(name.to_lowercase()) {
                return Err(format!("Select only one file named {name}."));
            }
            let (name, previous) = if existing(&dest)? {
                project.program(name)?;
                let actual = dest.canonicalize().map_err(|e| e.to_string())?;
                let spelling = actual.file_name().and_then(|n| n.to_str()).ok_or("Invalid filename.")?;
                (spelling.to_owned(), Some(read(&dest, &mut remaining)?))
            } else {
                (name.to_owned(), None)
            };
            if let Some(i) = self.picked_tab(&name) {
                let doc = &self.docs[i];
                if doc.dirty() || previous.as_deref() != Some(doc.saved.as_bytes()) {
                    return Err(format!("Save or reload {name} before replacing it."));
                }
            }
            let bytes = read(file, &mut remaining)?;
            if editable(&name) && std::str::from_utf8(&bytes).is_err() {
                return Err(format!("Save {name} as UTF-8 before adding it."));
            }
            batch.push(Picked { name, bytes, previous });
        }
        Ok(batch)
    }
    fn publish(&mut self, batch: &[Picked], changed: &mut bool) -> Result<(), String> {
        let root = self.folder()?.root().to_owned();
        // A file can change while the native confirmation dialog is open.
        let mut remaining = 512 << 20;
        for item in batch {
            let path = root.join(&item.name);
            let exists = existing(&path)?;
            if exists {
                self.folder()?.program(&item.name)?;
            }
            if exists != item.previous.is_some()
                || (exists && Some(read(&path, &mut remaining)?) != item.previous)
                || self.picked_tab(&item.name).is_some_and(|i| self.docs[i].dirty())
            {
                return Err(format!("{} changed. Select the files again.", item.name));
            }
        }
        for (i, item) in batch.iter().enumerate() {
            let path = root.join(&item.name);
            let result = if let Some(old) = &item.previous {
                write(&path, &item.bytes, Some(old))
            } else {
                self.add(&item.name, &item.bytes)
            };
            if let Err(e) = result {
                return Err(format!("Added {i} of {} files. {e}", batch.len()));
            }
            *changed = true;
            if let Some(index) = self.picked_tab(&item.name) {
                self.docs[index].refresh()?;
            }
        }
        if let Some(first) = batch.iter().find(|item| source(&item.name)) {
            if let Some(i) = self.picked_tab(&first.name) {
                self.active = i;
            } else {
                self.activate(&first.name)?;
            }
        }
        self.filter.clear();
        Ok(())
    }
    pub(super) fn add_picked(&mut self, files: &[PathBuf], changed: &mut bool) -> Result<(), String> {
        let batch = self.prepare(files)?;
        let taken: Vec<_> = batch.iter().filter(|f| f.previous.is_some()).map(|f| f.name.as_str()).collect();
        if !taken.is_empty()
            && rfd::MessageDialog::new()
                .set_title("Replace project files")
                .set_description(format!("Replace {}? This overwrites the existing files.", taken.join(", ")))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return Ok(());
        }
        let result = self.publish(&batch, changed);
        if *changed {
            self.reload_list();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picked_source_activates_and_replaced_pin_reloads() {
        let project = tempfile::tempdir().unwrap();
        let input = tempfile::tempdir().unwrap();
        let main = project.path().join("main.scad");
        fs::write(&main, "cube(1);").unwrap();
        let mut ws = Workspace::open(project.path(), Some(&main)).unwrap();
        ws.pin("main.scad").unwrap();
        let files = ["body.stl", "new.scad", "main.scad"].map(|n| input.path().join(n));
        fs::write(&files[0], [255, 0, 1]).unwrap();
        fs::write(&files[1], "sphere(3);").unwrap();
        fs::write(&files[2], "cube(4);").unwrap();
        ws.filter = "missing".into();
        let batch = ws.prepare(&files).unwrap();
        assert!(batch[2].previous.is_some());
        let mut changed = false;
        ws.publish(&batch, &mut changed).unwrap();
        assert!(changed);
        assert_eq!(ws.target().editor.source(), "cube(4);");
        assert_eq!(ws.current().editor.source(), "sphere(3);");
        assert!(ws.filter.is_empty() && !ws.dirty());
        assert_eq!(fs::read(project.path().join("body.stl")).unwrap(), [255, 0, 1]);
    }
    #[test]
    fn bad_selections_drafts_and_stale_confirmations_do_not_start_copying() {
        let project = tempfile::tempdir().unwrap();
        let input = tempfile::tempdir().unwrap();
        let main = project.path().join("main.scad");
        fs::write(&main, "cube(1);").unwrap();
        let mut ws = Workspace::open(project.path(), Some(&main)).unwrap();
        let files = ["new.scad", "main.scad"].map(|n| input.path().join(n));
        fs::write(&files[0], "sphere(3);").unwrap();
        fs::write(&files[1], [255]).unwrap();
        assert!(ws.prepare(&files).is_err());
        fs::write(&files[1], "cube(2);").unwrap();
        assert!(ws.prepare(&[files[0].clone(), files[0].clone()]).is_err());
        let batch = ws.prepare(&files).unwrap();
        let mut changed = false;
        ws.current_mut().editor.source = "draft".into();
        assert!(ws.prepare(&files).is_err());
        assert!(ws.publish(&batch, &mut changed).is_err());
        assert_eq!(ws.current().editor.source(), "draft");
        ws.current_mut().editor.source = "cube(1);".into();
        fs::write(&main, "cube(8);").unwrap();
        assert!(ws.publish(&batch, &mut changed).is_err());
        assert!(!changed);
        assert!(!project.path().join("new.scad").exists());
        assert_eq!(fs::read_to_string(&main).unwrap(), "cube(8);");
    }
    #[test]
    fn asset_rows_show_usage_without_opening_binary_data() {
        use egui_kittest::{Harness, kittest::Queryable};
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("body.stl"), [255, 0, 1]).unwrap();
        fs::write(project.path().join("main.scad"), "cube();").unwrap();
        let mut w = Workbench::new(egui::Context::default());
        w.open_folder(project.path(), None).unwrap();
        let mut h = Harness::new_ui_state(|ui, w: &mut Workbench| w.file_list(ui), w);
        h.run();
        h.get_by_label("body.stl").click();
        h.run();
        h.get_by_label("Copy code");
        assert_eq!(h.state().workspace.current().editor.source(), "cube();");
        assert_eq!(asset_usage("name.PNG"), r#"surface("name.PNG");"#);
        assert_eq!(asset_usage("model.stl"), r#"import("model.stl");"#);
        assert!(asset_usage("font.ttf").contains("font ="));
    }

    #[test]
    fn nested_asset_snippet_renders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("parts")).unwrap();
        fs::create_dir(root.join("assets")).unwrap();
        let main = root.join("parts/main.scad");
        fs::write(&main, "").unwrap();
        fs::write(
            root.join("assets/body.off"),
            "OFF\n4 4 0\n0 0 0\n2 0 0\n0 3 0\n0 0 4\n3 0 2 1\n3 0 1 3\n3 1 2 3\n3 0 3 2\n",
        )
        .unwrap();
        let mut ws = Workspace::open(root, Some(&main)).unwrap();
        ws.current_mut().editor.source = ws.asset_code("assets/body.off");
        let model = build(&mut Service::default(), ws.job(Default::default()), &|| false).unwrap();
        let Geometry::Solid(m) = model.geometry.as_ref() else { panic!() };
        assert_eq!(m.bounds().unwrap().size(), [2., 3., 4.]);
    }
}
