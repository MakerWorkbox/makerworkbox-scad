//! Workbenches share one project. Remember the model and utility return target separately.
use super::{Icon, Tab, navigate};
use eframe::egui::{self, Button, Ui};

#[derive(Clone, Copy)]
struct Navigation {
    current: Tab,
    model: Tab,
    previous: Tab,
    copies: u16,
}

impl Navigation {
    fn new() -> Self {
        Self {
            current: Tab::Home,
            model: Tab::Home,
            previous: Tab::Home,
            copies: 0,
        }
    }
    fn visit(&mut self, tab: Tab, copies: u16) {
        self.current = tab;
        self.copies = copies;
        match tab {
            Tab::Queue | Tab::Cuts => return,
            Tab::Scad | Tab::Layout => {}
            _ => self.model = tab,
        }
        self.previous = tab;
    }
}

fn key() -> egui::Id {
    egui::Id::unique("workbench-navigation")
}

pub(crate) fn reset(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Navigation>(key()));
}
pub(crate) fn update(ctx: &egui::Context, tab: Tab, copies: u16) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(key(), Navigation::new)
            .visit(tab, copies)
    });
}

pub(crate) fn queued(ctx: &egui::Context) {
    if !super::PILOT {
        navigate(ctx, Tab::Queue);
        return;
    }
    let until = ctx.input(|i| i.time) + 2.5;
    ctx.data_mut(|d| d.insert_temp(key().with("added"), until));
    ctx.request_repaint();
    ctx.request_repaint_after(std::time::Duration::from_millis(2550));
}

pub(crate) fn caption(ctx: &egui::Context, text: String) {
    ctx.data_mut(|d| d.insert_temp(key().with("caption"), text));
}
pub(crate) fn take_build(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| {
        d.remove_temp::<bool>(key().with("build"))
            .unwrap_or_default()
    })
}
pub(super) fn bar(ui: &mut Ui) {
    let n = ui
        .data(|d| d.get_temp::<Navigation>(key()))
        .unwrap_or_else(Navigation::new);
    let compact = ui.available_width() < 610.;
    ui.spacing_mut().item_spacing.x = if compact { 2. } else { 6. };
    ui.spacing_mut().button_padding = egui::vec2(if compact { 5. } else { 12. }, 5.);
    ui.spacing_mut().interact_size.y = 30.;
    for (name, tab, icon, hint) in [
        (
            "Builder",
            n.model,
            Icon::SlidersHorizontal,
            "Choose and customize a part",
        ),
        (
            "Planner",
            Tab::Layout,
            Icon::SquareSplitHorizontal,
            "Arrange bins in drawers and cases",
        ),
        (
            "SCAD",
            Tab::Scad,
            Icon::CodeXml,
            "Edit project files and preview geometry",
        ),
    ] {
        let selected = tab == n.current;
        let b = if compact {
            Button::new(name)
        } else {
            Button::new((icon.image(ui), name))
        };
        let b = b.selected(selected);
        let r = if selected {
            ui.add(b.fill(ui.visuals().selection.bg_fill))
        } else {
            ui.add(b.frame_when_inactive(false))
        };
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), selected, name)
        });
        if selected {
            let color = workbox_cad_ui::theme::accent(ui);
            ui.painter()
                .hline(r.rect.x_range(), r.rect.bottom() + 1., (2., color));
        }
        if r.on_hover_text(hint).clicked() && !selected {
            navigate(ui.ctx(), tab);
        }
    }
    if n.current == n.model && n.model != Tab::Home {
        ui.separator();
        if ui
            .button("Models…")
            .on_hover_text("Browse built-in and project models")
            .clicked()
        {
            navigate(ui.ctx(), Tab::Home);
        }
    }
    if n.current == Tab::Scad
        && ui
            .button(if compact { "Build" } else { "Build model" })
            .on_hover_text("Build the pinned SCAD file or, if none is pinned, the active file. Include unsaved edits.")
            .clicked()
    {
        ui.data_mut(|d| d.insert_temp(key().with("build"), true));
        ui.ctx().request_repaint();
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let queue = format!("Export ({})", n.copies);
        let b = if compact {
            Button::new(queue)
        } else {
            Button::new((Icon::PrinterCheck.image(ui), queue))
        };
        if ui
            .add(b.selected(n.current == Tab::Queue))
            .on_hover_text(if n.current == Tab::Queue {
                "Return to workbench"
            } else {
                "Review queued parts and export plates"
            })
            .clicked()
        {
            navigate(
                ui.ctx(),
                if n.current == Tab::Queue {
                    n.previous
                } else {
                    Tab::Queue
                },
            );
        }
        let until = ui
            .data(|d| d.get_temp::<f64>(key().with("added")))
            .unwrap_or_default();
        if ui.input(|i| i.time) < until && ui.available_width() > 290. {
            ui.colored_label(workbox_cad_ui::theme::accent(ui), "Added to queue");
        }
        if !compact && matches!(n.current, Tab::Cuts | Tab::Queue) && ui.button("Back").clicked() {
            navigate(ui.ctx(), n.previous);
        }
        if ui.available_width() > 140.
            && let Some(caption) = ui.data(|d| d.get_temp::<String>(key().with("caption")))
        {
            ui.add(egui::Label::new(&caption).truncate())
                .on_hover_text(&caption);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    #[test]
    fn switching_preserves_the_last_model_and_return_target() {
        for width in [780., 420.] {
            let mut h = Harness::builder()
                .with_size(egui::vec2(width, 130.))
                .build_ui_state(
                    |ui, tab: &mut Tab| {
                        if let Some(t) = super::super::switch(ui.ctx()) {
                            *tab = t;
                        }
                        update(ui.ctx(), *tab, 3);
                        ui.horizontal(bar);
                    },
                    Tab::Cases,
                );
            for (name, target) in [
                ("Planner", Tab::Layout),
                ("SCAD", Tab::Scad),
                ("Export (3)", Tab::Queue),
                ("Export (3)", Tab::Scad),
                ("Builder", Tab::Cases),
            ] {
                h.run();
                h.get_by_label(name).click();
                h.run();
                assert_eq!(*h.state(), target);
            }
            h.get_by_label("Models…").click();
            h.run();
            assert_eq!(*h.state(), Tab::Home);
        }
    }
}
