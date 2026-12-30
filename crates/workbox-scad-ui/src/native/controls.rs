use super::*;

pub(super) struct Controls {
    pub nav: super::navigation::Navigation,
    pub running: bool,
    pub flat: bool,
    measure: bool,
    section: Option<workbox_cad_ui::Section>,
    pub preview: bool,
    pub export: Option<(PathBuf, &'static str)>,
    pub check: bool,
    pub printer: scad_check::Settings,
    pub playing: bool,
    pub params: bool,
    time: f64,
    steps: usize,
    next: Instant,
    pub(super) live: bool,
    pub(super) console: bool,
    pub(super) filter: usize,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            nav: super::navigation::Navigation::visible(),
            running: true,
            flat: false,
            measure: false,
            section: None,
            preview: true,
            export: None,
            check: false,
            printer: Default::default(),
            playing: false,
            params: true,
            time: 0.,
            steps: 50,
            next: Instant::now(),
            live: true,
            console: true,
            filter: 0,
        }
    }
}
// Match the standalone model pane's /\$t\b/ test, including source comments.
pub(super) fn uses_time(source: &str) -> bool {
    source
        .match_indices("$t")
        .any(|(at, _)| !source[at + 2..].starts_with(|c: char| c == '_' || c.is_ascii_alphanumeric()))
}

impl Controls {
    pub(super) fn inspecting(&self) -> bool {
        self.measure || self.section.is_some()
    }
    pub(super) fn frame_ready(&mut self, now: Instant) {
        self.next = now + Duration::from_millis(40);
    }
    fn advance(&mut self, now: Instant) -> bool {
        if !self.playing || self.running || now < self.next {
            return false;
        }
        let i = (self.time * self.steps as f64).round() as usize;
        self.time = ((i + 1) % self.steps) as f64 / self.steps as f64;
        true
    }
    pub fn reset(&mut self) {
        self.nav.hidden.clear();
        self.playing = false;
        self.time = 0.;
        self.flat = false;
    }
    pub fn settings(&self) -> RunSettings {
        RunSettings {
            hidden: if self.export.is_some() || self.check { vec![] } else { self.nav.hidden.clone() },
            preview: self.preview,
            time: self.time,
            ..Default::default()
        }
    }
}
pub(super) const SOLID: &[&str] = &["stl", "3mf", "step", "obj", "off", "amf", "csg"];
pub(super) const FLAT: &[&str] = &["svg", "dxf", "csg"];
impl Workbench {
    pub(super) fn edited(&mut self) {
        self.controls.nav.hidden.clear();
        self.workspace.current_mut().custom.invalidate();
        self.stop();
        if self.controls.live {
            self.schedule(Duration::from_millis(280));
        } else {
            self.print.invalidate(&mut self.view);
            self.current = None;
            self.log = Log::default();
            self.error = None;
        }
    }
    pub(super) fn run(&mut self, preview: bool) {
        self.controls.playing = false;
        self.controls.nav.hidden.clear();
        self.schedule(Duration::ZERO);
        self.controls.preview = preview;
    }
    pub(super) fn can_check_print(&self) -> bool {
        self.workspace.runnable() && !self.controls.running && !self.controls.playing
    }
    pub fn check_print(&mut self) {
        self.run(false);
        self.controls.check = true;
        self.print.begin();
    }
    pub(super) fn formats(&self) -> &'static [&'static str] {
        if self.current.is_none() {
            if self.controls.flat {
                &["svg", "dxf", "csg", "stl", "3mf", "step", "obj", "off", "amf"][..]
            } else {
                &["stl", "3mf", "step", "obj", "off", "amf", "csg", "svg", "dxf"][..]
            }
        } else if self.controls.flat {
            FLAT
        } else {
            SOLID
        }
    }
    fn execute(&mut self, ui: &mut Ui, gpu: &RenderState, action: commands::Action) -> Result<(), String> {
        use commands::Action::*;
        use project::symbols::Command;
        if !self.available(action) {
            return Ok(());
        }
        let compact = ui.ctx().content_rect().width() < workbox_cad_ui::theme::SINGLE_PANE_WIDTH;
        let key = egui::Id::unique("scad-compact-pane");
        let hidden_code = compact && ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(0) != 0;
        if compact {
            let page: Option<usize> = match action {
                Sidebar | Console | Reference | New => Some(0),
                Parameters => Some(2),
                Preview | Render | Check | Fit => Some(1),
                _ => None,
            };
            if let Some(page) = page {
                ui.data_mut(|d| d.insert_temp(key, page));
            }
        }
        let chosen = match action {
            Export => Some(self.formats()[0]),
            FormatAs(ext) => Some(ext),
            Picture => Some("png"),
            _ => None,
        };
        if let Some(format) = chosen {
            let name = self
                .workspace
                .target()
                .path
                .as_deref()
                .and_then(Path::file_stem)
                .and_then(|n| n.to_str())
                .unwrap_or("model");
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(format, &[format])
                .set_file_name(format!("{name}.{format}"))
                .save_file()
            {
                if self.workspace.target().path.as_ref() == Some(&path)
                    || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case(format))
                {
                    return Err(format!("Choose a .{format} output file."));
                }
                self.file_error = None;
                if format == "png" {
                    self.export_picture(ui.ctx(), gpu, path)?;
                } else {
                    self.run(false);
                    self.controls.export = Some((path, format));
                }
            }
        }

        if action == Folder
            && let Some(root) = rfd::FileDialog::new().pick_folder()
        {
            self.open_folder(&root, None)?;
        }
        if action == Open
            && let Some(path) = rfd::FileDialog::new().add_filter("OpenSCAD", &["scad"]).pick_file()
        {
            let root = path.parent().ok_or("Missing folder.")?;
            if rfd::MessageDialog::new().set_title("Open SCAD file")
                .set_description(format!("Open {} as the project folder? ZIP exports and shared links can include other files in this folder and its subfolders.",root.display()))
                .set_buttons(rfd::MessageButtons::OkCancel).show()==rfd::MessageDialogResult::Ok {
                self.open_folder(root, Some(&path))?;
            }
        }
        if matches!(action, Save | SaveAs) {
            let copy = action == SaveAs;
            if copy || self.workspace.current().path.is_none() {
                let name = self
                    .workspace
                    .current()
                    .path
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.scad");
                if let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() {
                    self.workspace.save_as(path)?;
                    self.reset();
                }
            } else {
                self.workspace.save_all()?;
                self.file_error = None;
                if self.controls.live {
                    self.run(true);
                }
            }
        }

        match action {
            Projects => self.show_projects(),
            Create => self.new_project_dialog(),
            Archive => self.save_zip(ui.ctx())?,
            Examples => self.show_examples(),
            Libraries => self.show_libraries(),
            Assistant => self.show_assistant(),
            New => self.new_source()?,
            Sidebar => self.controls.nav.sidebar = hidden_code || !self.controls.nav.sidebar,
            Console => self.controls.console = hidden_code || !self.controls.console,
            Parameters if compact => {}
            Parameters => self.controls.params ^= true,
            Preview => self.run(true),
            Render => self.run(false),
            Stop => self.stop(),
            Live => {
                self.controls.live ^= true;
                if self.controls.live {
                    self.run(true);
                }
            }
            Reference => self.controls.nav.reference = true,
            Settings => self.show_settings(),
            Share => self.show_share(ui.ctx()),
            Commands => self.show_commands(),
            Check => self.check_print(),
            Queue => self.request_print_part()?,
            Fit => self.view.fit(),
            Projection => self.view.options().orthographic ^= true,
            Grid => self.view.options().hide_grid ^= true,
            Axes => self.view.options().axes ^= true,
            Wrap | Wireframe | Edges => self.toggle_display(ui.ctx(), action),
            Format => {
                self.assist.clear();
                let editor = &mut self.workspace.current_mut().editor;
                let before = editor.source.clone();
                editor.format();
                if before != editor.source {
                    self.edited();
                }
            }
            Find => self.show_find(None),
            FoldAll(closed) => self.fold_all(closed),
            GoToLine => self.workspace.current_mut().editor.search.request_jump = true,
            Rename => self.workspace.start_symbol(ui.ctx(), Command::Rename),
            References => self.workspace.start_symbol(ui.ctx(), Command::References),
            Definition => self.workspace.start_symbol(ui.ctx(), Command::Definition),
            Folder | Open | Save | SaveAs | Export | FormatAs(_) | Picture => {}
        }
        ui.ctx().request_repaint();
        Ok(())
    }
    fn files(&mut self, ui: &mut Ui, gpu: &RenderState) -> Result<(), String> {
        use commands::Action::*;
        let toolbar_width = ui.available_width();
        let enabled = !self.modal_open();
        let mut chosen = if enabled { self.pending_command.take() } else { None };
        if enabled && chosen.is_none() {
            let cmd = Modifiers::COMMAND;
            chosen = [
                (cmd | Modifiers::SHIFT, Key::P, Commands),
                (cmd | Modifiers::SHIFT, Key::O, Open),
                (cmd, Key::O, Projects),
                (cmd, Key::S, Save),
                (cmd, Key::Comma, Settings),
                (cmd, Key::J, Console),
                (cmd, Key::B, Sidebar),
                (cmd, Key::Num0, Fit),
                (Modifiers::SHIFT, Key::F5, Stop),
                (Modifiers::NONE, Key::F5, Preview),
                (Modifiers::NONE, Key::F6, Render),
                (Modifiers::NONE, Key::F7, Export),
                (Modifiers::NONE, Key::F1, Reference),
            ]
            .into_iter()
            .find_map(|(mods, key, action)| ui.input_mut(|i| i.consume_key(mods, key)).then_some(action));
        }
        for (icon, title, action) in [(Icon::Shapes, "Examples", Examples), (Icon::Library, "Libraries", Libraries)] {
            let button = if toolbar_width >= 940. {
                let label = title;
                ui.add(egui::Button::image_and_text(icon.image(ui), label).frame_when_inactive(false))
                    .on_hover_text(title)
            } else {
                icon.tool(ui, title)
            };
            if button.clicked() {
                chosen = Some(action);
            }
        }
        if self.available(Assistant)
            && ui
                .button(if toolbar_width >= 940. { "AI assistant" } else { "AI" })
                .on_hover_text("Connect an AI assistant")
                .clicked()
        {
            chosen = Some(Assistant);
        }
        ui.separator();
        if Icon::PanelLeft.toggle(ui, "Files · Ctrl+B", self.controls.nav.sidebar).clicked() {
            chosen = Some(Sidebar);
        }
        if ui.ctx().content_rect().width() >= workbox_cad_ui::theme::SINGLE_PANE_WIDTH {
            self.controls.params ^= Icon::SlidersHorizontal.toggle(ui, "Parameters", self.controls.params).clicked();
        }
        // Reserve the right edge for console, sharing, reference and command search.
        let remaining = ui.available_width();
        let expanded = self.queue.enabled && self.queue.profile.is_some() && remaining >= 725.;
        let center = if expanded { 586. } else { 328. };
        let tools = 130.;
        let offset = if expanded { 0. } else { remaining - (toolbar_width + center) * 0.5 };
        ui.add_space(offset.min(remaining - center - tools).max(0.));
        ui.separator();
        if self.controls.running {
            if ui.add(egui::Button::image_and_text(Icon::Square.image(ui), "Stop")).on_hover_text("Shift+F5").clicked()
            {
                chosen = Some(Stop);
            }
        } else if icons::preview(ui).clicked() {
            chosen = Some(Preview);
        }
        if ui
            .add(egui::Button::image_and_text(Icon::Box.image(ui), "Render").frame_when_inactive(false))
            .on_hover_text("Render at full quality · F6")
            .clicked()
        {
            chosen = Some(Render);
        }
        let live = if self.controls.live { Icon::SquareCheck } else { Icon::Square };
        if ui
            .add(
                egui::Button::image_and_text(live.image(ui), "Live")
                    .selected(self.controls.live)
                    .frame_when_inactive(false),
            )
            .on_hover_text("Preview while typing")
            .clicked()
        {
            chosen = Some(Live);
        }
        if !expanded {
            ui.add_space((ui.available_width() - tools - 105.).max(0.));
        }
        if Icon::Terminal.toggle(ui, "Console · Ctrl+J", self.controls.console).clicked() {
            chosen = Some(Console);
        }
        for (icon, title, action) in [
            (Icon::Link, "Share a link", Share),
            (Icon::BookOpen, "Reference · F1", Reference),
            (Icon::Command, "All commands · Ctrl+Shift+P", Commands),
        ] {
            if ui.add_enabled_ui(self.available(action), |ui| icon.tool(ui, title)).inner.clicked() {
                chosen = Some(action);
            }
        }
        if expanded {
            ui.add_space((ui.available_width() - 386.).max(0.));
        }
        if expanded
            && ui
                .add_sized(
                    [150., 30.],
                    egui::Button::new((Icon::PrinterCheck.image(ui), self.queue.printer.as_str())).truncate(),
                )
                .clicked()
        {
            self.queue.edit_printer = true;
        }
        ui.menu_button((Icon::Download.image(ui), "Export", Icon::ChevronDown.image(ui)), |ui| {
            if self.queue.enabled && !expanded {
                if self.queue.profile.is_some()
                    && ui.button((Icon::PrinterCheck.image(ui), self.queue.printer.as_str())).clicked()
                {
                    self.queue.edit_printer = true;
                    ui.close();
                }
                if ui
                    .add_enabled(self.can_queue(), egui::Button::new("Add to print queue"))
                    .on_hover_text("Render a full-quality solid with all operations visible")
                    .clicked()
                {
                    chosen = Some(Queue);
                    ui.close();
                }
                ui.separator();
            }
            for &format in self.formats() {
                if ui.add_enabled(self.available(FormatAs(format)), egui::Button::new(format.to_uppercase())).clicked()
                {
                    chosen = Some(FormatAs(format));
                    ui.close();
                }
            }
            ui.separator();
            if ui.add_enabled(self.available(Picture), egui::Button::new("PNG picture of the view")).clicked() {
                chosen = Some(Picture);
                ui.close();
            }
        });
        if expanded
            && ui
                .add_enabled(self.can_queue(), workbox_cad_ui::theme::primary("Add to queue"))
                .on_hover_text("Render a full-quality solid with all operations visible")
                .clicked()
        {
            chosen = Some(Queue);
        }
        if enabled && let Some(action) = chosen {
            self.execute(ui, gpu, action)?;
        }
        Ok(())
    }
    pub(super) fn toolbar(&mut self, ui: &mut Ui, gpu: &RenderState, host: &shell::Host<'_>) {
        use commands::Action::*;
        if !self.controls.nav.initialized {
            self.controls.nav.initialized = true;
            self.prefs.initial_panels(&mut self.controls, ui.available_width());
        }
        let mut chosen = None;
        if shell::title(ui, host, shell::SCAD, self.workspace.current().name(), self.dirty(), |ui| {
            if self.modal_open() {
                ui.disable();
            }
            ui.menu_button(("File", Icon::ChevronDown.image(ui)), |ui| {
                for (title, action) in [
                    ("New file", New),
                    ("New project…", Create),
                    ("Open SCAD file…   Ctrl+Shift+O", Open),
                    ("Open folder…", Folder),
                    ("Projects…   Ctrl+O", Projects),
                    ("Save   Ctrl+S", Save),
                    ("Save as…", SaveAs),
                    ("Save project as ZIP…", Archive),
                ] {
                    if matches!(action, Open | Save) {
                        ui.separator();
                    }
                    if ui.add_enabled(self.available(action), egui::Button::new(title)).clicked() {
                        chosen = Some(action);
                        ui.close();
                    }
                }
            });
        }) {
            chosen = Some(Settings);
        }
        if chosen.is_some() {
            self.pending_command = chosen;
        }
        shell::toolbar_enabled(ui, host, shell::SCAD, !self.modal_open(), |ui| {
            ui.spacing_mut().item_spacing.x = if ui.available_width() < 670. { 2. } else { 4. };
            ui.spacing_mut().button_padding = egui::vec2(if ui.available_width() < 670. { 4. } else { 6. }, 3.);
            if let Err(e) = self.files(ui, gpu) {
                self.file_error = Some(e);
            }
        });
    }
    fn animation(&mut self, ui: &mut Ui) {
        if !uses_time(self.workspace.target().editor.source()) {
            self.controls.playing = false;
            return;
        }
        let s = &mut self.controls;
        let mut change = false;
        ui.horizontal_wrapped(|ui| {
            let (icon, label) = if s.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
            if icon.tool(ui, label).clicked() {
                s.playing ^= true;
                s.frame_ready(Instant::now());
            }
            change = ui
                .add(egui::Slider::new(&mut s.time, 0.0..=1.).step_by(1. / s.steps as f64).show_value(false))
                .on_hover_text("Time, $t")
                .changed();
            ui.monospace(format!("{:.2}", s.time)).on_hover_text(format!("$t = {}", s.time));
            ui.label("Steps");
            if ui.add(egui::DragValue::new(&mut s.steps).range(2..=1000)).changed() {
                s.frame_ready(Instant::now());
            }
        });
        if self.error.is_some() {
            s.playing = false;
        }
        let now = Instant::now();
        if change || s.advance(now) {
            s.nav.hidden.clear();
            self.schedule(Duration::ZERO);
            ui.ctx().request_repaint();
        } else if s.playing && !s.running {
            ui.ctx().request_repaint_after(s.next.saturating_duration_since(now));
        }
    }
    pub(super) fn panels(&mut self, ui: &mut Ui, gpu: &RenderState) {
        if self.print.open {
            self.print_panel(ui);
        }
        self.model_panel(ui, gpu);
    }
    pub(super) fn console(&mut self, ui: &mut Ui) {
        if !self.controls.console && self.file_error.is_none() && self.disk_error.is_none() {
            return;
        }
        let console = egui::Panel::bottom(if self.controls.console { "scad-log" } else { "scad-status" })
            .resizable(self.controls.console);
        let console = if self.controls.console {
            console
                .default_size(if ui.ctx().content_rect().width() < workbox_cad_ui::theme::SINGLE_PANE_WIDTH {
                    84.
                } else {
                    150.
                })
                .size_range(60.0..=(ui.available_height() * 0.7).max(60.))
        } else {
            console.exact_size(32.)
        };
        console.show(ui, |ui| {
            if let Some(e) = self.file_error.as_ref().or(self.disk_error.as_ref()) {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal_wrapped(|ui| {
                if self.controls.console {
                    for (i, title) in ["All", "Echo", &self.log.problem_label()].into_iter().enumerate() {
                        ui.selectable_value(&mut self.controls.filter, i, title);
                    }
                    if ui.small_button("×").on_hover_text("Hide the console").clicked() {
                        self.controls.console = false;
                    }
                }
                if let Some(model) = &self.current {
                    ui.label(model.complexity());
                } else if self.controls.running {
                    ui.spinner();
                } else if self.error.is_some() {
                    ui.colored_label(ui.visuals().error_fg_color, "Run failed");
                } else {
                    ui.label("Preview stopped");
                }
            });
            if self.controls.console
                && let Err(e) = self.log.show(ui, self.controls.filter, &mut self.workspace, self.error.as_deref())
            {
                self.file_error = Some(e);
            }
        });
    }
    pub fn set_section(&mut self, enabled: bool) {
        self.controls.section = enabled.then(Default::default);
    }
    fn section_bar(&mut self, ui: &mut Ui) {
        use workbox_cad_ui::Axis;
        let Some(section) = &mut self.controls.section else {
            self.view.section(None);
            return;
        };
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            for (axis, label) in [(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")] {
                ui.selectable_value(&mut section.axis, axis, label);
            }
            let width = (ui.available_size_before_wrap().x - 152.).clamp(65., 220.);
            workbox_cad_ui::theme::range_slider(ui, &mut section.position, 0.0..=1., 0.005, width)
                .on_hover_text("Position of the section");
            if let Some(at) = self.view.section(Some(*section)) {
                ui.monospace(format!("{at:.2} mm"));
            }
            if Icon::FlipHorizontal2.tool(ui, "Show the other side").clicked() {
                section.flip ^= true;
                self.view.section(Some(*section));
            }
            close = ui.small_button("×").on_hover_text("Close the section").clicked();
        });
        if close {
            self.controls.section = None;
            self.view.section(None);
        }
    }
    pub fn toggle_parts(&mut self) {
        if !self.modeling.take().is_some_and(|t| t.is_parts())
            && self.ready()
            && !self.controls.flat
            && !self.controls.playing
        {
            self.inspector = None;
            self.controls.measure = false;
            self.controls.section = None;
            self.modeling = Some(modeling::Tool::parts());
        }
    }
    pub fn toggle_blend(&mut self) {
        self.toggle_modeling(false);
    }
    pub fn toggle_sketch(&mut self) {
        self.toggle_modeling(true);
    }
    fn toggle_modeling(&mut self, sketch: bool) {
        let same = self.modeling.take().is_some_and(|t| !t.is_parts() && t.sketch.is_some() == sketch);
        if !same && self.ready() && !self.controls.flat && !self.controls.playing {
            self.inspector = None;
            self.controls.measure = false;
            self.controls.section = None;
            self.modeling = Some(modeling::Tool::new(sketch));
        }
    }
    fn model_panel(&mut self, ui: &mut Ui, gpu: &RenderState) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Modeling");
                let available = self.ready() && !self.controls.flat && !self.controls.playing;
                if ui
                    .add_enabled_ui(available, |ui| {
                        Icon::SquareRoundCorner.toggle(
                            ui,
                            "Fillet or chamfer edges",
                            self.modeling.as_ref().is_some_and(|t| !t.is_parts() && t.sketch.is_none()),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.toggle_blend();
                }
                if ui
                    .add_enabled_ui(available, |ui| {
                        Icon::Move3d.toggle(
                            ui,
                            "Move and resize parts",
                            self.modeling.as_ref().is_some_and(|t| t.is_parts()),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.toggle_parts();
                }
                if ui
                    .add_enabled_ui(available, |ui| {
                        Icon::PencilRuler.toggle(
                            ui,
                            "Draw a sketch on a face",
                            self.modeling.as_ref().is_some_and(|t| t.sketch.is_some()),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.toggle_sketch();
                }
                ui.separator();
                ui.strong("Inspection");
                if Icon::Ruler.toggle(ui, "Measure", self.controls.measure).clicked() {
                    self.modeling = None;
                    self.controls.measure ^= true;
                    self.inspector = None;
                }
                if Icon::SquareSplitHorizontal
                    .toggle(ui, "Look inside with a section", self.controls.section.is_some())
                    .clicked()
                {
                    self.modeling = None;
                    self.controls.section = self.controls.section.is_none().then(Default::default);
                }
                if ui
                    .add_enabled_ui(available, |ui| {
                        Icon::CodeXml.toggle(ui, "Find the code of a surface · Ctrl+click", self.inspector.is_some())
                    })
                    .inner
                    .clicked()
                {
                    self.controls.measure = false;
                    self.modeling = None;
                    self.inspector = if self.inspector.is_some() { None } else { Some(Default::default()) };
                }
                if ui
                    .add_enabled_ui(self.can_check_print(), |ui| {
                        Icon::PrinterCheck.toggle(ui, "Check for printing", self.print.open)
                    })
                    .inner
                    .clicked()
                {
                    self.check_print();
                }
            });
            self.section_bar(ui);
            self.surface_bar(ui);
            self.modeling_bar(ui, gpu);
            self.animation(ui);
            if self.ready() || self.controls.playing {
                if self.modeling.as_ref().is_some_and(|t| t.is_parts()) {
                    self.part_view(ui);
                } else if let Some(tool) = &mut self.modeling {
                    let changed = if let Some(s) = &mut tool.sketch {
                        self.view.sketch(ui, s)
                    } else {
                        self.view.choose_edges(ui, &mut tool.selection)
                    };
                    if changed {
                        tool.changed(ui.ctx());
                    }
                } else if self.controls.flat || self.controls.playing {
                    self.view.interact(ui, self.controls.measure);
                } else if let Some(hit) = self.view.inspect(ui, self.controls.measure, self.inspector.is_some()) {
                    self.controls.measure = false;
                    self.inspect_face(hit);
                    ui.ctx().request_repaint();
                }
            } else if self.workspace.runnable() && self.displayed_document == Some(self.model_target().0) {
                // Keep camera navigation, but never pick, edit or export outdated geometry.
                let area = ui.available_rect_before_wrap();
                self.view.interact(ui, false);
                let message = if self.error.is_some() {
                    "Previous preview · Check source"
                } else if self.controls.running {
                    "Updating preview…"
                } else {
                    "Previous preview · F5 to update"
                };
                let ink = ui.visuals().text_color();
                let text = ui.painter().layout_no_wrap(message.into(), egui::TextStyle::Small.resolve(ui.style()), ink);
                let pos = area.min + egui::vec2(10., 8.);
                let painter = ui.painter_at(area);
                painter.rect_filled(
                    egui::Rect::from_min_size(pos, text.size()).expand(4.),
                    3.,
                    ui.visuals().panel_fill,
                );
                painter.galley(pos, text, ink);
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.error.is_some() {
                        "Check the SCAD source"
                    } else if self.controls.running {
                        "Rendering…"
                    } else {
                        "Press F5 to preview"
                    })
                });
            }
        });
    }
}

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn only_time_variable_enables_playback() {
        assert!(uses_time("rotate(360*$t) cube();"));
        assert!(uses_time("$test = $t"));
        assert!(!uses_time("$thickness + $t_1 + $t2"));
    }
    #[test]
    fn wait_after_slow_frames_and_wrap_at_last_step() {
        let mut s = Controls { playing: true, steps: 4, time: 0.75, ..Default::default() };
        let done = Instant::now() + Duration::from_secs(3);
        assert!(!s.advance(done));
        s.running = false;
        s.frame_ready(done);
        assert!(!s.advance(done + Duration::from_millis(39)));
        assert!(s.advance(done + Duration::from_millis(40)));
        assert_eq!(s.settings().time, 0.);
        s.playing = false;
        assert!(!s.advance(done + Duration::from_secs(1)));
    }
}
