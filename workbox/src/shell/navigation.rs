//! Workbenches share one project. Remember the model and utility return target separately.
use super::{Icon, Tab, navigate};
use eframe::egui::{self, Button, Ui};

#[derive(Clone, Copy)]
struct Navigation {
    current: Tab,
    model: Tab,
    planner: Tab,
    previous: Tab,
    copies: u16,
}

impl Navigation {
    fn new() -> Self {
        Self {
            current: Tab::Home,
            model: Tab::Home,
            planner: Tab::Layout,
            previous: Tab::Home,
            copies: 0,
        }
    }
    fn visit(&mut self, tab: Tab, copies: u16) {
        self.current = tab;
        self.copies = copies;
        match tab {
            Tab::Queue | Tab::Cuts => return,
            Tab::Layout | Tab::Baseplates => self.planner = tab,
            Tab::Scad => {}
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
    let tabs = [
        (
            "Builder",
            n.model,
            Icon::SlidersHorizontal,
            "Choose a model and set its dimensions",
        ),
        (
            "Planner",
            n.planner,
            Icon::SquareSplitHorizontal,
            "Arrange bins and size a drawer baseplate",
        ),
        (
            "SCAD",
            Tab::Scad,
            Icon::CodeXml,
            "Edit SCAD files and preview the model",
        ),
    ];
    let widths = if compact {
        [63., 63., 52.]
    } else {
        [96., 96., 84.]
    };
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(widths.iter().sum(), 34.), egui::Sense::hover());
    let group = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(key().with("tabs"))
            .max_rect(rect),
    );
    let id = group.scope_id();
    group.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::Role::TabList);
        node.set_label("Workbenches");
    });
    // Keep arrow-key navigation after a click, but only draw the focus ring
    // for keyboard navigation. Pointer hover is a separate state.
    let focus_key = id.with("keyboard-focus");
    if ui.input(|i| i.pointer.any_pressed()) {
        ui.data_mut(|data| data.insert_temp(focus_key, false));
    } else if ui.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
    }) {
        ui.data_mut(|data| data.insert_temp(focus_key, true));
    }
    let mut left = rect.left();
    let accent = workbox_cad_ui::theme::accent(ui);
    for (i, &(name, tab, icon, hint)) in tabs.iter().enumerate() {
        let area = egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(widths[i], rect.height()),
        );
        left = area.right();
        let response = group
            .interact(area, id.with(i), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = tab == n.current;
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Tab, response.enabled(), active, name)
        });
        let paint = ui.painter();
        if response.hovered() {
            paint.rect_filled(area, 0., ui.visuals().widgets.hovered.bg_fill);
        }
        if active {
            paint.hline(area.x_range(), area.bottom() - 1., (2.5, accent));
        }
        if response.has_focus() {
            group.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            if ui.data(|data| data.get_temp::<bool>(focus_key).unwrap_or(true)) {
                paint.rect_stroke(area.shrink(3.), 2., (1., accent), egui::StrokeKind::Inside);
            }
            for (k, index) in [
                (egui::Key::ArrowLeft, (i + 2) % 3),
                (egui::Key::ArrowRight, (i + 1) % 3),
                (egui::Key::Home, 0),
                (egui::Key::End, 2),
            ] {
                if group.input_mut(|input| input.consume_key(egui::Modifiers::NONE, k)) {
                    group.memory_mut(|m| m.request_focus(id.with(index)));
                    navigate(ui.ctx(), tabs[index].1);
                    break;
                }
            }
        }
        let ink = if active {
            accent
        } else {
            ui.visuals().text_color()
        };
        let center = area.center();
        if !compact {
            icon.image(ui).tint(ink).paint_at(
                ui,
                egui::Rect::from_center_size(
                    egui::pos2(area.left() + 18., center.y),
                    egui::vec2(16., 16.),
                ),
            );
        }
        paint.text(
            center + egui::vec2(if compact { 0. } else { 11. }, 0.),
            egui::Align2::CENTER_CENTER,
            name,
            egui::TextStyle::Button.resolve(ui.style()),
            ink,
        );
        if response.clicked() {
            response.request_focus();
            if !active {
                navigate(ui.ctx(), tab);
            }
        }
        response.on_hover_text(hint);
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
            h.get_by_role_and_label(egui::Role::Tab, "Builder").click();
            h.run();
            for (key, expected) in [
                (egui::Key::ArrowRight, Tab::Layout),
                (egui::Key::End, Tab::Scad),
                (egui::Key::ArrowRight, Tab::Cases),
                (egui::Key::ArrowLeft, Tab::Scad),
                (egui::Key::Home, Tab::Cases),
            ] {
                h.key_press(key);
                h.run();
                assert_eq!(*h.state(), expected, "width={width} key={key:?}");
            }
            h.get_by_label("Models…").click();
            h.run();
            assert_eq!(*h.state(), Tab::Home);
        }
    }
}
