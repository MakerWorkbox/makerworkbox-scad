//! Colors and controls shared by the desktop workbenches.
use egui::{
    Button, Color32, Context, CornerRadius, FontId, Frame, RichText, Sense, Stroke, TextStyle, Theme, Ui, vec2,
};
pub const HEADER: Color32 = Color32::from_rgb(17, 46, 44);
pub const RAIL: Color32 = Color32::from_rgb(9, 31, 32);
pub const MINT: Color32 = Color32::from_rgb(165, 232, 228);
pub const GREEN: Color32 = Color32::from_rgb(8, 102, 81);
pub const PINK: Color32 = Color32::from_rgb(231, 204, 244);

pub fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(150, 222, 197) } else { GREEN }
}

pub fn install(ctx: &Context) {
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            let dark = theme == Theme::Dark;
            let pick = |a: [u8; 3], b: [u8; 3]| {
                let [r, g, b] = if dark { a } else { b };
                Color32::from_rgb(r, g, b)
            };
            let face = pick([37, 43, 47], [255, 255, 255]);
            let panel = pick([29, 33, 37], [255, 255, 255]);
            let line = pick([69, 81, 86], [219, 227, 225]);
            let border = pick([97, 120, 123], [207, 218, 215]);
            let text = pick([230, 238, 235], [28, 50, 53]);
            let dim = pick([175, 192, 193], [86, 108, 109]);
            let hover = pick([52, 62, 67], [237, 245, 241]);
            s.spacing.item_spacing = vec2(8., 7.);
            s.spacing.button_padding = vec2(11., 6.);
            s.spacing.interact_size = vec2(32., 32.);
            for (style, size) in
                [(TextStyle::Body, 13.), (TextStyle::Small, 12.), (TextStyle::Button, 13.), (TextStyle::Heading, 19.)]
            {
                s.text_styles.insert(style, FontId::proportional(size));
            }
            let v = &mut s.visuals;
            // On Windows keep the hinted glyph outlines on whole physical pixels.
            // Rounding the text origin alone still allows fractional glyph offsets.
            #[cfg(windows)]
            {
                v.text_options.font_hinting = true;
                v.text_options.subpixel_binning = false;
            }
            v.panel_fill = panel;
            v.window_fill = face;
            v.extreme_bg_color = pick([22, 28, 31], [246, 249, 248]);
            v.window_stroke = Stroke::new(1., line);
            v.hyperlink_color = pick([150, 222, 197], [8, 102, 81]);
            v.selection.bg_fill = pick([36, 83, 76], [186, 233, 216]);
            v.selection.stroke = Stroke::new(1., text);
            v.weak_text_color = Some(dim);
            for (state, fill) in [
                (&mut v.widgets.inactive, face),
                (&mut v.widgets.hovered, hover),
                (&mut v.widgets.active, v.selection.bg_fill),
                (&mut v.widgets.open, hover),
                (&mut v.widgets.noninteractive, panel),
            ] {
                state.corner_radius = CornerRadius::same(7);
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.fg_stroke = Stroke::new(1., text);
                state.bg_stroke = Stroke::new(1., border);
                state.expansion = 0.;
            }
            v.widgets.noninteractive.bg_stroke = Stroke::new(1., line);
        });
    }
}

#[cfg(all(windows, test))]
#[test]
fn windows_text_uses_pixel_aligned_glyphs_in_both_themes() {
    let ctx = Context::default();
    install(&ctx);
    for theme in [Theme::Dark, Theme::Light] {
        let style = ctx.style_of(theme);
        assert!(style.visuals.text_options.font_hinting);
        assert!(!style.visuals.text_options.subpixel_binning);
    }
}

/// Property panels share the same visual rhythm in the standalone editor and host.
pub const ROW: f32 = 30.;
pub const INSET: i8 = 12;
pub const LABEL: f32 = 102.;
pub const GAP: f32 = 6.;
pub fn properties(ui: &mut Ui) {
    let spacing = ui.spacing_mut();
    spacing.item_spacing = vec2(8., GAP);
    spacing.button_padding = vec2(9., 4.);
    spacing.interact_size.y = ROW;
    spacing.indent = 10.;
    spacing.slider_rail_height = 6.;
    let v = ui.visuals_mut();
    v.handle_shape = egui::style::HandleShape::Circle;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 5.into();
    }
}
pub fn panel_frame(ui: &Ui) -> Frame {
    Frame::new().fill(ui.visuals().panel_fill).inner_margin(INSET)
}
pub fn sidebar(ui: &mut Ui, id: &'static str, body: impl FnOnce(&mut Ui)) {
    let compact = ui.available_width() < 940.;
    egui::Panel::left(id)
        .default_size(if compact { 288. } else { 330. })
        .size_range(288.0..=if compact { 310. } else { 410. })
        .frame(panel_frame(ui))
        .show(ui, |ui| {
            properties(ui);
            body(ui);
        });
}

pub fn list_row(ui: &mut Ui, selected: bool, title: impl Into<String>, detail: impl Into<String>) -> egui::Response {
    ui.add_sized(
        [ui.available_width(), ROW],
        Button::selectable(selected, title.into()).right_text(detail.into()).truncate(),
    )
}
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(5.);
    let heading = egui::FontFamily::Name("Workbox heading".into());
    let mut text = RichText::new(title).strong().size(14.);
    if ui.fonts(|f| f.families().contains(&heading)) {
        text = text.family(heading);
    }
    ui.label(text);
}
pub fn field<R>(ui: &mut Ui, label: &str, draw: impl FnOnce(&mut Ui) -> R) -> R {
    field_row(ui, label, draw).1
}
pub fn field_response(ui: &mut Ui, label: &str, draw: impl FnOnce(&mut Ui) -> egui::Response) -> egui::Response {
    let (id, response) = field_row(ui, label, draw);
    response.labelled_by(id)
}
fn field_row<R>(ui: &mut Ui, label: &str, draw: impl FnOnce(&mut Ui) -> R) -> (egui::Id, R) {
    if ui.available_width() < 232. {
        let id = ui.label(label).id;
        return (id, draw(ui));
    }
    ui.horizontal(|ui| {
        let id = ui
            .allocate_ui_with_layout(vec2(LABEL, ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(LABEL);
                ui.add(egui::Label::new(label).wrap())
            })
            .inner
            .id;
        let inner = ui
            .allocate_ui_with_layout(
                vec2(ui.available_width(), ROW),
                egui::Layout::left_to_right(egui::Align::Center),
                draw,
            )
            .inner;
        (id, inner)
    })
    .inner
}

pub const SINGLE_PANE_WIDTH: f32 = 900.;

pub fn tab_strip(ui: &mut Ui, width: f32, labels: &[&str], current: usize) -> usize {
    let mut next = current;
    let (rect, strip) = ui.allocate_exact_size(egui::vec2(width, 34.), egui::Sense::hover());
    let group = ui.new_child(egui::UiBuilder::new().id_salt(strip.id).max_rect(rect));
    group.ctx().accesskit_node_builder(group.scope_id(), |node| node.set_role(egui::Role::TabList));
    let step = width / labels.len() as f32;
    let id = group.scope_id();
    let accent = accent(ui);
    for (n, &label) in labels.iter().enumerate() {
        let r = egui::Rect::from_min_size(rect.min + egui::vec2(step * n as f32, 0.), egui::vec2(step, 34.));
        let resp = group.interact(r, id.with(n), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = current == n;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, resp.enabled(), active, label));
        if resp.clicked() {
            next = n;
            resp.request_focus();
        }
        if resp.has_focus() {
            for (key, delta) in [(egui::Key::ArrowLeft, labels.len() - 1), (egui::Key::ArrowRight, 1)] {
                if group.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    next = (n + delta) % labels.len();
                    group.memory_mut(|m| m.request_focus(id.with(next)));
                }
            }
        }
        let paint = group.painter();
        let line = group.visuals().widgets.noninteractive.bg_stroke;
        if active {
            paint.line_segment([r.left_top(), r.right_top()], (2.5, accent));
            paint.line_segment([r.left_top(), r.left_bottom()], line);
            paint.line_segment([r.right_top(), r.right_bottom()], line);
        } else {
            paint.rect_filled(
                r,
                0.,
                if resp.hovered() { group.visuals().widgets.hovered.bg_fill } else { group.visuals().faint_bg_color },
            );
            paint.line_segment([r.left_bottom(), r.right_bottom()], line);
        }
        if resp.has_focus() && !resp.hovered() {
            paint.rect_stroke(r.shrink(3.), 2., (1., accent), egui::StrokeKind::Inside);
        }
        paint.with_clip_rect(paint.clip_rect().intersect(r.shrink(3.))).text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(14.),
            if active { accent } else { group.visuals().text_color() },
        );
    }
    next
}

pub fn pane_tabs(ui: &mut Ui, id: &'static str, names: &[&str], current: usize) -> usize {
    egui::Panel::top(id)
        .frame(Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(10, 3)))
        .show(ui, |ui| tab_strip(ui, ui.available_width(), names, current))
        .inner
}
pub fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).strong().color(Color32::WHITE))
        .fill(GREEN)
        .stroke(Stroke::new(1., Color32::from_rgb(81, 172, 146)))
}

/// Numeric grid controls use a shared border and have independent keyboard focus.
pub fn stepper(ui: &mut Ui, label: &str, value: &mut u8, max: u8) {
    scaled_stepper(ui, label, value, max, 1);
}

/// Store integer ticks while displaying and accepting their value in user units.
pub fn scaled_stepper(ui: &mut Ui, label: &str, value: &mut u8, max: u8, ticks: u8) {
    let caption = ui.small(label);
    let width = ui.available_width();
    let border = ui.visuals().widgets.inactive.bg_stroke;
    Frame::new().stroke(border).corner_radius(5).fill(ui.visuals().widgets.inactive.bg_fill).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.horizontal(|ui| {
            let step = |ui: &mut Ui, symbol: &str, enabled: bool, hint: &str| {
                ui.add_enabled(
                    enabled,
                    Button::new(RichText::new(symbol).size(16.)).frame(false).min_size(vec2(24., ROW)),
                )
                .on_hover_text(format!("{hint} {label}"))
                .clicked()
            };
            if step(ui, "−", *value > 1, "Decrease") {
                *value -= 1;
            }
            ui.add_sized(
                [(width - 50.).max(20.), ROW],
                egui::DragValue::new(value)
                    .range(1..=max)
                    .speed(0.05)
                    .custom_formatter(|n, _| (n / f64::from(ticks)).to_string())
                    .custom_parser(|s| s.parse::<f64>().ok().map(|v| v * f64::from(ticks)))
                    .update_while_editing(false),
            )
            .labelled_by(caption.id);
            if step(ui, "+", *value < max, "Increase") {
                *value += 1;
            }
        });
    });
}

pub fn toggle(ui: &mut Ui, label: &str, value: &mut bool) {
    let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *value, label));
    let center = rect.left_center() + vec2(18., 0.);
    let track = egui::Rect::from_center_size(center, vec2(36., 21.));
    let color = if *value { accent(ui) } else { Color32::from_rgb(104, 121, 125) };
    ui.painter().rect_filled(track, 11, color);
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(track.expand(2.), 12, Stroke::new(1., accent(ui)), egui::StrokeKind::Outside);
    }
    let thumb = if *value && ui.visuals().dark_mode { HEADER } else { Color32::WHITE };
    ui.painter().circle_filled(center + vec2(if *value { 7.5 } else { -7.5 }, 0.), 7., thumb);
    ui.painter_at(rect).text(
        center + vec2(27., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        ui.visuals().text_color(),
    );
}

/// A compact slider that inherits the workbench accent and preserves values on display.
pub fn range_slider(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    width: f32,
) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = width;
        ui.spacing_mut().interact_size.y = 18.;
        let v = ui.visuals_mut();
        let accent = v.selection.stroke.color;
        v.selection.bg_fill = accent;
        v.widgets.inactive.bg_fill = Color32::from_gray(if v.dark_mode { 78 } else { 196 });
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.fg_stroke = Stroke::new(2., accent);
        }
        v.widgets.hovered.bg_fill = accent;
        v.widgets.active.bg_fill = accent;
        let mut slider =
            egui::Slider::new(value, range).clamping(egui::SliderClamping::Edits).show_value(false).trailing_fill(true);
        if step.is_finite() && step > 0. {
            slider = slider.step_by(step);
        }
        ui.add(slider)
    })
    .inner
}
