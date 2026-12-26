//! Run state and source position for the active workbench.
use super::*;

fn duration(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        format!("{} ms", elapsed.as_millis())
    } else {
        format!("{:.1} s", elapsed.as_secs_f64())
    }
}
fn position(editor: &SourceEditor) -> String {
    let head = &editor.source()[..editor.byte_offset()];
    let line = 1 + head.bytes().filter(|&c| c == b'\n').count();
    let column = 1 + head.rsplit('\n').next().unwrap_or("").chars().count();
    format!("Line {line}, column {column}")
}
impl Model {
    pub(super) fn complexity(&self) -> String {
        match self.geometry.as_ref() {
            Geometry::Solid(m) => format!("{} triangles", m.triangles.len()),
            Geometry::Flat(s) => format!("{} points", s.points()),
        }
    }
}
impl Workbench {
    fn run_label(&self) -> String {
        if self.error.is_some() {
            return "Stopped by an error".into();
        }
        if self.controls.running {
            return self.started.map_or_else(
                || {
                    if self.controls.check {
                        "Waiting for print check"
                    } else if self.controls.preview {
                        "Waiting for preview"
                    } else {
                        "Waiting for render"
                    }
                    .into()
                },
                |t| format!("Running {}", duration(t.elapsed())),
            );
        }
        if let Some(model) = &self.current {
            let mode = if model.preview { "Previewed" } else { "Rendered" };
            return format!("{mode} in {}", duration(model.elapsed));
        }
        "Ready".into()
    }
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("scad-run-status").resizable(false).exact_size(29.).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.small(self.run_label());
                if !self.controls.console
                    && let Some(model) = &self.current
                {
                    ui.small(model.complexity());
                }
                let (errors, warnings) = self.log.counts(self.error.is_some());
                for (n, noun, color) in
                    [(errors, "error", ui.visuals().error_fg_color), (warnings, "warning", ui.visuals().warn_fg_color)]
                {
                    if n == 0 {
                        continue;
                    }
                    let plural = if n == 1 { "" } else { "s" };
                    if ui
                        .small_button(egui::RichText::new(format!("{n} {noun}{plural}")).color(color))
                        .on_hover_text("Show problems")
                        .clicked()
                    {
                        self.controls.filter = 2;
                        self.controls.console = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pos = position(&self.workspace.current().editor);
                    if ui.small_button(pos).on_hover_text("Go to line (Ctrl+Alt+G)").clicked() {
                        self.workspace.current_mut().editor.search.request_jump = true;
                    }
                    if !self.controls.console && ui.small_button("Console").clicked() {
                        self.controls.console = true;
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caret_uses_source_coordinates_and_run_time_uses_worker_duration() {
        let mut w = Workbench::with_starter(egui::Context::default(), "// 部品\ncube(1);".into());
        let e = &mut w.workspace.current_mut().editor;
        e.cursor = 8;
        assert_eq!(position(e), "Line 2, column 3");
        w.controls.running = false;
        w.controls.preview = false;
        let mut m = build(&mut Service::default(), w.workspace.job(w.controls.settings()), &|| false).unwrap();
        m.elapsed = Duration::from_millis(1520);
        w.current = Some(m);
        assert_eq!(w.run_label(), "Rendered in 1.5 s");
        w.run(true);
        assert_eq!(w.run_label(), "Waiting for preview");
        w.run(false);
        assert_eq!(w.run_label(), "Waiting for render");
        w.check_print();
        assert_eq!(w.run_label(), "Waiting for print check");
        assert_eq!(duration(Duration::from_millis(48)), "48 ms");
    }
}
