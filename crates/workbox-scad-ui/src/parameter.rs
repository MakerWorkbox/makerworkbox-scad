use egui::Ui;
use scad_engine::syntax::customizer::{Literal, Parameter, Widget};
pub fn source(value: &Literal) -> String {
    match value {
        Literal::Number(n) => n.to_string(),
        Literal::String(s) => format!(
            "\"{}\"",
            s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
        ),
        Literal::Vector(v) => format!("{v:?}"),
        Literal::Bool(b) => b.to_string(),
    }
}
pub fn readable(name: &str) -> String {
    let mut words = String::new();
    let mut split = false;
    for c in name.chars() {
        if split && c.is_ascii_uppercase() {
            words.push(' ');
        }
        words.push(if c == '_' { ' ' } else { c });
        split = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    let lower = words.trim().to_lowercase();
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().collect::<String>() + chars.as_str())
}

/// Shared, grouped editor for Customizer snapshots and live SCAD tabs.
pub fn parameter_list(
    ui: &mut Ui,
    params: &[Parameter],
    values: &mut std::collections::BTreeMap<String, Literal>,
) -> bool {
    let mut changed = false;
    for group in params.chunk_by(|a, b| a.group == b.group) {
        let title = if group[0].group.is_empty() { "General" } else { &group[0].group };
        egui::CollapsingHeader::new(egui::RichText::new(title).strong().size(14.))
            .id_salt(group[0].value_span.start)
            .default_open(true)
            .show(ui, |ui| {
                for p in group {
                    ui.push_id(p.value_span.start, |ui| {
                        let old = values.get(&p.name).unwrap_or(&p.default);
                        let mut v = old.clone();
                        let label = ui
                            .horizontal(|ui| {
                                let edited = old != &p.default;
                                let id = ui
                                    .add(egui::Label::new(egui::RichText::new(readable(&p.name)).strong()).truncate())
                                    .on_hover_text(&p.name)
                                    .id;
                                if edited && ui.small_button("Reset").clicked() {
                                    v = p.default.clone();
                                }
                                id
                            })
                            .inner;
                        field(ui, p, &mut v, label);
                        if !p.description.is_empty() {
                            ui.label(egui::RichText::new(&p.description).small().weak());
                        }
                        ui.add_space(2.);
                        if v != *old {
                            changed = true;
                            if v == p.default {
                                values.remove(&p.name);
                            } else {
                                values.insert(p.name.clone(), v);
                            }
                        }
                    });
                }
            });
    }
    changed
}

/// Draw one parameter inside a UI scoped to the parameter's name.
pub fn field(ui: &mut Ui, p: &Parameter, value: &mut Literal, label: egui::Id) {
    if let Widget::Options(choices) = &p.widget {
        egui::ComboBox::from_id_salt("options")
            .width(ui.available_width())
            .selected_text(choices.iter().find(|(v, _)| v == value).map_or_else(|| source(value), |(_, s)| s.clone()))
            .show_ui(ui, |ui| {
                for (v, name) in choices {
                    ui.selectable_value(value, v.clone(), name);
                }
            });
        return;
    }
    match value {
        Literal::Number(x) => {
            if let Widget::Range { min, max, step } = p.widget {
                let min = min.unwrap_or(0.);
                // Match the web slider after entering a fractional value or loading a preset.
                // A step controls the slider. The number field accepts finer manual input.
                let discrete = x.fract() == 0. && min.fract() == 0. && max - min >= 5.;
                let speed = step.filter(|s| s.is_finite() && *s > 0.).unwrap_or(if discrete {
                    1.
                } else {
                    (max - min).abs() / 200.
                });
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 66. - ui.spacing().item_spacing.x).max(40.);
                    workbox_cad_ui::theme::range_slider(ui, x, min..=max, speed, width).labelled_by(label);
                    ui.add_sized(
                        [66., 25.],
                        egui::DragValue::new(x)
                            .speed(speed.max(0.000001))
                            .range(min.min(max)..=max.max(min))
                            .clamp_existing_to_range(false),
                    )
                    .labelled_by(label);
                });
            } else {
                let edit = egui::DragValue::new(x).speed(if let Widget::Step(step) = p.widget { step } else { 0.1 });
                ui.add_sized([ui.available_width(), 25.], edit).labelled_by(label);
            }
        }
        Literal::Vector(items) => {
            ui.horizontal_wrapped(|ui| {
                let width = ((ui.available_width() + ui.spacing().item_spacing.x) / items.len().max(1) as f32
                    - ui.spacing().item_spacing.x)
                    .max(48.);
                for x in items {
                    let mut edit = egui::DragValue::new(x).speed(0.1);
                    match p.widget {
                        Widget::Step(step) => edit = edit.speed(step),
                        Widget::Range { min, max, step } => {
                            edit = edit
                                .range(min.unwrap_or(0.)..=max)
                                .clamp_existing_to_range(false)
                                .speed(step.unwrap_or(0.1))
                        }
                        _ => {}
                    }
                    ui.add_sized([width, 25.], edit).labelled_by(label);
                }
            });
        }
        Literal::String(s) => {
            let mut edit = egui::TextEdit::singleline(s);
            if let Widget::MaxLength(n) = p.widget {
                edit = edit.char_limit(n);
            }
            ui.add(edit.desired_width(f32::INFINITY)).labelled_by(label);
        }
        Literal::Bool(v) => {
            ui.checkbox(v, "").labelled_by(label);
        }
    }
}
