use super::*;
use std::collections::HashMap;

macro_rules! asset {
    ($path:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/examples/", $path))
    };
}
struct Example {
    title: &'static str,
    group: &'static str,
    preview: &'static [u8],
    files: &'static [(&'static str, &'static [u8])],
}
include!(concat!(env!("OUT_DIR"), "/examples.rs"));
impl Example {
    fn name(&self) -> &'static str {
        self.files[0].0
    }
    fn source(&self) -> &'static str {
        std::str::from_utf8(self.files[0].1).expect("SCAD source is UTF-8")
    }
    fn origin(&self) -> &'static str {
        match self.name() {
            "parts-box.scad" | "fillets.scad" | "sketch.scad" => "Maker Workbox SCAD",
            _ => "OpenSCAD",
        }
    }
    fn matches(&self, group: &str, query: &str) -> bool {
        if !group.is_empty() && self.group != group {
            return false;
        }
        let text = format!("{} {} {} {}", self.title, self.name(), self.group, self.origin()).to_lowercase();
        query.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
    }
    fn image(&self) -> egui::ColorImage {
        let image = image::load_from_memory_with_format(self.preview, image::ImageFormat::Png)
            .expect("Bundled preview")
            .into_rgba8();
        egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw())
    }
    fn copy(&self, parent: &Path) -> std::io::Result<PathBuf> {
        let prefix = format!("{}-", self.name().trim_end_matches(".scad"));
        let folder = tempfile::Builder::new().prefix(&prefix).tempdir_in(parent)?;
        for (name, data) in self.files {
            fs::write(folder.path().join(name), data)?;
        }
        let origin = self.origin();
        let details = format!(
            "{}\nExample source and companion files by {origin}.\nOriginal notices are preserved in the source files.\nPreview rendered with Maker Workbox SCAD.\n\n{}",
            self.title,
            include_str!("../../../../app/examples/COPYING-CC0.txt")
        );
        fs::write(folder.path().join("LICENSE.txt"), details)?;
        fs::write(folder.path().join("preview.png"), self.preview)?;
        Ok(folder.keep().join(self.name()))
    }
}
pub(super) fn starter() -> &'static str {
    EXAMPLES[0].source()
}

#[derive(Default)]
pub(super) struct Browser {
    pub open: bool,
    group: &'static str,
    query: String,
    textures: HashMap<&'static str, egui::TextureHandle>,
    error: Option<String>,
}
impl Workbench {
    pub fn show_examples(&mut self) {
        self.examples.error = None;
        self.examples.open = true;
    }
    pub(super) fn examples_dialog(&mut self, ui: &mut Ui) {
        let browser = &mut self.examples;
        if !browser.open {
            return;
        }
        let mut projects = false;
        let mut selected = None;
        let modal = egui::Modal::new(egui::Id::unique("examples")).show(ui.ctx(), |ui| {
            let size = ui.ctx().content_rect().size();
            ui.set_width((size.x - 84.).clamp(300., 840.));
            ui.horizontal(|ui| {
                ui.heading("Examples");
                projects = ui.button("Recent projects").clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        browser.open = false;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_value(&mut browser.group, "", "All projects").clicked() {
                    browser.query.clear();
                }
                for items in EXAMPLES.chunk_by(|a, b| a.group == b.group) {
                    if ui.selectable_value(&mut browser.group, items[0].group, items[0].group).clicked() {
                        browser.query.clear();
                    }
                }
            });
            let response = ui.add(
                egui::TextEdit::singleline(&mut browser.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Search examples"),
            );
            let found: Vec<_> = EXAMPLES.iter().filter(|e| e.matches(browser.group, &browser.query)).collect();
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && found.len() == 1 {
                selected = Some(found[0]);
            }
            if found.is_empty() {
                ui.label("No matching examples.");
            }
            if let Some(e) = &browser.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            let columns = (ui.available_width() / 195.).floor().max(1.) as usize;
            egui::ScrollArea::vertical()
                .id_salt(("cards", browser.group, &browser.query))
                .max_height((size.y - 265.).clamp(145., 510.))
                .show(ui, |ui| {
                    for row in found.chunks(columns) {
                        ui.columns(columns, |cols| {
                            for (ui, &item) in cols.iter_mut().zip(row) {
                                let width = ui.available_width() - 8.;
                                let response = ui
                                    .vertical_centered(|ui| {
                                        let texture = browser.textures.entry(item.name()).or_insert_with(|| {
                                            ui.ctx().load_texture(item.name(), item.image(), Default::default())
                                        });
                                        ui.image((texture.id(), egui::vec2(width, width * 224. / 360.)));
                                        ui.strong(item.title);
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                response
                                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, item.title));
                                if response.hovered() || response.has_focus() {
                                    ui.painter().rect_stroke(
                                        response.rect,
                                        5,
                                        ui.visuals().selection.stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if response.on_hover_text(format!("Open a copy of {}", item.name())).clicked() {
                                    selected = Some(item);
                                }
                            }
                        });
                        ui.add_space(10.);
                    }
                });
            ui.small("Choose an example to create a new project folder with its source and companion files.");
        });
        if modal.should_close() {
            browser.open = false;
        }
        if projects {
            browser.open = false;
            self.show_projects();
            return;
        }
        if let Some(item) = selected
            && self.can_close()
            && let Some(parent) =
                rfd::FileDialog::new().set_title("Choose where to create the example project").pick_folder()
        {
            match item.copy(&parent) {
                Ok(path) => {
                    match Workspace::open(path.parent().unwrap(), Some(&path)) {
                        Ok(workspace) => self.workspace = workspace,
                        Err(e) => {
                            self.examples.error = Some(e);
                            return;
                        }
                    }
                    self.controls.nav.sidebar = true;
                    self.examples = Default::default();
                    self.reset();
                }
                Err(e) => self.examples.error = Some(e.to_string()),
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_example_projects_are_self_contained() {
        let parent = tempfile::tempdir().unwrap();
        assert_eq!(EXAMPLES.len(), 33);
        assert_eq!(EXAMPLES[0].name(), "parts-box.scad");
        for item in EXAMPLES {
            assert_eq!(item.image().size, [360, 224]);
            assert!(!item.source().is_empty());
            let path = item.copy(parent.path()).unwrap();
            let root = path.parent().unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), item.source());
            for (name, data) in item.files {
                assert_eq!(fs::read(root.join(name)).unwrap(), *data);
            }
            assert!(root.join("LICENSE.txt").is_file());
            assert_eq!(fs::read(root.join("preview.png")).unwrap(), item.preview);
        }
        assert_eq!(EXAMPLES.iter().filter(|e| e.matches("Basics", "sketch constraints")).count(), 1);
        assert_eq!(EXAMPLES.iter().filter(|e| e.matches("", "maker workbox")).count(), 3);
        let second = EXAMPLES[0].copy(parent.path()).unwrap();
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 34);
        let model = build(
            &mut Service::default(),
            JobInput {
                text: starter().into(),
                path: Some(second),
                settings: RunSettings { preview: true, ..Default::default() },
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        let Geometry::Solid(mesh) = model.geometry.as_ref() else { panic!("Expected a solid box and lid.") };
        let colors: std::collections::HashSet<_> = mesh.colors.iter().map(|c| c.components()).collect();
        assert!(colors.contains(&[70, 130, 180, 255]) && colors.contains(&[192, 192, 192, 255]), "{colors:?}");
    }
}
