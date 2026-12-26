//! Print inspection belongs to the exact full-quality mesh that was checked.
use super::*;
use scad_check::{Finding, Kind, Report, Settings, Severity};
use workbox_cad_ui::{FaceMark, Region};

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    printer: bool,
    report: Option<Report>,
    outdated: bool,
    selected: Option<usize>,
    dirty: bool,
}

fn severity(s: Severity) -> (Icon, [u8; 3], &'static str) {
    match s {
        Severity::Error => (Icon::CircleAlert, [224, 17, 43], "error"),
        Severity::Warning => (Icon::TriangleAlert, [255, 106, 0], "warning"),
        Severity::Note => (Icon::Info, [47, 107, 255], "note"),
    }
}
fn summary(report: &Report) -> String {
    if report.findings.is_empty() {
        return "Nothing found that makes the model hard to print.".into();
    }
    [Severity::Error, Severity::Warning, Severity::Note]
        .into_iter()
        .filter_map(|s| {
            let n = report.findings.iter().filter(|f| f.severity == s).count();
            (n > 0).then(|| format!("{n} {}{}", severity(s).2, if n == 1 { "" } else { "s" }))
        })
        .collect::<Vec<_>>()
        .join(", ")
}
fn coordinates(f: &Finding) -> String {
    let short = |n: f64| format!("{}", (n * 10.).round() / 10.);
    let at = f.position.map(short).join(", ");
    let size = [0, 1, 2].map(|i| short(f.max[i] - f.min[i])).join(" × ");
    format!("At {at}. Size {size} mm.")
}
fn fields(ui: &mut Ui, p: &mut Settings, hosted: bool) -> bool {
    let before = p.clone();
    let mut wall = p.wall.unwrap_or(2. * p.nozzle);
    ui.horizontal_wrapped(|ui| {
        for (label, value, min, max, speed, enabled) in [
            ("Nozzle in mm", &mut p.nozzle, 0.1, f64::INFINITY, 0.1, !hosted),
            ("Thinnest wall in mm", &mut wall, 0.1, f64::INFINITY, 0.1, true),
            ("Steepest overhang in °", &mut p.angle, 0., 89., 1., true),
        ] {
            ui.vertical(|ui| {
                let label = ui.label(label);
                ui.add_enabled(enabled, egui::DragValue::new(value).speed(speed).range(min..=max))
                    .labelled_by(label.id);
            });
        }
        ui.vertical(|ui| {
            ui.label("Bed and height in mm");
            ui.horizontal(|ui| {
                for (label, value) in ["Width", "Depth", "Height"].into_iter().zip(&mut p.bed) {
                    ui.add_enabled(!hosted, egui::DragValue::new(value).range(1.0..=f64::INFINITY))
                        .on_hover_text(format!("{label} of the printer in mm"));
                }
            });
        });
    });
    if wall != before.wall.unwrap_or(2. * before.nozzle) {
        p.wall = Some(wall);
    }
    *p != before
}
impl Panel {
    pub fn begin(&mut self) {
        *self = Self { open: true, printer: self.printer, ..Default::default() };
    }
    pub fn set(&mut self, report: Report) {
        self.report = Some(report);
        self.outdated = false;
        self.selected = None;
        self.dirty = true;
    }
    pub fn invalidate(&mut self, view: &mut SolidView) {
        if self.report.is_some() && !self.outdated {
            self.outdated = true;
            self.selected = None;
            self.dirty = false;
            let _ = view.mark_faces([]);
        }
    }
    fn marks(&self) -> impl Iterator<Item = FaceMark<'_>> {
        self.report
            .iter()
            .filter(|_| self.open && !self.outdated)
            .flat_map(|r| r.findings.iter().enumerate())
            .filter_map(|(i, f)| {
                let selected = self.selected == Some(i);
                (selected || f.kind != Kind::Parts).then_some(FaceMark {
                    faces: &f.triangles,
                    color: severity(f.severity).1,
                    selected,
                })
            })
    }
    fn select(&mut self, index: usize, view: &mut SolidView) -> bool {
        if !self.open || self.outdated {
            return false;
        }
        let Some(f) = self.report.as_ref().and_then(|r| r.findings.get(index)) else { return false };
        self.selected = Some(index);
        self.dirty = true;
        view.focus_region(Region { min: f.min, max: f.max, facing: f.facing });
        true
    }
    fn list(&self, ui: &mut Ui) -> Option<usize> {
        let mut clicked = None;
        if let Some(report) = &self.report {
            ui.label(summary(report));
            if self.outdated {
                ui.weak("The model or the printer has changed. Check again.");
            }
            for (i, f) in report.findings.iter().enumerate() {
                let (icon, [r, g, b], name) = severity(f.severity);
                let button = egui::Button::image_and_text(
                    icon.image(ui).tint(egui::Color32::from_rgb(r, g, b)),
                    format!("{}\n{}", f.message, coordinates(f)),
                )
                .wrap()
                .selected(self.selected == Some(i))
                .frame_when_inactive(false);
                if ui.add_enabled(!self.outdated, button).on_hover_text(name).clicked() {
                    clicked = Some(i);
                }
            }
            if report.omitted > 0 {
                ui.label(format!("{} more like these are not listed.", report.omitted));
            }
        } else {
            ui.label("Press Check to look for thin walls, overhangs, floating parts and holes in the surface.");
        }
        clicked
    }
}

impl Workbench {
    pub fn select_finding(&mut self, index: usize) -> bool {
        self.print.select(index, &mut self.view)
    }
    pub(super) fn print_panel(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("scad-check")
            .resizable(true)
            .default_size(180.)
            .size_range(80.0..=(ui.available_height() * 0.65).max(80.))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Print check");
                    if self.controls.running && self.controls.check {
                        if ui.button("Stop").clicked() {
                            self.stop();
                        }
                    } else if ui
                        .add_enabled(
                            self.can_check_print(),
                            egui::Button::new(if self.print.report.is_some() { "Check again" } else { "Check" }),
                        )
                        .clicked()
                    {
                        self.check_print();
                    }
                    self.print.printer ^= Icon::Settings2.toggle(ui, "Printer", self.print.printer).clicked();
                    if Icon::X.tool(ui, "Hide the print check").clicked() {
                        self.print.open = false;
                        self.print.dirty = true;
                    }
                });
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let hosted = self.queue.profile.is_some();
                    if self.print.printer
                        && hosted
                        && ui.button((Icon::PrinterCheck.image(ui), self.queue.printer.as_str())).clicked()
                    {
                        self.queue.edit_printer = true;
                    }
                    if self.print.printer && fields(ui, &mut self.controls.printer, hosted) {
                        self.print.invalidate(&mut self.view);
                        if self.controls.running && self.controls.check {
                            self.stop();
                        }
                    }
                    if self.controls.running {
                        ui.label(if self.controls.check { "Checking…" } else { "Rendering…" });
                    } else if let Some(e) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    } else if let Some(i) = self.print.list(ui) {
                        self.select_finding(i);
                    }
                });
            });
        if std::mem::take(&mut self.print.dirty)
            && let Err(e) = self.view.mark_faces(self.print.marks())
        {
            self.file_error = Some(e.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_runs_without_a_preview_and_cancels_pending_work() {
        let mut wb = Workbench::with_starter(Default::default(), "cube(4);".into());
        wb.stop();
        assert!(!wb.ready());
        assert!(wb.can_check_print());
        wb.check_print();
        assert!(!wb.can_check_print());
        assert!(wb.controls.running && wb.controls.check && !wb.controls.preview);
        wb.stop();
        assert!(wb.pending.is_none() && !wb.controls.check);
    }
    #[test]
    fn focus_only_current_findings_and_hide_separate_parts_until_selected() {
        let model = build(
            &mut Service::default(),
            JobInput {
                text: "cube(10);translate([15,0,0])cube(8);".into(),
                check: Some(Settings { bed: [5.; 3], ..Default::default() }),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        let report = model.report.unwrap();
        let part = report.findings.iter().position(|f| f.kind == Kind::Parts).unwrap();
        assert!(summary(&report).contains("error"));
        let mut panel = Panel::default();
        panel.begin();
        panel.set(report);
        let count = panel.marks().count();
        let mut view = SolidView::default();
        assert!(panel.select(part, &mut view));
        assert_eq!(panel.marks().count(), count + 1);
        assert_eq!(panel.marks().filter(|m| m.selected).count(), 1);
        panel.invalidate(&mut view);
        assert_eq!(panel.marks().count(), 0);
        assert!(!panel.select(part, &mut view));
    }
}
