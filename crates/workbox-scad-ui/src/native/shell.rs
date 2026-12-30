//! Desktop chrome shared by standalone SCAD and the Maker Workbox suite.
use super::Icon;
use egui::{self, Align, Button, Color32, Frame, Layout, RichText, Sense, Stroke, Ui, ViewportCommand as Cmd, vec2};
use workbox_cad_ui::theme;

#[derive(Clone, Copy)]
pub struct App {
    pub name: &'static str,
    pub description: &'static str,
    pub color: Color32,
    pub icon: Icon,
}
pub const SCAD: App = App {
    name: "SCAD Editor",
    description: "Edit code, model parts and inspect geometry",
    color: Color32::from_rgb(147, 173, 255),
    icon: Icon::CodeXml,
};

pub struct Host<'a> {
    /// Render persistent workbench navigation above the contextual tools in a suite.
    pub navigation: Option<fn(&mut Ui)>,
    /// Optional host-provided artwork for workspace thumbnails.
    pub thumbnail: Option<fn(&Ui, &'static str, egui::Rect) -> bool>,
    pub mark: egui::TextureId,
    pub apps: &'a [App],
    pub utilities: &'a [&'static str],
    pub version: &'a str,
}
pub fn standalone_mark(ctx: &egui::Context) -> egui::TextureHandle {
    let bytes = include_bytes!("../../../../desktop/icons/128x128.png");
    let buf = image::load_from_memory(bytes).expect("bundled SCAD mark").to_rgba8();
    ctx.load_texture(
        "SCAD mark",
        egui::ColorImage::from_rgba_unmultiplied([buf.width() as usize, buf.height() as usize], &buf),
        Default::default(),
    )
}

/// Run from App::logic so minimized windows use the same discard and save guards.
pub fn close_request(ctx: &egui::Context, allow: impl FnOnce() -> bool) -> bool {
    if !ctx.input(|i| i.viewport().close_requested()) {
        return false;
    }
    if allow() {
        return true;
    }
    ctx.send_viewport_cmd(Cmd::CancelClose);
    false
}
pub fn viewport(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    builder.with_decorations(!cfg!(windows))
}
pub fn take_switch(ctx: &egui::Context) -> Option<&'static str> {
    ctx.data_mut(|d| d.remove_temp(egui::Id::unique("workbox-switch")))
}
fn palette(ui: &Ui, app: App) -> Color32 {
    if ui.visuals().dark_mode { app.color } else { app.color.gamma_multiply(0.55).to_opaque() }
}
fn picker(ui: &mut Ui, host: &Host<'_>, app: App) {
    let narrow = ui.available_width() < 960.;
    let switchable = host.apps.len() > 1 || !host.utilities.is_empty();
    let (rect, r) = ui.allocate_exact_size(
        vec2(if narrow { 144. } else { 190. }, 44.),
        if switchable { Sense::click() } else { Sense::hover() },
    );
    if switchable {
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, r.enabled(), format!("Switch app · {}", app.name))
        });
    }
    let accent = palette(ui, app);
    let p = ui.painter();
    p.rect_filled(
        rect,
        6.,
        if switchable && (r.hovered() || r.has_focus()) {
            ui.visuals().selection.bg_fill
        } else {
            ui.visuals().extreme_bg_color
        },
    );
    p.rect_filled(egui::Rect::from_min_size(rect.min + vec2(7., 0.), vec2(rect.width() - 14., 2.5)), 1., accent);
    let left = rect.left_center() + vec2(23., 0.);
    if !host.thumbnail.is_some_and(|paint| paint(ui, app.name, egui::Rect::from_center_size(left, vec2(32., 32.)))) {
        app.icon.image(ui).tint(accent).paint_at(ui, egui::Rect::from_center_size(left, vec2(22., 22.)));
    }
    let label = left + vec2(21., 0.);
    p.text(
        label,
        egui::Align2::LEFT_CENTER,
        app.name,
        egui::FontId::proportional(if narrow { 13. } else { 15. }),
        ui.visuals().strong_text_color(),
    );
    if !switchable {
        return;
    }
    Icon::ChevronDown
        .image(ui)
        .paint_at(ui, egui::Rect::from_center_size(rect.right_center() - vec2(14., 0.), vec2(15., 15.)));
    egui::Popup::menu(&r).width(352.).show(|ui| {
        ui.set_width(348.);
        ui.spacing_mut().item_spacing.y = 3.;
        ui.add_space(3.);
        ui.label(RichText::new("  WORKSPACE").weak().strong().size(11.));
        for &item in host.apps {
            let current = item.name == app.name;
            let (rect, response) = ui.allocate_exact_size(vec2(348., 48.), Sense::click());
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), current, item.name));
            let p = ui.painter();
            let color = palette(ui, item);
            if current || response.hovered() || response.has_focus() {
                p.rect_filled(
                    rect,
                    5.,
                    if current { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.hovered.bg_fill },
                );
            }
            p.rect_filled(egui::Rect::from_min_size(rect.min + vec2(0., 4.), vec2(3., 40.)), 2., color);
            let center = rect.left_center() + vec2(29., 0.);
            let thumb = egui::Rect::from_center_size(center, vec2(40., 40.));
            if !host.thumbnail.is_some_and(|paint| paint(ui, item.name, thumb)) {
                p.rect_filled(egui::Rect::from_center_size(center, vec2(34., 34.)), 6., color.gamma_multiply(0.16));
                item.icon.image(ui).tint(color).paint_at(ui, egui::Rect::from_center_size(center, vec2(21., 21.)));
            }
            let origin = rect.left_center() + vec2(56., 0.);
            p.text(
                origin - vec2(0., 9.),
                egui::Align2::LEFT_CENTER,
                item.name,
                egui::FontId::proportional(14.),
                ui.visuals().strong_text_color(),
            );
            p.text(
                origin + vec2(0., 9.),
                egui::Align2::LEFT_CENTER,
                item.description,
                egui::FontId::proportional(12.),
                ui.visuals().text_color(),
            );
            if current {
                p.text(
                    rect.right_top() + vec2(-12., 5.),
                    egui::Align2::RIGHT_TOP,
                    "Current",
                    egui::FontId::proportional(11.),
                    color,
                );
            }
            if response.clicked() {
                if !current {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("workbox-switch"), item.name));
                    ui.ctx().request_repaint();
                }
                ui.close();
            }
        }
        if !host.utilities.is_empty() {
            ui.add_space(3.);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for &name in host.utilities {
                    if ui.add_sized([110., 30.], Button::new(name).selected(name == app.name)).clicked() {
                        if name != app.name {
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("workbox-switch"), name));
                            ui.ctx().request_repaint();
                        }
                        ui.close();
                    }
                }
            });
        }
    });
}
pub fn toolbar(ui: &mut Ui, host: &Host<'_>, app: App, tools: impl FnOnce(&mut Ui)) {
    toolbar_enabled(ui, host, app, true, tools)
}
pub(super) fn toolbar_enabled(ui: &mut Ui, host: &Host<'_>, app: App, enabled: bool, tools: impl FnOnce(&mut Ui)) {
    if let Some(navigation) = host.navigation {
        egui::Panel::top("workbox-navigation")
            .exact_size(40.)
            .frame(Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(8, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if !enabled {
                        ui.disable();
                    }
                    navigation(ui);
                });
            });
    }
    egui::Panel::top("workbox-tools")
        .exact_size(54.)
        .frame(
            Frame::new()
                .fill(ui.visuals().window_fill)
                .inner_margin(egui::Margin::symmetric(7, 0))
                .stroke(ui.visuals().window_stroke),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                if !enabled {
                    ui.disable();
                }
                if host.navigation.is_none() {
                    picker(ui, host, app);
                    ui.separator();
                }
                ui.spacing_mut().button_padding = vec2(8., 5.);
                ui.spacing_mut().interact_size.y = 30.;
                tools(ui);
            });
        });
}
pub fn title(ui: &mut Ui, host: &Host<'_>, app: App, doc: &str, dirty: bool, actions: impl FnOnce(&mut Ui)) -> bool {
    let mut settings = false;
    let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    if cfg!(windows) && !max {
        resize(ui);
    }
    let title = format!("{}{}   ·   Maker Workbox {}", doc, if dirty { " *" } else { "" }, app.name);
    let key = egui::Id::unique("workbox-window-title");
    if ui.ctx().data(|d| d.get_temp::<String>(key)).as_ref() != Some(&title) {
        ui.ctx().send_viewport_cmd(Cmd::Title(title.clone()));
        ui.ctx().data_mut(|d| d.insert_temp(key, title));
    }
    egui::Panel::top("workbox-title").exact_size(36.).frame(Frame::new().fill(ui.visuals().extreme_bg_color)).show(
        ui,
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing = vec2(4., 3.);
                ui.spacing_mut().button_padding = vec2(6., 3.);
                ui.spacing_mut().interact_size = vec2(26., 25.);
                ui.add_space(8.);
                ui.add(egui::Image::new((host.mark, vec2(24., 24.))));
                ui.label(RichText::new("Maker Workbox").size(14.).strong());
                ui.separator();
                actions(ui);
                ui.separator();
                let space = (ui.available_width() - if cfg!(windows) { 249. } else { 112. }).max(20.);
                let (box_, drag) = ui.allocate_exact_size(vec2(space, 34.), Sense::click_and_drag());
                if dirty {
                    ui.painter().circle_filled(box_.left_center() + vec2(6., 0.), 3.5, theme::accent(ui));
                }
                if drag.double_clicked() {
                    ui.ctx().send_viewport_cmd(Cmd::Maximized(!max));
                } else if drag.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(Cmd::StartDrag);
                }
                drag.on_hover_text(if dirty { format!("{doc} · Unsaved changes") } else { doc.to_owned() });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if cfg!(windows) {
                        for (label, command, index) in [
                            ("Close", Cmd::Close, 0),
                            (if max { "Restore" } else { "Maximize" }, Cmd::Maximized(!max), 1),
                            ("Minimize", Cmd::Minimized(true), 2),
                        ] {
                            let (rect, r) = ui.allocate_exact_size(vec2(40., 35.), Sense::click());
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, r.enabled(), label));
                            let p = ui.painter();
                            let hot = r.hovered() || r.has_focus();
                            if hot {
                                p.rect_filled(
                                    rect,
                                    0.,
                                    if index == 0 {
                                        Color32::from_rgb(191, 52, 61)
                                    } else {
                                        ui.visuals().widgets.hovered.bg_fill
                                    },
                                );
                            }
                            let stroke = Stroke::new(
                                1.2,
                                if hot && index == 0 { Color32::WHITE } else { ui.visuals().text_color() },
                            );
                            let c = rect.center();
                            if index == 0 {
                                for y in [-5., 5.] {
                                    let d = vec2(5., y);
                                    p.line_segment([c - d, c + d], stroke);
                                }
                            } else if index == 1 {
                                let square = egui::Rect::from_center_size(c, vec2(10., 10.));
                                if max {
                                    p.rect_stroke(
                                        square.translate(vec2(2., -2.)),
                                        0.,
                                        stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                p.rect_stroke(square, 0., stroke, egui::StrokeKind::Inside);
                            } else {
                                p.line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], stroke);
                            }
                            if r.on_hover_text(label).clicked() {
                                ui.ctx().send_viewport_cmd(command);
                            }
                        }
                        ui.separator();
                    }
                    settings = Icon::Settings.tool(ui, "Settings · Theme and preferences").clicked();
                    if ui.available_width() >= 52. {
                        ui.label(RichText::new(format!("v{}", host.version)).weak().size(11.));
                    }
                });
            });
        },
    );
    settings
}
fn resize(ui: &Ui) {
    use egui::{CursorIcon as C, ResizeDirection as R};
    let rect = ui.ctx().content_rect();
    let Some(p) = ui.input(|i| i.pointer.hover_pos()) else { return };
    let h = if p.x <= rect.left() + 4. {
        -1
    } else if p.x >= rect.right() - 4. {
        1
    } else {
        0
    };
    let v = if p.y <= rect.top() + 4. {
        -1
    } else if p.y >= rect.bottom() - 4. {
        1
    } else {
        0
    };
    let (dir, cursor) = match (h, v) {
        (-1, -1) => (R::NorthWest, C::ResizeNwSe),
        (1, 1) => (R::SouthEast, C::ResizeNwSe),
        (1, -1) => (R::NorthEast, C::ResizeNeSw),
        (-1, 1) => (R::SouthWest, C::ResizeNeSw),
        (0, -1) => (R::North, C::ResizeVertical),
        (0, 1) => (R::South, C::ResizeVertical),
        (-1, 0) => (R::West, C::ResizeHorizontal),
        (1, 0) => (R::East, C::ResizeHorizontal),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(Cmd::BeginResize(dir));
    }
}
pub(super) fn theme_choices(ui: &mut Ui, selected: &mut u8) {
    for (id, label) in ["System", "Light", "Dark"].into_iter().enumerate() {
        let response =
            ui.add(Button::new(format!("      {label}")).selected(*selected == id as u8).min_size(vec2(96., 29.)));
        let p = ui.painter();
        let c = response.rect.left_center() + vec2(15., 0.);
        let stroke = Stroke::new(1.3, ui.visuals().text_color());
        match id {
            0 => {
                p.rect_stroke(
                    egui::Rect::from_center_size(c - vec2(0., 1.), vec2(14., 10.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                p.line_segment([c + vec2(0., 4.), c + vec2(0., 6.)], stroke);
                p.line_segment([c + vec2(-4., 6.), c + vec2(4., 6.)], stroke);
            }
            1 => {
                p.circle_stroke(c, 3.3, stroke);
                for i in 0..8 {
                    let a = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                    p.line_segment([c + a * 5., c + a * 7.], stroke);
                }
            }
            _ => {
                let mut points = vec![];
                for i in 0..=20 {
                    points.push(c + egui::Vec2::angled(0.13 + i as f32 * 0.22) * 6.6);
                }
                for i in 0..=16 {
                    points.push(c + vec2(5., -5.) + egui::Vec2::angled(3.42 - i as f32 * 0.134) * 6.1);
                }
                points.push(points[0]);
                p.add(egui::Shape::line(points, stroke));
            }
        }
        if *selected == id as u8 {
            let c = response.rect.right_center() - vec2(11., 0.);
            p.add(egui::Shape::line(
                vec![c - vec2(4., 0.), c + vec2(-1., 3.), c + vec2(4., -3.)],
                Stroke::new(1.6, theme::accent(ui)),
            ));
        }
        if response.clicked() {
            *selected = id as u8;
        }
    }
}
pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut heading = fonts.families[&egui::FontFamily::Proportional].clone();
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("WINDIR") {
        let dir = std::path::PathBuf::from(root).join("Fonts");
        for (name, file) in [("body", "segoeui.ttf"), ("heading", "seguisb.ttf")] {
            if let Ok(bytes) = std::fs::read(dir.join(file)) {
                fonts.font_data.insert(name.into(), egui::FontData::from_owned(bytes).into());
                if name == "heading" {
                    heading.insert(0, name.into());
                } else {
                    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, name.into());
                }
            }
        }
    }
    let family = egui::FontFamily::Name("Workbox heading".into());
    fonts.families.insert(family.clone(), heading);
    ctx.set_fonts(fonts);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles.insert(egui::TextStyle::Button, egui::FontId::new(13., family.clone()));
        });
    }
}
#[test]
fn hidden_window_cancels_close_without_a_paint_pass() {
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
    let out = ctx.run_logic(&input, |ctx| assert!(!close_request(ctx, || false)));
    assert!(out.viewport_commands[&egui::ViewportId::ROOT].contains(&Cmd::CancelClose));
    let allowed = ctx.run_logic(&input, |ctx| assert!(close_request(ctx, || true)));
    assert!(allowed.viewport_commands.values().all(|v| !v.contains(&Cmd::CancelClose)));
}
