//! Explicit handoffs between a live SCAD target, its portable project part and print copies.
use super::*;
use crate::queue::{Job, Snapshot};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Flow {
    bindings: HashMap<u64, String>,
    choose: Option<Choice>,
    pub(super) notice: Option<String>,
}

struct Choice {
    document: u64,
    design: Design,
    targets: Vec<Model>,
    changes: Vec<String>,
}

fn candidates(models: &[Model], bound: Option<&String>, doc: &Document) -> Vec<Model> {
    if let Some(m) = models.iter().find(|m| Some(&m.id) == bound) {
        return vec![m.clone()];
    }
    let exact: Vec<_> = models.iter().filter(|m| m.matches(doc)).cloned().collect();
    if !exact.is_empty() {
        return exact;
    }
    models
        .iter()
        .filter(|m| m.entry == doc.entry())
        .cloned()
        .collect()
}

impl Design {
    fn commit_target(
        &mut self,
        history: &mut project::History,
        old: Option<&Model>,
    ) -> Result<(), String> {
        if let Some(old) = old {
            let next = if old.matches(&self.doc) {
                old.with_values(&self.doc, &self.values)?
            } else {
                let mut next = Model::new(&self.doc, &self.values, None)?;
                next.based_on = old.origin.clone().or_else(|| old.based_on.clone());
                next
            };
            self.project_model = Some(history.replace_model(old, next)?);
        } else {
            self.record(history)?;
        }
        Ok(())
    }

    pub(super) fn queue_part(&mut self, history: &mut project::History) -> Result<(), String> {
        let model = self
            .project_model
            .as_ref()
            .ok_or("Save this model in the project first.")?;
        if self.requested_at != history.revision() && history.can_redo() {
            return Err(
                "Undo stopped the queue request. Redo your changes or add the part again.".into(),
            );
        }
        if !history.project().models.contains(model) {
            return Err(QUEUE_CHANGED.into());
        }
        if !self.final_render || self.saved != self.values {
            return Err("Render the current project part first.".into());
        }
        let mut scad = Snapshot::new(workbox_scad_ui::PrintPart {
            name: self.doc.entry().into(),
            source: 0,
            version: 0,
            geometry: self.result.clone().ok_or("Render a solid first.")?,
        })?;
        scad.link(model);
        let mut jobs = history.project().jobs.clone();
        if let Some((index, before)) = &self.replacing {
            let Some(Job::Scad { scad: target, .. }) = jobs.get_mut(*index) else {
                return Err("The queued part was removed. Select it again in Export.".into());
            };
            if target != before || target.model.as_ref().is_none_or(|v| v.id != model.id) {
                return Err("The queued part changed. Select it again in Export.".into());
            }
            *target = scad;
        } else {
            Job::add(&mut jobs, Job::Scad { scad, copies: 1 });
        }
        history.set_jobs(jobs)?;
        self.replacing = None;
        Ok(())
    }
}

impl Desktop {
    pub(crate) fn open_editor_file(&mut self, path: &Path) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let root = path.parent().ok_or("Select a SCAD file.")?;
        if self
            .editor
            .open_model_project(|| Ok((root.to_path_buf(), path.clone())))?
        {
            self.tab = Tab::Scad;
        }
        Ok(())
    }

    pub(super) fn build_target(
        &mut self,
        ctx: &egui::Context,
        index: Option<usize>,
    ) -> Result<(), String> {
        let current = match index {
            Some(i) => self.editor.editor_model(i)?,
            None => self.editor.current_model()?,
        };
        let document = current.document;
        let mut design = Design::from_editor(ctx, current)?;
        let targets = candidates(
            &self.history.project().models,
            self.source.flow.bindings.get(&document),
            &design.doc,
        );
        let old = targets.first();
        if let [m] = targets.as_slice()
            && (m.matches(&design.doc) || self.source.flow.bindings.get(&document) == Some(&m.id))
        {
            design.based_on = m.origin.clone().or_else(|| m.based_on.clone());
        }
        let mut unchanged = false;
        let changes: Vec<String> = targets
            .iter()
            .map(|m| {
                let Ok((_, previous)) = m.open() else {
                    return "Previous settings could not be read.".into();
                };
                unchanged =
                    targets.len() == 1 && m.matches(&design.doc) && previous == design.values;
                let changed: Vec<_> = previous
                    .keys()
                    .filter(|k| previous.get(*k) != design.values.get(*k))
                    .cloned()
                    .collect();
                if changed.is_empty() {
                    String::new()
                } else {
                    format!("Replaces saved values for {}", changed.join(", "))
                }
            })
            .collect();
        if !targets.is_empty() && !unchanged {
            self.source.flow.choose = Some(Choice {
                document,
                design,
                targets,
                changes,
            });
            ctx.request_repaint();
            return Ok(());
        }
        self.finish_build(ctx, document, design, old)
    }

    fn finish_build(
        &mut self,
        ctx: &egui::Context,
        document: u64,
        mut design: Design,
        old: Option<&Model>,
    ) -> Result<(), String> {
        if !self.custom.as_ref().is_none_or(Design::can_close) {
            return Ok(());
        }
        design.commit_target(&mut self.history, old)?;
        let part = design.project_model.as_ref().unwrap();
        self.source.flow.bindings.insert(document, part.id.clone());
        design.github.clone_from(&part.origin);
        self.activate_part(design);
        self.source.cancel();
        self.tab = Tab::Document;
        self.error = None;
        ctx.request_repaint();
        Ok(())
    }

    pub(crate) fn workflow(&mut self, ctx: &egui::Context) {
        use shell::navigation;
        if navigation::take_build(ctx) && self.tab == Tab::Scad {
            self.source.flow.notice = self.build_target(ctx, None).err();
        }
        if let Some(c) = self.source.flow.choose.take() {
            let mut pick = None;
            let response = egui::Modal::new(egui::Id::unique("choose-build")).show(ctx, |ui| {
                ui.set_max_width(510.);
                ui.heading(format!("Build {}", c.design.doc.entry()));
                ui.label("Use the source and values from SCAD. Replace a project part or add a new one. Queued copies keep their shape.");
                egui::ScrollArea::vertical().max_height(310.).show(ui, |ui| {
                    for (index, m) in c.targets.iter().enumerate() {
                        ui.separator();
                        let n = self.history.project().models.iter().position(|p| p.id == m.id).map(|n| n+1).unwrap_or_default();
                        ui.strong(format!("Part {n} · {} · {}", m.entry, &m.revision()[..8]));
                        if !m.matches(&c.design.doc) { ui.label("Source files changed."); }
                        if !c.changes[index].is_empty() { ui.label(&c.changes[index]); }
                        if ui.button(format!("Replace part {n}")).clicked() { pick = Some(Some(index)); }
                    }
                });
                ui.separator();
                if ui.button("Add as new part").clicked() { pick = Some(None); }
                if ui.button("Cancel").clicked() { ui.close(); }
            });
            if let Some(choice) = pick {
                self.source.flow.notice = self
                    .finish_build(ctx, c.document, c.design, choice.map(|i| &c.targets[i]))
                    .err();
            } else if !response.should_close() {
                self.source.flow.choose = Some(c);
            }
        }
        if let Some(text) = &self.source.flow.notice {
            let r = egui::Modal::new(egui::Id::unique("workflow-error")).show(ctx, |ui| {
                ui.set_max_width(440.);
                ui.label(text);
                if ui.button("Close").clicked() {
                    ui.close();
                }
            });
            if r.should_close() {
                self.source.flow.notice = None;
            }
        }
    }

    pub(crate) fn project_caption(&self) -> String {
        let id = self.editor.model_target();
        let model = if self.tab == Tab::Scad {
            self.history
                .project()
                .models
                .iter()
                .find(|m| Some(&m.id) == self.source.flow.bindings.get(&id.0))
        } else if matches!(self.tab, Tab::Document | Tab::Gallery | Tab::Queue) {
            self.custom.as_ref().and_then(|d| d.project_model.as_ref())
        } else {
            None
        };
        if let Some(m) = model {
            format!(
                "{}  /  {}  ·  {}{}",
                self.title,
                m.entry,
                if self.tab == Tab::Scad { "built " } else { "" },
                &m.revision()[..8]
            )
        } else if self.tab == Tab::Scad {
            format!("{}  /  {}", self.title, id.1)
        } else {
            self.title.clone()
        }
    }

    pub(crate) fn open_project_model(
        &mut self,
        ctx: &egui::Context,
        model: Model,
        replace: Option<(usize, Snapshot)>,
    ) -> Result<(), String> {
        let mut d = Design::restore_model(ctx, &model)?;
        d.replacing = replace;
        if d.replacing.is_some() {
            d.schedule(true);
        }
        self.install_design(ctx, d);
        Ok(())
    }

    pub(super) fn edit_scad(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let d = self
            .custom
            .as_ref()
            .ok_or("Choose a project model first.")?;
        let matches = |editor: &mut workbox_scad_ui::Workbench| -> bool {
            editor
                .current_model()
                .and_then(|m| Design::from_editor(ctx, m))
                .is_ok_and(|live| {
                    live.doc.entry() == d.doc.entry() && live.doc.lock() == d.doc.lock()
                })
        };
        if !matches(&mut self.editor) {
            if self
                .source
                .flow
                .bindings
                .get(&self.editor.model_target().0)
                .is_some_and(|id| d.project_model.as_ref().is_some_and(|m| &m.id == id))
            {
                return Err(
                    "The source changed in SCAD. Review the draft and choose Build model there."
                        .into(),
                );
            }
            let Some(parent) = rfd::FileDialog::new()
                .set_title("Choose a folder for an editable copy of this SCAD project")
                .pick_folder()
            else {
                return Ok(());
            };
            if !self.editor.open_model_project(|| {
                let folder = write_copy(&parent, &d.doc)?;
                let path = folder.join(d.doc.entry());
                Ok((folder, path))
            })? {
                return Ok(());
            }
            if !matches(&mut self.editor) {
                return Err("The copy opened with different dependencies. Check the libraries in SCAD before applying values.".into());
            }
        }
        let editor = self.editor.current_model()?;
        if !editor.values.is_empty()
            && editor.values != &d.values
            && rfd::MessageDialog::new()
                .set_title("Use Builder values in SCAD?")
                .set_description(
                    "This replaces the current SCAD preview values. The code stays unchanged.",
                )
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return Ok(());
        }
        d.doc.validate(&d.values)?;
        self.editor.preview_parameters(&d.values)?;
        if let Some(model) = &d.project_model {
            self.source
                .flow
                .bindings
                .insert(self.editor.model_target().0, model.id.clone());
        }
        shell::navigate(ctx, Tab::Scad);
        Ok(())
    }
}

// Never overwrite an original project or write saved absolute paths.
fn write_copy(parent: &Path, doc: &Document) -> Result<std::path::PathBuf, String> {
    use std::fs;
    let folder = parent.join(format!("SCAD-{}", &uuid::Uuid::new_v4().to_string()[..8]));
    let files = doc.snapshot();
    for name in files.keys() {
        if name
            .split('/')
            .any(|s| matches!(s, "" | "." | "..") || s.contains([':', '\\']))
        {
            return Err("The project contains an invalid file name.".into());
        }
    }
    fs::create_dir(&folder).map_err(|e| e.to_string())?;
    for (name, bytes) in files {
        if name.starts_with("@libraries/") {
            continue;
        }
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        use std::io::Write;
        fs::File::create_new(file)
            .and_then(|mut f| f.write_all(&bytes))
            .map_err(|e| e.to_string())?;
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn design(text: &str) -> Design {
        let doc = Document::from_files(
            "box.scad",
            [("box.scad".into(), text.as_bytes().to_vec())].into(),
        )
        .unwrap();
        Design::new(&egui::Context::default(), doc, Overrides::new())
    }
    fn render(d: &mut Design) {
        d.result = d
            .doc
            .render(&d.values, false, &|| false)
            .unwrap()
            .rendered
            .geometry;
        d.final_render = true;
        d.due = None;
    }
    #[test]
    fn repeated_build_refresh_and_export_keep_identity_and_quantity() {
        let mut h = project::History::default();
        let mut a = design("cube(4);");
        a.commit_target(&mut h, None).unwrap();
        let first = h.project().models[0].clone();
        let before = h.revision();
        a.commit_target(&mut h, Some(&first)).unwrap();
        assert_eq!(h.revision(), before);
        render(&mut a);
        a.queue_part(&mut h).unwrap();
        a.queue_part(&mut h).unwrap();
        assert_eq!(h.project().jobs.len(), 1);
        let Job::Scad { scad, copies } = h.project().jobs[0].clone() else {
            panic!()
        };
        assert_eq!(copies, 2);
        assert_eq!(scad.model.as_ref().unwrap().revision, first.revision());
        a.requested_at = h.revision();
        h.set_layout(crate::layout::Layout::example()).unwrap();
        h.undo();
        assert!(a.queue_part(&mut h).unwrap_err().contains("Undo"));
        assert!(h.can_redo());
        h.redo();
        let mut b = design("cube(7);");
        b.commit_target(&mut h, Some(&first)).unwrap();
        let next = h.project().models[0].clone();
        assert_eq!(next.id, first.id);
        assert_ne!(next.revision(), first.revision());
        assert_eq!(a.queue_part(&mut h).unwrap_err(), QUEUE_CHANGED);
        assert!(h.replace_model(&first, next.clone()).is_err());
        h.undo();
        assert_eq!(h.project().models[0], first);
        h.redo();
        render(&mut b);
        b.replacing = Some((0, scad.clone()));
        b.queue_part(&mut h).unwrap();
        let Job::Scad {
            scad: updated,
            copies,
        } = &h.project().jobs[0]
        else {
            panic!()
        };
        assert_eq!(*copies, 2);
        assert_eq!(updated.size(), [7.; 3]);
        assert_eq!(updated.model.as_ref().unwrap().revision, next.revision());
        b.replacing = Some((0, scad));
        assert!(b.queue_part(&mut h).is_err());
        h.undo();
        h.remove_model(&first.id);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.mwb");
        project::save(&path, h.project()).unwrap();
        let opened = project::open(&path).unwrap();
        assert!(opened.models.is_empty());
        assert_eq!(opened.jobs, h.project().jobs);
        let Job::Scad { scad, .. } = &opened.jobs[0] else {
            panic!()
        };
        assert_eq!(scad.size(), [4.; 3]);
    }
    #[test]
    fn separate_variants_never_merge_and_editable_copy_stays_local() {
        let mut h = project::History::default();
        let mut d = design("width=3; cube(width);");
        render(&mut d);
        for _ in 0..2 {
            d.project_model = None;
            d.commit_target(&mut h, None).unwrap();
            d.queue_part(&mut h).unwrap();
        }
        assert_eq!(h.project().jobs.len(), 2);
        let models = &h.project().models;
        assert_eq!(candidates(models, None, &d.doc).len(), 2);
        assert_eq!(candidates(models, Some(&models[1].id), &d.doc), models[1..]);
        let dir = tempfile::tempdir().unwrap();
        let copy = write_copy(dir.path(), &d.doc).unwrap();
        assert!(models[1].matches(&Document::open(&copy, "box.scad").unwrap()));
        let revision = models[1].revision();
        d.values
            .insert("width".into(), customizer_runtime::Literal::Number(6.));
        d.record(&mut h).unwrap();
        assert_ne!(h.project().models[1].revision(), revision);
        assert_eq!(h.project().models[0].revision(), revision);
    }
}
