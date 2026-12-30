use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, vec2};
use workbox_viewport::Camera;
use workbox_viewport_gpu::Style;

const VIEWS: [(&str, f64, f64); 7] = [
    ("Diagonal", 55., 25.),
    ("Front", 90., 0.),
    ("Back", 90., 180.),
    ("Left", 90., 270.),
    ("Right", 90., 90.),
    ("Top", 0., 0.),
    ("Bottom", 180., 0.),
];
const COLORS: [Color32; 3] =
    [Color32::from_rgb(218, 66, 75), Color32::from_rgb(48, 165, 97), Color32::from_rgb(69, 113, 220)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compass {
    pub zoom_speed: f64,
    pub material: [u8; 3],
    pub orthographic: bool,
    pub hide_grid: bool,
    pub axes: bool,
    pub style: Style,
}

impl Default for Compass {
    fn default() -> Self {
        Self {
            zoom_speed: 1.,
            material: [74, 163, 168],
            orthographic: false,
            hide_grid: false,
            axes: false,
            style: Style::Shaded,
        }
    }
}
#[derive(Clone, Copy)]
enum Icon {
    Home,
    Reverse,
    Options,
    Grid,
}

fn button(ui: &mut Ui, center: Pos2, icon: Icon, active: bool) -> egui::Response {
    let label = match icon {
        Icon::Home => "Home",
        Icon::Reverse => "Reverse view",
        Icon::Options => "View options",
        Icon::Grid => "Ground grid",
    };
    let r = ui.interact(Rect::from_center_size(center, vec2(28., 28.)), ui.scope_id().with(label), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let v = ui.visuals();
    let p = ui.painter();
    let fill = if active || r.hovered() { v.selection.bg_fill } else { v.widgets.inactive.bg_fill };
    p.circle_filled(center, 14., fill);
    p.circle_stroke(center, 14., if r.has_focus() { v.selection.stroke } else { v.window_stroke });
    let line = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| center + vec2(x, y)).collect(),
            Stroke::new(1.55, v.strong_text_color()),
        ));
    };
    match icon {
        Icon::Home => line(&[
            (-6., -1.),
            (0., -6.5),
            (6., -1.),
            (6., 6.),
            (2., 6.),
            (2., 1.),
            (-2., 1.),
            (-2., 6.),
            (-6., 6.),
            (-6., -1.),
        ]),
        Icon::Reverse => {
            line(&[(-6., 5.), (-6., 2.), (-5., 0.), (-3., -2.), (6., -2.)]);
            line(&[(1., -7.), (6., -2.), (1., 3.)]);
        }
        Icon::Options => {
            line(&[
                (0., 7.),
                (-6., 3.5),
                (-6., -3.5),
                (0., -7.),
                (6., -3.5),
                (6., 3.5),
                (0., 7.),
                (0., 0.),
                (-6., -3.5),
            ]);
            line(&[(0., 0.), (6., -3.5)]);
        }
        Icon::Grid => {
            for x in [-6., -2., 2., 6.] {
                line(&[(x, -6.), (x, 6.)]);
                line(&[(-6., x), (6., x)]);
            }
        }
    }
    r.on_hover_text(label)
}

impl Compass {
    fn menu(&mut self, ui: &mut Ui, c: &mut Camera, size: [u32; 2], reset: &mut bool) {
        ui.set_min_width(180.);
        ui.spacing_mut().interact_size.y = 24.;
        for (label, ortho) in [("Perspective", false), ("Orthographic", true)] {
            if ui.selectable_value(&mut self.orthographic, ortho, label).clicked() {
                ui.close();
            }
        }
        if ui.button("Isometric").clicked() {
            self.orthographic = true;
            c.look(54.735610317, 45.);
            ui.close();
        }
        ui.separator();
        for (label, style) in
            [("Shaded", Style::Shaded), ("Shaded with outlines", Style::Outlines), ("Wireframe", Style::Wireframe)]
        {
            if ui.selectable_value(&mut self.style, style, label).clicked() {
                ui.close();
            }
        }
        ui.separator();
        if ui.checkbox(&mut self.axes, "Show axes").clicked() {
            ui.close();
        }
        ui.menu_button("Snapping", super::Snapping::controls);
        if ui.button("Fit to view").clicked() {
            c.refit(size);
            *reset = true;
            ui.close();
        }
        ui.separator();
        for (label, pitch, yaw) in VIEWS {
            if ui.button(label).clicked() {
                c.look(pitch, yaw);
                ui.close();
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, c: &mut Camera, size: [u32; 2]) -> bool {
        let center = rect.right_top() + vec2(-61., 63.);
        let mut reset = false;
        let p = ui.painter().clone();
        let bg = if ui.visuals().dark_mode { Color32::from_black_alpha(105) } else { Color32::from_white_alpha(195) };
        p.text(
            center - vec2(0., 48.),
            Align2::CENTER_CENTER,
            "View",
            FontId::proportional(11.),
            ui.visuals().strong_text_color(),
        );
        p.circle_filled(center, 41., bg);
        p.circle_filled(center, 3.5, Color32::GRAY);
        let disc = ui.interact(
            Rect::from_center_size(center, vec2(82., 82.)),
            ui.scope_id().with("orbit-disc"),
            Sense::click_and_drag(),
        );
        if disc.dragged() {
            let d = disc.drag_delta();
            c.orbit([-0.02 * f64::from(d.x), -0.02 * f64::from(d.y)]);
        }
        let mut tips = vec![];
        for (axis, [x, y, z]) in c.view_axes().into_iter().enumerate() {
            for sign in [-1., 1.] {
                let point = center + vec2(x as f32, -y as f32) * (sign * 29.);
                let view = if sign > 0. { [4, 2, 5] } else { [3, 1, 6] }[axis];
                tips.push((z as f32 * sign, point, sign, axis, view));
            }
        }
        tips.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, point, sign, i, _) in &tips {
            p.line_segment([center, point], Stroke::new(if sign > 0. { 2.3 } else { 1. }, COLORS[i]));
        }
        for &(_, point, sign, i, _) in &tips {
            if sign > 0. {
                p.circle_filled(point, 9., COLORS[i]);
                p.text(point, Align2::CENTER_CENTER, ["X", "Y", "Z"][i], FontId::proportional(12.), Color32::WHITE);
            } else {
                p.circle_filled(point, 5., ui.visuals().panel_fill);
                p.circle_stroke(point, 5., Stroke::new(1.5, COLORS[i]));
            }
        }
        if let Some(pos) = disc.hover_pos()
            && let Some((_, _, _, _, i)) = tips.iter().rev().find(|(_, pt, _, _, _)| pt.distance(pos) < 10.)
        {
            let (name, pitch, yaw) = VIEWS[*i];
            if disc.clicked() {
                c.look(pitch, yaw);
                ui.ctx().request_repaint();
            }
            disc.on_hover_text(name);
        }
        if button(ui, center + vec2(-39., -41.), Icon::Home, false).clicked() {
            c.look(55., 25.);
            c.refit(size);
            reset = true;
        }
        if button(ui, center + vec2(39., -41.), Icon::Reverse, false).clicked() {
            c.reverse();
        }
        if button(ui, center + vec2(39., 39.), Icon::Grid, !self.hide_grid).clicked() {
            self.hide_grid = !self.hide_grid;
        }
        if rect.height() >= 156. {
            let snap = super::Snapping::get(ui.ctx());
            let caption = match (snap.grid, snap.shape) {
                (false, false) => "Snap off".to_owned(),
                (false, true) => "Shape snap".to_owned(),
                (true, _) if snap.mm == 0. => "Snap · Auto".to_owned(),
                _ => format!("Snap · {} mm", snap.mm),
            };
            let area = Rect::from_center_size(center + vec2(0., 72.), vec2(108., 24.));
            let response = ui.put(area, egui::Button::new(caption));
            egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_width(194.);
                super::Snapping::controls(ui);
            });
        }
        let options = button(ui, center + vec2(-39., 39.), Icon::Options, false);
        egui::Popup::menu(&options)
            .align(egui::RectAlign::LEFT_START)
            .anchor(Rect::from_min_size(center - vec2(59., 55.), vec2(1., 108.)))
            .show(|ui| {
                ui.set_width(196.);
                ui.set_max_height((rect.height() - 20.).max(120.));
                egui::ScrollArea::vertical()
                    .max_height((rect.height() - 20.).max(120.))
                    .show(ui, |ui| self.menu(ui, c, size, &mut reset));
            });
        reset
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn controls_intercept_picks_and_change_view() {
    use egui_kittest::{Harness, kittest::Queryable};
    let size = [800, 600];
    let camera = Camera::fit([-1.; 3], [1.; 3], size).unwrap();
    let mut h = Harness::builder().with_size(vec2(800., 600.)).build_ui_state(
        |ui, (options, c, picks)| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
            if response.clicked() {
                *picks += 1;
            }
            options.show(ui, rect, c, size);
        },
        (Compass::default(), camera, 0),
    );
    h.get_by_label("Ground grid").click();
    h.run();
    assert!(h.state().0.hide_grid);
    h.get_by_label("Snap · 1 mm").click();
    h.run();
    h.get_by_label("5").click();
    h.run();
    h.get_by_label("Snap · 5 mm");
    assert_eq!(super::Snapping::get(&h.ctx).mm, 5.);
    h.get_by_label("Shape snap").click();
    h.run();
    assert!(!super::Snapping::get(&h.ctx).shape);
    h.get_by_label("Grid snap").click();
    h.run();
    assert!(!super::Snapping::get(&h.ctx).grid);
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Reverse view").click();
    h.run();
    assert!(h.state().1.view_axes()[1][2] > 0.);
    h.get_by_label("Home").click();
    h.run();
    assert_eq!(h.state().1.view_axes(), camera.view_axes());
    for label in ["Orthographic", "Wireframe", "Shaded with outlines", "Show axes", "Top"] {
        h.get_by_label("View options").click();
        h.run();
        h.get_by_label(label).scroll_to_me();
        h.run();
        h.get_by_label(label).click();
        h.run();
    }
    assert!(h.state().0.orthographic && h.state().0.axes);
    assert_eq!(h.state().0.style, Style::Outlines);
    assert!(h.state().1.view_axes()[2][2] > 0.999);
    assert_eq!(h.state().2, 0);
}
