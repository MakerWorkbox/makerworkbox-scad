//! Snapping is shared across the views in one application, independent of grid visibility.
use egui::{Context, Id, Ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapping {
    pub grid: bool,
    pub shape: bool,
    /// Millimetres. Zero follows the displayed grid as the user zooms.
    pub mm: f64,
}

impl Default for Snapping {
    fn default() -> Self {
        Self { grid: true, shape: true, mm: 1. }
    }
}

impl Snapping {
    pub fn get(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp(Id::unique("cad-snapping"))).unwrap_or_default()
    }

    pub fn store(mut self, ctx: &Context) {
        if !self.mm.is_finite() || (self.mm != 0. && !(0.01..=100.).contains(&self.mm)) {
            self.mm = 1.;
        }
        ctx.data_mut(|d| d.insert_temp(Id::unique("cad-snapping"), self));
    }

    pub fn step(self, mm_per_point: f64) -> Option<f64> {
        if !self.grid {
            return None;
        }
        if self.mm > 0. {
            return Some(self.mm);
        }
        let (fine, coarse, blend) = crate::guides::spacing(mm_per_point);
        Some(if blend < 0.5 { fine } else { coarse })
    }

    pub fn controls(ui: &mut Ui) {
        let mut snap = Self::get(ui.ctx());
        ui.checkbox(&mut snap.grid, "Grid snap")
            .on_hover_text("Move and draw in measured steps. Showing the grid is optional.");
        ui.add_enabled_ui(snap.grid, |ui| {
            ui.small("Spacing in mm");
            for row in [[0., 0.1, 0.25, 0.5], [1., 2., 5., 10.]] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    for mm in row {
                        let text = if mm == 0. { "Auto".to_owned() } else { mm.to_string() };
                        let item = ui.add_sized([43., 25.], egui::Button::selectable(snap.mm == mm, text));
                        if item.clicked() {
                            snap.mm = mm;
                        }
                    }
                });
            }
        });
        ui.checkbox(&mut snap.shape, "Shape snap").on_hover_text("Align pockets to walls, centers and other pockets. Catch nearby corners and edges when sketching or measuring.");
        ui.small("Hold Shift for fine movement without shape snap.");
        if snap != Self::get(ui.ctx()) {
            snap.store(ui.ctx());
            ui.ctx().request_repaint();
        }
    }
}

#[test]
fn independent_switches_and_grid_distances() {
    let ctx = egui::Context::default();
    let mut s = Snapping { grid: false, shape: true, mm: 0.5 };
    s.store(&ctx);
    assert_eq!(Snapping::get(&ctx), s);
    assert_eq!(s.step(0.2), None);
    s.grid = true;
    assert_eq!(s.step(0.2), Some(0.5));
    s.mm = 0.;
    assert_eq!(s.step(0.2), Some(5.));
    assert_eq!(s.step(0.04), Some(1.));
    s.mm = -1.;
    s.store(&ctx);
    assert_eq!(Snapping::get(&ctx).mm, 1.);
}
