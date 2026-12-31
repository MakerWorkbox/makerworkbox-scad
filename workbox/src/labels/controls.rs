use super::*;
use eframe::egui::{self, Button, DragValue, Ui};
fn options(ui: &mut Ui, key: &str, v: &mut String, items: &[String]) {
    crate::shell::field_response(ui, key, |ui| {
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .truncate()
            .selected_text(v.as_str())
            .show_ui(ui, |ui| {
                for s in items {
                    ui.selectable_value(v, s.clone(), s);
                }
            })
            .response
            .on_hover_text(v.as_str())
    });
}

fn choice(ui: &mut Ui, v: &mut String, items: &[(&str, &str)]) {
    ui.columns(items.len(), |cols| {
        for (col, &(key, name)) in cols.iter_mut().zip(items) {
            if col
                .add_sized(
                    [col.available_width(), 28.],
                    Button::selectable(v == key, name),
                )
                .clicked()
            {
                *v = key.to_owned();
            }
        }
    });
}

fn number(ui: &mut Ui, caption: &str, field: DragValue<'_>) {
    ui.spacing_mut().item_spacing.y = 2.;
    let label = ui.small(caption);
    ui.add_sized([ui.available_width(), 28.], field)
        .labelled_by(label.id);
}

fn text_block(ui: &mut Ui, t: &mut TextBlock) {
    ui.add(
        egui::TextEdit::singleline(&mut t.text)
            .hint_text("Label text")
            .desired_width(f32::INFINITY)
            .char_limit(200),
    );
    options(ui, "Font", &mut t.font, &CATALOG.fonts);
    options(ui, "Style", &mut t.style, &CATALOG.font_styles);
    choice(
        ui,
        &mut t.align,
        &[("left", "Left"), ("center", "Center"), ("right", "Right")],
    );
    ui.columns(3, |cols| {
        number(
            &mut cols[0],
            "Size (mm)",
            DragValue::new(&mut t.size).range(1.0..=11.).speed(0.1),
        );
        for (col, (axis, v)) in cols[1..]
            .iter_mut()
            .zip([("X (mm)", &mut t.dx), ("Y (mm)", &mut t.dy)])
        {
            number(col, axis, DragValue::new(v).range(-50.0..=50.).speed(0.1));
        }
    });
}

pub(crate) fn edit(ui: &mut Ui, l: &mut Label) {
    crate::shell::section(ui, "Label");
    ui.add(
        egui::TextEdit::singleline(&mut l.name)
            .hint_text("Label name")
            .desired_width(f32::INFINITY)
            .char_limit(240),
    );
    choice(
        ui,
        &mut l.target,
        &[("gridfinity", "Gridfinity"), ("hf", "HF"), ("case", "Case")],
    );
    let case = l.target == "case";
    ui.columns(if case { 3 } else { 2 }, |cols| {
        number(
            &mut cols[0],
            "Quantity",
            DragValue::new(&mut l.qty).range(1..=50),
        );
        if case {
            let s = l.nameplate.get_or_insert(Size {
                width: 60.,
                height: 12.,
            });
            number(
                &mut cols[1],
                "Width (mm)",
                DragValue::new(&mut s.width).range(5.0..=600.),
            );
            number(
                &mut cols[2],
                "Height (mm)",
                DragValue::new(&mut s.height).range(5.0..=30.),
            );
        } else {
            number(
                &mut cols[1],
                "Width (U)",
                DragValue::new(&mut l.width_u)
                    .range(0.25..=8.)
                    .speed(if l.target == "hf" { 0.1 } else { 1. }),
            );
        }
    });
    if !case && l.width_u == 1. {
        workbox_cad_ui::theme::toggle(ui, "Legacy groove", &mut l.backward_compatible);
    }
    l.marking_controls(ui);
}

impl Label {
    fn surface_options(&mut self, ui: &mut Ui) {
        let l = self;
        if !crate::shell::group(
            ui,
            "Surface",
            match l.surface.as_str() {
                "flush" => "Multicolor",
                "emboss" => "Raised",
                _ => "Recessed",
            },
            false,
        ) {
            return;
        }
        choice(
            ui,
            &mut l.surface,
            &[
                ("flush", "Multicolor"),
                ("emboss", "Raised"),
                ("deboss", "Recessed"),
            ],
        );
        if l.flush() {
            ui.horizontal(|ui| {
                grid::color(ui, &mut l.text_color, "Marking color".into());
                ui.label(format!("Flush inlay  ·  {}  ·  3MF", l.text_color));
            });
        }
    }
    pub(crate) fn marking_controls(&mut self, ui: &mut Ui) {
        let l = self;
        l.surface_options(ui);
        ui.separator();
        egui::CollapsingHeader::new("Text 1")
            .default_open(true)
            .show(ui, |ui| text_block(ui, &mut l.text1));
        ui.collapsing("Text 2", |ui| text_block(ui, &mut l.text2));
        if !crate::shell::group(
            ui,
            "Symbols",
            if l.fastener.show {
                "Fastener"
            } else {
                &l.hardware
            },
            false,
        ) {
            return;
        }
        symbols(ui, l);
    }

    pub(crate) fn case_markings(&mut self, ui: &mut Ui) {
        self.surface_options(ui);
        ui.collapsing("Lettering", |ui| {
            let mut block = self.text1.clone();
            text_block(ui, &mut block);
            if !block.text.chars().any(char::is_control) && block.text.encode_utf16().count() <= 200
            {
                if self.name == self.text1.text {
                    self.name.clone_from(&block.text);
                }
                self.text1 = block;
            }
        });
        symbols(ui, self);
    }

    // Measuring the case holder runs SCAD. Defer it until the first selection.
    pub(crate) fn choose_symbols(
        ui: &mut Ui,
        draft: impl FnOnce() -> Result<Self, String>,
    ) -> Result<Option<Self>, String> {
        let mut selection = Self::default();
        symbols(ui, &mut selection);
        if !selection.marked() {
            return Ok(None);
        }
        let mut label = draft()?;
        label.hardware = selection.hardware;
        label.fastener = selection.fastener;
        Ok(Some(label))
    }
}

fn symbols(ui: &mut Ui, l: &mut Label) {
    icons::options(ui, "Hardware", &mut l.hardware);
    let f = &mut l.fastener;
    workbox_cad_ui::theme::toggle(ui, "Fastener symbol", &mut f.show);
    if f.show {
        icons::options(ui, "Head", &mut f.head);
        icons::options(ui, "Shaft", &mut f.shaft);
        icons::options(ui, "Threads", &mut f.threads);
        icons::options(ui, "Driver", &mut f.driver);
        ui.horizontal(|ui| {
            ui.checkbox(&mut f.flange, "Flange");
            ui.checkbox(&mut f.security, "Security");
        });
    }
}
