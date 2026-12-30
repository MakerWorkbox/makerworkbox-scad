use super::*;
use egui::ThemePreference as Theme;
use serde::{Deserialize, Serialize};
use workbox_cad_ui::{Style, ViewOptions};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    theme: u8,
    font_size: u8,
    wrap_lines: bool,
    auto_run: bool,
    follow_code: bool,
    model_color: [u8; 3],
    zoom_speed: f64,
    orthographic: bool,
    edges: bool,
    grid: bool,
    snap_grid: bool,
    snap_shape: bool,
    snap_mm: f64,
    axes: bool,
    wireframe: bool,
    show_sidebar: bool,
    show_parameters: bool,
    show_console: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: 0,
            font_size: 13,
            wrap_lines: false,
            auto_run: true,
            follow_code: true,
            model_color: [214, 169, 60],
            zoom_speed: 1.,
            orthographic: false,
            edges: true,
            grid: true,
            snap_grid: true,
            snap_shape: true,
            snap_mm: 1.,
            axes: true,
            wireframe: false,
            show_sidebar: true,
            show_parameters: true,
            show_console: true,
        }
    }
}
impl Settings {
    fn theme(self) -> Theme {
        match self.theme {
            1 => Theme::Light,
            2 => Theme::Dark,
            _ => Theme::System,
        }
    }
    fn appearance(self) -> ViewOptions {
        ViewOptions {
            material: self.model_color,
            zoom_speed: self.zoom_speed.clamp(0.25, 3.),
            orthographic: self.orthographic,
            hide_grid: !self.grid,
            axes: self.axes,
            style: if self.wireframe {
                Style::Wireframe
            } else if self.edges {
                Style::Outlines
            } else {
                Style::Shaded
            },
        }
    }
    fn draw(&mut self, ui: &mut Ui, query: &str) {
        let mut any = false;
        let mut last = "";
        macro_rules! row {
            ($ui:ident,$group:literal,$keywords:literal,$body:expr) => {{
                let words = concat!($group, " ", $keywords).to_lowercase();
                if query.split_whitespace().all(|term| words.contains(term)) {
                    any = true;
                    if last != $group {
                        if !last.is_empty() {
                            ui.add_space(3.);
                            ui.separator();
                        }
                        ui.add_space(3.);
                        ui.label(egui::RichText::new($group).strong().color(workbox_cad_ui::theme::accent(ui)));
                        last = $group;
                    }
                    ui.horizontal(|$ui| {
                        $body;
                    });
                }
            }};
        }
        row!(ui, "Appearance", "theme system light dark", {
            ui.label("Theme");
            shell::theme_choices(ui, &mut self.theme);
        });
        row!(ui, "SCAD preview", "colour color of models", {
            ui.label("Model color");
            ui.color_edit_button_srgb(&mut self.model_color);
        });
        row!(ui, "SCAD editor", "text size font", {
            let caption = ui.label("Text size");
            ui.add(egui::DragValue::new(&mut self.font_size).range(9..=28)).labelled_by(caption.id);
        });
        row!(ui, "SCAD editor", "wrap long lines", ui.checkbox(&mut self.wrap_lines, "Wrap long lines"));
        row!(
            ui,
            "SCAD editor",
            "preview while typing live auto run",
            ui.checkbox(&mut self.auto_run, "Preview while typing")
        );
        row!(
            ui,
            "SCAD editor",
            "show handles for the call at the cursor gizmo",
            ui.checkbox(&mut self.follow_code, "Show handles for the call at the cursor")
        );
        row!(ui, "SCAD view", "zoom speed mouse wheel", {
            let id = ui.label("Zoom speed").id;
            ui.add(egui::Slider::new(&mut self.zoom_speed, 0.25..=3.).step_by(0.25).suffix("×").trailing_fill(true))
                .labelled_by(id);
        });
        row!(
            ui,
            "SCAD view",
            "without perspective orthographic projection",
            ui.checkbox(&mut self.orthographic, "Without perspective")
        );
        row!(ui, "SCAD view", "edges outlines", ui.checkbox(&mut self.edges, "Edges"));
        row!(ui, "SCAD view", "grid", ui.checkbox(&mut self.grid, "Grid"));
        row!(ui, "SCAD view", "axes xyz", ui.checkbox(&mut self.axes, "Axes"));
        row!(ui, "SCAD view", "wireframe", ui.checkbox(&mut self.wireframe, "Wireframe"));
        if query.trim().is_empty() {
            row!(ui, "SCAD panels", "", {
                ui.spacing_mut().item_spacing.x = 10.;
                ui.checkbox(&mut self.show_sidebar, "Files and outline");
                ui.checkbox(&mut self.show_parameters, "Parameters");
                ui.checkbox(&mut self.show_console, "Console");
            });
        } else {
            row!(ui, "SCAD panels", "files sidebar outline", ui.checkbox(&mut self.show_sidebar, "Files and outline"));
            row!(ui, "SCAD panels", "parameters customizer", ui.checkbox(&mut self.show_parameters, "Parameters"));
            row!(ui, "SCAD panels", "console messages", ui.checkbox(&mut self.show_console, "Console"));
        }
        let _ = last;
        if !any {
            ui.label("No settings match your search.");
        }
    }
}

#[derive(Default)]
pub(super) struct Preferences {
    values: Settings,
    path: Option<PathBuf>,
    pending: Option<Instant>,
    retry_on_exit: bool,
    preferred_panels: Option<(bool, bool)>,
    pub open: bool,
    query: String,
    pub follow: Option<(u64, Instant)>,
}
impl Preferences {
    pub fn initial_panels(&mut self, c: &mut Controls, width: f32) {
        let s = &mut self.values;
        self.preferred_panels = Some((s.show_sidebar, s.show_parameters));
        s.show_sidebar &= width >= 1030.;
        s.show_parameters &= width >= 1150.;
        c.nav.sidebar = s.show_sidebar;
        c.params = s.show_parameters;
    }
    fn record(&mut self, s: Settings) {
        if let Some((left, right)) = &mut self.preferred_panels {
            if self.values.show_sidebar != s.show_sidebar {
                *left = s.show_sidebar;
            }
            if self.values.show_parameters != s.show_parameters {
                *right = s.show_parameters;
            }
        }
        self.values = s;
    }
    pub fn editor(&self) -> (f32, bool) {
        (self.values.font_size.into(), self.values.wrap_lines)
    }
    pub fn follows(&self) -> bool {
        self.values.follow_code
    }
    pub fn init(view: &mut SolidView) -> Self {
        *view.options() = Settings::default().appearance();
        Self::default()
    }
    fn flush(&mut self) -> Result<(), String> {
        if let Some(path) = &self.path
            && (self.pending.take().is_some() || self.retry_on_exit)
        {
            self.retry_on_exit = true;
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut saved = self.values;
            if let Some((left, right)) = self.preferred_panels {
                saved.show_sidebar = left;
                saved.show_parameters = right;
            }
            write(path, &serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?, None)?;
            self.retry_on_exit = false;
        }
        Ok(())
    }
}
impl Drop for Preferences {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}
impl Workbench {
    /// Called only by the suite host. Tests and standalone embeds stay in memory.
    pub fn restore_standalone_preferences(&mut self, ctx: &egui::Context) {
        if let Some(root) = dirs::config_dir() {
            let dir = root.join("MakerWorkbox/SCAD Native");
            self.projects.load(dir.join("projects.json"));
            self.load_preferences(ctx, dir.join("settings.json"));
        }
    }
    pub fn restore_preferences(&mut self, ctx: &egui::Context) {
        if let Some(root) = dirs::config_dir() {
            self.projects.load(root.join("MakerWorkbox/Desktop/scad/projects.json"));
            self.load_preferences(ctx, root.join("MakerWorkbox/Desktop/scad/settings.json"));
        }
    }
    fn load_preferences(&mut self, ctx: &egui::Context, path: PathBuf) {
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Settings>(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.to_string()),
        };
        match data {
            Ok(mut s) => {
                s.font_size = s.font_size.clamp(9, 28);
                s.zoom_speed = s.zoom_speed.clamp(0.25, 3.);
                self.prefs.path = Some(path);
                self.apply_preferences(ctx, s);
            }
            Err(e) => self.file_error = Some(format!("Could not load settings. {e}")),
        }
    }
    fn apply_preferences(&mut self, ctx: &egui::Context, s: Settings) {
        ctx.set_theme(s.theme());
        workbox_cad_ui::Snapping { grid: s.snap_grid, shape: s.snap_shape, mm: s.snap_mm }.store(ctx);
        *self.view.options() = s.appearance();
        self.controls.nav.sidebar = s.show_sidebar;
        self.controls.params = s.show_parameters;
        self.controls.console = s.show_console;
        self.controls.live = s.auto_run;
        self.prefs.record(s);
        if !s.follow_code {
            self.prefs.follow = None;
        }
    }
    pub(super) fn toggle_display(&mut self, ctx: &egui::Context, action: super::commands::Action) {
        use super::commands::Action::*;
        self.sync_preferences(ctx);
        let mut s = self.prefs.values;
        match action {
            Wrap => s.wrap_lines ^= true,
            Wireframe => s.wireframe ^= true,
            Edges => s.edges ^= true,
            _ => unreachable!(),
        }
        self.apply_preferences(ctx, s);
        self.prefs.pending = Some(Instant::now() + Duration::from_millis(300));
        ctx.request_repaint();
    }
    pub fn show_settings(&mut self) {
        self.prefs.open = true;
        self.prefs.query.clear();
    }
    /// Share appearance and compass changes while each workspace keeps its own camera.
    pub fn show_model_view(&mut self, ui: &mut Ui, view: &mut SolidView) {
        self.host_view(ui, view, false, true);
    }
    pub fn previous_view(&mut self, ui: &mut Ui, view: &mut SolidView) {
        self.host_view(ui, view, false, false);
    }
    pub fn pick_model_view(&mut self, ui: &mut Ui, view: &mut SolidView) -> Option<workbox_cad_ui::SurfaceHit> {
        self.host_view(ui, view, true, false)
    }
    fn host_view(
        &mut self,
        ui: &mut Ui,
        view: &mut SolidView,
        pick: bool,
        measure: bool,
    ) -> Option<workbox_cad_ui::SurfaceHit> {
        let appearance = *self.view.options();
        *view.options() = appearance;
        let hit = if pick {
            view.inspect(ui, false, true)
        } else {
            view.interact(ui, measure);
            None
        };
        if *view.options() != appearance {
            *self.view.options() = *view.options();
            self.sync_preferences(ui.ctx());
        }
        hit
    }
    pub fn sync_preferences(&mut self, ctx: &egui::Context) {
        let mut s = self.prefs.values;
        s.theme = match ctx.options(|o| o.theme_preference) {
            Theme::System => 0,
            Theme::Light => 1,
            Theme::Dark => 2,
        };
        let v = *self.view.options();
        s.wireframe = v.style == Style::Wireframe;
        if !s.wireframe {
            s.edges = v.style == Style::Outlines;
        }
        s.grid = !v.hide_grid;
        let snapping = workbox_cad_ui::Snapping::get(ctx);
        s.snap_grid = snapping.grid;
        s.snap_shape = snapping.shape;
        s.snap_mm = snapping.mm;
        s.axes = v.axes;
        s.orthographic = v.orthographic;
        s.auto_run = self.controls.live;
        s.show_console = self.controls.console;
        if self.controls.nav.initialized {
            s.show_sidebar = self.controls.nav.sidebar;
            s.show_parameters = self.controls.params;
        }
        if s != self.prefs.values {
            self.prefs.record(s);
            self.prefs.pending = Some(Instant::now() + Duration::from_millis(300));
        }
        if let Some(t) = self.prefs.pending {
            if Instant::now() >= t {
                if let Err(e) = self.prefs.flush() {
                    self.file_error = Some(format!("Could not save settings. {e}"));
                }
            } else {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
        }
    }
    pub fn settings_dialog(&mut self, ctx: &egui::Context) {
        self.sync_preferences(ctx);
        if !self.prefs.open {
            return;
        }
        let mut s = self.prefs.values;
        let modal = egui::Modal::new(egui::Id::unique("scad-settings")).show(ctx, |ui| {
            icons::theme(ui);
            workbox_cad_ui::theme::properties(ui);
            let width = (ctx.content_rect().width() - 64.).clamp(270., 430.);
            ui.set_width(width);
            ui.spacing_mut().slider_width = (width - 175.).clamp(90., 165.);
            ui.heading("Settings");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.query)
                    .hint_text("Search settings")
                    .desired_width(f32::INFINITY),
            );
            let height = (ctx.content_rect().height() - 192.).clamp(120., 570.);
            egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                s.draw(ui, &self.prefs.query.to_lowercase());
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Reset all settings").clicked() {
                    s = Settings::default();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        self.prefs.open = false;
                    }
                });
            });
        });
        if modal.should_close() {
            self.prefs.open = false;
        }
        if s != self.prefs.values {
            let start = s.auto_run && !self.controls.live;
            self.apply_preferences(ctx, s);
            self.prefs.pending = Some(Instant::now() + Duration::from_millis(300));
            if start {
                self.run(true);
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn failed_write_retries_on_exit_without_a_repaint_loop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::create_dir(&path).unwrap();
        let mut p = Preferences::default();
        p.path = Some(path.clone());
        p.pending = Some(Instant::now());
        assert!(p.flush().is_err());
        assert!(p.pending.is_none() && p.retry_on_exit);
        fs::remove_dir(&path).unwrap();
        drop(p);
        assert_eq!(serde_json::from_slice::<Settings>(&fs::read(path).unwrap()).unwrap(), Settings::default());
    }
    #[test]
    fn persisted_settings_share_compass_state_without_saving_compact_auto_hide() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"fontSize":90,"zoomSpeed":20,"wrapLines":true,"theme":1,"showConsole":false}"#).unwrap();
        let mut w = Workbench::new(ctx.clone());
        w.load_preferences(&ctx, path.clone());
        assert_eq!(w.prefs.editor(), (28., true));
        assert_eq!(w.view.options().zoom_speed, 3.);
        w.prefs.initial_panels(&mut w.controls, 770.);
        w.controls.nav.initialized = true;
        assert!(!w.controls.params && !w.controls.nav.sidebar);
        w.view.options().style = Style::Wireframe;
        w.view.options().hide_grid = true;
        let snap = workbox_cad_ui::Snapping { grid: true, shape: false, mm: 5. };
        snap.store(&ctx);
        w.sync_preferences(&ctx);
        w.prefs.flush().unwrap();
        workbox_cad_ui::Snapping::default().store(&ctx);
        let mut restored = Workbench::new(ctx.clone());
        restored.load_preferences(&ctx, path);
        assert_eq!(workbox_cad_ui::Snapping::get(&ctx), snap);
        assert!(restored.controls.nav.sidebar && restored.controls.params && !restored.controls.console);
        assert!(restored.view.options().hide_grid);
        assert_eq!(restored.view.options().style, Style::Wireframe);
        restored.reset();
        assert_eq!(w.view.options(), restored.view.options());
    }
}
#[test]
fn shared_settings_apply_each_theme() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut editor = Workbench::new(egui::Context::default());
    editor.show_settings();
    let mut h = Harness::new_ui_state(|ui, editor: &mut Workbench| editor.settings_dialog(ui.ctx()), editor);
    for (label, expected) in [("Light", Theme::Light), ("Dark", Theme::Dark), ("System", Theme::System)] {
        h.run();
        h.get_by_label_contains(label).click();
        h.run();
        assert_eq!(h.state().prefs.values.theme(), expected);
    }
}
