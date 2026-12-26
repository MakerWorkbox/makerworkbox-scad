//! The web editor decodes a single ZIP entry named p from the URL fragment.
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const BASE: &str = "https://makerworkbox.com/cad/#project=";
const LIMIT: usize = 4 << 20;
const TOO_LARGE: &str = "The project exceeds the 4 MiB link limit. Save it as a ZIP instead.";
const NEED_SOURCE: &str = "Open a .scad file first.";

struct Snapshot {
    project: Option<Project>,
    main: String,
    overrides: serde_json::Value,
    drafts: BTreeMap<String, String>,
}
struct Link {
    url: String,
    included: Vec<String>,
    omitted: Vec<String>,
    main: String,
}
impl Workspace {
    pub(in crate::native) fn can_share(&self) -> bool {
        source(self.target().name()) && (self.project.is_none() || self.target().path.is_some())
    }
    fn snapshot(&mut self) -> Result<Snapshot, String> {
        if !self.can_share() {
            return Err(NEED_SOURCE.into());
        }
        let name = |doc: &Document| match &self.project {
            Some(p) => doc
                .path
                .as_deref()
                .and_then(|path| p.relative(path))
                .ok_or_else(|| "Save the unnamed source first.".to_owned()),
            None => Ok("main.scad".to_string()),
        };
        let main = name(self.target())?;
        let mut drafts = BTreeMap::new();
        let mut remaining = LIMIT;
        for doc in &self.docs {
            let text = doc.editor.source();
            remaining = remaining.checked_sub(text.len()).ok_or(TOO_LARGE)?;
            drafts.insert(name(doc)?, text.to_owned());
        }
        let target = self.target_mut();
        target.custom.refresh(target.editor.source());
        let overrides = target.custom.shared_values();
        Ok(Snapshot { project: self.project.clone(), main, drafts, overrides })
    }
}
// Match problemWithName in app/src/lib/files.ts. These names are serialized, never extracted here.
fn web_name(path: &str) -> bool {
    !path.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
        && path.split('/').all(|part| !part.trim().is_empty() && !matches!(part, "." | ".."))
}
impl Snapshot {
    fn pack(self) -> Result<Link, String> {
        let Self { project, main, overrides, mut drafts } = self;
        let mut remaining = LIMIT;
        for text in drafts.values() {
            remaining = remaining.checked_sub(text.len()).ok_or(TOO_LARGE)?;
        }
        let mut omitted = vec![];
        let mut name = "Untitled".to_owned();
        if let Some(p) = project {
            name = p.root().file_name().unwrap_or_default().to_string_lossy().into_owned();
            for path in p.archive_files(20_000)? {
                if !editable(&path) && !path.to_ascii_lowercase().ends_with(".csg") {
                    omitted.push(path);
                    continue;
                }
                if drafts.contains_key(&path) {
                    continue;
                }
                let mut text = String::new();
                p.open_asset(&path)?
                    .take(remaining as u64 + 1)
                    .read_to_string(&mut text)
                    .map_err(|e| format!("Cannot share '{path}'. {e}"))?;
                remaining = remaining.checked_sub(text.len()).ok_or(TOO_LARGE)?;
                drafts.insert(path, text);
            }
        }
        let included: Vec<_> = drafts.keys().cloned().collect();
        for path in &included {
            if !web_name(path) {
                return Err(format!("Unsupported file name '{path}'."));
            }
        }
        #[derive(serde::Serialize)]
        struct Shared<'a> {
            name: String,
            main: &'a str,
            files: BTreeMap<String, String>,
            overrides: serde_json::Value,
        }
        let json =
            serde_json::to_vec(&Shared { name, main: &main, files: drafts, overrides }).map_err(|e| e.to_string())?;
        if json.len() > LIMIT {
            return Err(TOO_LARGE.into());
        }
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .compression_level(Some(9));
        zip.start_file("p", options).map_err(|e| e.to_string())?;
        zip.write_all(&json).map_err(|e| e.to_string())?;
        let payload = zip.finish().map_err(|e| e.to_string())?.into_inner();
        Ok(Link { url: format!("{BASE}{}", URL_SAFE_NO_PAD.encode(payload)), included, omitted, main })
    }
}
pub(in crate::native) struct Dialog {
    pending: mpsc::Receiver<Result<Link, String>>,
    result: Option<Result<Link, String>>,
}
impl Workbench {
    pub fn show_share(&mut self, ctx: &egui::Context) {
        let (tx, pending) = mpsc::channel();
        let ctx = ctx.clone();
        let snapshot = self.workspace.snapshot();
        self.share = Some(Dialog { pending, result: None });
        std::thread::spawn(move || {
            let _ = tx.send(snapshot.and_then(Snapshot::pack));
            ctx.request_repaint();
        });
    }
    pub fn share_url(&self) -> Option<&str> {
        self.share.as_ref()?.result.as_ref()?.as_ref().ok().map(|link| link.url.as_str())
    }
    pub(in crate::native) fn share_dialog(&mut self, ctx: &egui::Context) {
        let Some(state) = &mut self.share else {
            return;
        };
        if state.result.is_none() {
            state.result = match state.pending.try_recv() {
                Ok(reply) => Some(reply),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    None
                }
                Err(_) => Some(Err("Could not prepare the link.".into())),
            };
        }
        let mut close = false;
        let id = egui::Id::unique("scad-share");
        let area = egui::Modal::default_area(id).fade_in(false);
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            icons::theme(ui);
            ui.set_width((ctx.content_rect().width() - 72.).clamp(300., 540.));
            ui.horizontal(|ui| {
                ui.heading("Share a link");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
            ui.separator();
            ui.label(concat!(
                "Anyone with this link can read the included files, including unsaved changes. ",
                "Nothing is uploaded. Later edits won’t change this copy."
            ));
            match &state.result {
                None => {
                    ui.spinner();
                }
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                Some(Ok(link)) => {
                    ui.horizontal(|ui| {
                        let visible = &link.url[..link.url.len().min(512)];
                        let field =
                            egui::Label::new(egui::RichText::new(visible).monospace()).selectable(false).truncate();
                        ui.add_sized([ui.available_width() - 74., 25.], field)
                            .on_hover_text("Use Copy for the full link.");
                        if ui.button("Copy").clicked() {
                            ctx.copy_text(link.url.clone());
                            close = true;
                        }
                    });
                    if link.url.len() > 16000 {
                        let warning =
                            format!("{} characters. Some apps shorten long links. Consider a ZIP.", link.url.len());
                        ui.colored_label(ui.visuals().warn_fg_color, warning);
                    }
                    ui.add_space(5.);
                    ui.strong(format!("Included text files ({})", link.included.len()));
                    egui::ScrollArea::vertical().id_salt("shared-text").max_height(94.).show(ui, |ui| {
                        for path in &link.included {
                            if *path == link.main {
                                ui.monospace(format!("{path}  ·  Main file"));
                            } else {
                                ui.monospace(path);
                            }
                        }
                    });
                    if !link.omitted.is_empty() {
                        ui.strong(format!("Excluded binary files ({})", link.omitted.len()));
                        egui::ScrollArea::vertical().id_salt("excluded").max_height(70.).show(ui, |ui| {
                            for path in &link.omitted {
                                ui.monospace(path);
                            }
                        });
                    }
                }
            }
        });
        if close || modal.should_close() {
            self.share = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(link: &Link) -> serde_json::Value {
        let bytes = URL_SAFE_NO_PAD.decode(link.url.strip_prefix(BASE).unwrap()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 1);
        serde_json::from_reader(archive.by_name("p").unwrap()).unwrap()
    }
    #[test]
    fn web_link_preserves_pinned_overrides_and_unsaved_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Bracket");
        fs::create_dir_all(root.join("parts")).unwrap();
        let main = root.join("main.scad");
        fs::write(&main, "width = 4; // [1:9]\ninclude <parts/size.scad>\ncube([width, depth, 6]);").unwrap();
        fs::write(root.join("parts/size.scad"), "depth=2;").unwrap();
        fs::write(root.join("notes.md"), "Ø12 × 5").unwrap();
        fs::write(root.join("sample.stl"), [0, 255]).unwrap();
        let mut ws = Workspace::open(&root, Some(&main)).unwrap();
        ws.pin("main.scad").unwrap();
        ws.target_mut().custom.set_test_width(8.);
        ws.activate("parts/size.scad").unwrap();
        ws.current_mut().editor.source = "depth=5;".into();
        let link = ws.snapshot().unwrap().pack().unwrap();
        assert_eq!(link.omitted, ["sample.stl"]);
        assert_eq!(link.included, ["main.scad", "notes.md", "parts/size.scad"]);
        let value = decode(&link);
        assert_eq!(value["main"], "main.scad");
        assert_eq!(value["name"], "Bracket");
        assert_eq!(value["files"]["parts/size.scad"], "depth=5;");
        assert_eq!(value["files"]["notes.md"], "Ø12 × 5");
        assert_eq!(value["overrides"]["width"], 8.);
        assert!(value["files"].get("sample.stl").is_none());
        assert!(ws.dirty());
        assert_eq!(fs::read_to_string(root.join("parts/size.scad")).unwrap(), "depth=2;");
        // The browser interoperability check consumes only this synthetic project.
        println!("SCAD_SHARE_FIXTURE={}", link.url);
    }
    #[test]
    fn copy_sends_the_full_link_and_dismisses_the_modal() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut bench = Workbench::new(egui::Context::default());
        let mut link = bench.workspace.snapshot().unwrap().pack().unwrap();
        link.url.push_str(&"A".repeat(16001));
        let expected = link.url.clone();
        bench.share = Some(Dialog { pending: mpsc::channel().1, result: Some(Ok(link)) });
        let mut h = Harness::new_ui_state(
            |ui, (bench, copied): &mut (Workbench, Vec<String>)| {
                bench.share_dialog(ui.ctx());
                ui.ctx().output(|o| {
                    for cmd in &o.commands {
                        if let egui::OutputCommand::CopyText(text) = cmd {
                            copied.push(text.clone());
                        }
                    }
                });
            },
            (bench, Vec::new()),
        );
        h.run();
        assert!(h.state().1.is_empty());
        h.get_by_label("Copy").click();
        h.run();
        assert_eq!(h.state().1, [expected]);
        assert!(h.state().0.share.is_none());
    }
    #[test]
    fn web_names_follow_the_link_decoder() {
        assert!(web_name("CON.scad"));
        for path in ["../file.scad", "/main.scad", "a/ /b.scad", "lib\\part.scad", "a:b.scad"] {
            assert!(!web_name(path));
        }
    }
    #[test]
    fn scratch_links_check_the_encoded_json_size() {
        let mut ws = Workspace::scratch("cube(3);".into());
        let shared = decode(&ws.snapshot().unwrap().pack().unwrap());
        assert_eq!(shared["files"]["main.scad"], "cube(3);");
        ws.current_mut().editor.source = "\n".repeat(LIMIT / 2);
        assert_eq!(ws.snapshot().unwrap().pack().err().unwrap(), TOO_LARGE);
        ws.current_mut().editor.source = "a".repeat(LIMIT + 1);
        assert_eq!(ws.snapshot().err().unwrap(), TOO_LARGE);
    }
}
