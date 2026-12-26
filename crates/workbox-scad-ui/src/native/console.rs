//! Preserve diagnostic locations even when evaluation produces no geometry.
use super::*;
use std::collections::{HashMap, VecDeque};

const LIMIT: usize = 2000;
#[derive(Default)]
struct Tail {
    omitted: usize,
    lines: VecDeque<Arc<LogLine>>,
}
impl Tail {
    fn push(&mut self, line: Arc<LogLine>) {
        if self.lines.len() == LIMIT {
            self.lines.pop_front();
            self.omitted += 1;
        }
        self.lines.push_back(line);
    }
}

#[derive(Default)]
pub(super) struct Log {
    tails: [Tail; 3],
    problems: usize,
    errors: usize,
    sources: HashMap<String, Arc<str>>,
    shown: Option<usize>,
}

fn jump(ws: &mut Workspace, path: &str, text: &str, number: u32) -> Result<(), String> {
    let from = match number {
        0 => None,
        1 => Some(0),
        n => text.match_indices('\n').nth(n as usize - 2).map(|(i, _)| i + 1),
    }
    .ok_or("Invalid source line.")?;
    let line = text[from..].split('\n').next().unwrap_or_default().trim_end_matches('\r');
    ws.open_source(path, text, from..from + line.len())
}

impl Log {
    pub fn first_error(&self) -> Option<String> {
        self.tails[2].lines.iter().find(|l| l.kind == MessageKind::Error).map(|l| l.text.clone())
    }
    pub fn collect(outcome: &scad_engine::Outcome) -> Self {
        let mut log = Self::default();
        for line in outcome.log() {
            let filter = if line.kind == MessageKind::Echo { 1 } else { 2 };
            if matches!(line.kind, MessageKind::Error | MessageKind::Warning | MessageKind::Deprecated) {
                log.problems += 1;
                log.errors += usize::from(line.kind == MessageKind::Error);
            }
            let line = Arc::new(line);
            log.tails[0].push(line.clone());
            log.tails[filter].push(line);
        }
        let paths: std::collections::HashSet<_> =
            log.tails[2].lines.iter().filter_map(|l| l.location.as_ref().map(|(p, _)| p.as_str())).collect();
        for file in outcome.program.files() {
            if paths.contains(file.path.as_str()) {
                log.sources.insert(file.path.clone(), file.text.clone());
            }
        }
        log
    }
    pub(super) fn counts(&self, failed: bool) -> (usize, usize) {
        (self.errors.max(usize::from(failed)), self.problems - self.errors)
    }
    pub fn problem_label(&self) -> String {
        if self.problems == 0 { "Problems".into() } else { format!("Problems {}", self.problems) }
    }
    pub fn show(&mut self, ui: &mut Ui, filter: usize, ws: &mut Workspace, error: Option<&str>) -> Result<(), String> {
        let tail = &self.tails[filter];
        let scroll = self.shown.replace(filter) != Some(filter);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if tail.omitted > 0 {
                    ui.weak(format!("{} earlier lines are not shown.", tail.omitted));
                }
                if tail.lines.is_empty() && error.is_none() {
                    ui.weak(if self.tails[0].lines.is_empty() {
                        "Output of echo(), warnings and errors appear here."
                    } else {
                        "Nothing of this kind."
                    });
                }
                for line in &tail.lines {
                    let text = egui::RichText::new(&line.text).monospace();
                    let text = match line.kind {
                        MessageKind::Error => text.color(ui.visuals().error_fg_color),
                        MessageKind::Warning | MessageKind::Deprecated => text.color(ui.visuals().warn_fg_color),
                        _ => text,
                    };
                    if line.kind != MessageKind::Echo
                        && let Some((path, number)) = &line.location
                        && let Some(source) = self.sources.get(path)
                        && ws.owns_path(path)
                    {
                        if ui.link(text).on_hover_text(format!("{path}:{number}")).clicked() {
                            jump(ws, path, source, *number)?;
                        }
                    } else {
                        ui.label(text);
                    }
                }
                if scroll {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                }
                Ok(())
            })
            .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_run_keeps_final_diagnostic_after_echo_flood() {
        let mut ws = Workspace::scratch("for(i=[0:2004]) echo(i);\nassert(false);".into());
        let mut log = Log::default();
        assert_eq!(
            render(&mut Service::default(), ws.job(Default::default()), &|| false, &mut log).err().as_deref(),
            Some("Run failed.")
        );
        assert_eq!(log.problems, 1);
        assert_eq!(log.counts(true), (1, 0));
        assert_eq!(log.tails[1].omitted, 5);
        assert_eq!(log.tails[0].lines.len(), LIMIT);
        let error = log.tails[2].lines.iter().find(|l| l.kind == MessageKind::Error).unwrap();
        let (path, n) = error.location.as_ref().unwrap();
        assert_eq!(*n, 2);
        jump(&mut ws, path, &log.sources[path], *n).unwrap();
        assert_eq!(ws.current().editor.selection.as_ref().unwrap().len(), "assert(false);".len());
    }

    #[test]
    fn included_warning_selects_utf8_line_and_rejects_changed_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.scad");
        fs::write(&file, "include <part.scad>\ncube();").unwrap();
        fs::write(dir.path().join("part.scad"), "// 工具\r\necho(unknown);\r\n").unwrap();
        let mut ws = Workspace::open(dir.path(), Some(&file)).unwrap();
        let mut log = Log::default();
        render(&mut Service::default(), ws.job(Default::default()), &|| false, &mut log).unwrap();
        assert_eq!(log.counts(false), (0, 1));
        let (path, n) = log.tails[2].lines[0].location.as_ref().unwrap();
        jump(&mut ws, path, &log.sources[path], *n).unwrap();
        assert_eq!(ws.active, 1);
        assert_eq!(ws.main(), 0);
        let editor = &mut ws.current_mut().editor;
        let range = editor.selection.clone().unwrap();
        assert_eq!(editor.source.chars().skip(range.start).take(range.len()).collect::<String>(), "echo(unknown);");
        editor.source.push_str("// draft");
        assert!(jump(&mut ws, path, &log.sources[path], *n).is_err());
    }
}
