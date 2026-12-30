//! Native equivalents of the standalone command registry in app/src/commands.ts.
use super::*;
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Action {
    Preview,
    Render,
    Stop,
    Export,
    FormatAs(&'static str),
    Picture,
    Queue,
    Check,
    Save,
    Format,
    Find,
    GoToLine,
    FoldAll(bool),
    Rename,
    References,
    Definition,
    New,
    Projects,
    Open,
    Folder,
    Archive,
    Examples,
    Reference,
    Libraries,
    Assistant,
    Share,
    Settings,
    Fit,
    Sidebar,
    Console,
    Parameters,
    Projection,
    Wireframe,
    Edges,
    Grid,
    Axes,
    Live,
    Wrap,
    Create,
    SaveAs,
    Commands,
}
use Action::*;
type Entry = (Action, &'static str, &'static str);
const COMMANDS: &[Entry] = &[
    (Preview, "Preview", "F5"),
    (Render, "Render at full quality", "F6"),
    (Stop, "Stop", "Shift+F5"),
    (Export, "Export", "F7"),
    (FormatAs("stl"), "Export STL", ""),
    (FormatAs("3mf"), "Export 3MF", ""),
    (FormatAs("step"), "Export STEP", ""),
    (FormatAs("obj"), "Export OBJ", ""),
    (FormatAs("off"), "Export OFF", ""),
    (FormatAs("amf"), "Export AMF", ""),
    (FormatAs("svg"), "Export SVG", ""),
    (FormatAs("dxf"), "Export DXF", ""),
    (FormatAs("csg"), "Export CSG", ""),
    (Picture, "Export a picture of the view", ""),
    (Check, "Check for printing", ""),
    (Queue, "Add to print queue", ""),
    (Save, "Save", "Ctrl+S"),
    (Format, "Format", "Shift+Alt+F"),
    (Find, "Find and replace", "Ctrl+F"),
    (GoToLine, "Go to line", "Ctrl+Alt+G"),
    (FoldAll(true), "Fold all", "Ctrl+Alt+["),
    (FoldAll(false), "Unfold all", "Ctrl+Alt+]"),
    (Rename, "Rename the name at the cursor", "F2"),
    (References, "Find where the name at the cursor is used", "Shift+F12"),
    (Definition, "Go to definition", "F12"),
    (New, "New file", ""),
    (Projects, "Open or create a project", "Ctrl+O"),
    (Open, "Open SCAD file…", "Ctrl+Shift+O"),
    (Folder, "Open a folder", ""),
    (Archive, "Save the project as ZIP", ""),
    (Examples, "Examples", ""),
    (Reference, "Language reference", "F1"),
    (Libraries, "Libraries", ""),
    (Assistant, "Connect an AI assistant", ""),
    (Share, "Share a link", ""),
    (Settings, "Settings", "Ctrl+,"),
    (Fit, "Show the whole model", "Ctrl+0"),
    (Sidebar, "Show or hide the files", "Ctrl+B"),
    (Console, "Show or hide the console", "Ctrl+J"),
    (Parameters, "Show or hide the parameters", ""),
    (Projection, "Switch perspective on or off", ""),
    (Wireframe, "Switch wireframe on or off", ""),
    (Edges, "Show or hide edges", ""),
    (Grid, "Show or hide the grid", ""),
    (Axes, "Show or hide the axes", ""),
    (Live, "Switch running while typing on or off", ""),
    (Wrap, "Switch wrapping of long lines on or off", ""),
    (Create, "New project", ""),
    (SaveAs, "Save as…", ""),
];

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    selected: Option<Action>,
    focused: bool,
}
impl Workbench {
    pub fn fold_all(&mut self, closed: bool) {
        self.workspace.current_mut().editor.set_fold(None, closed);
    }
    pub fn show_commands(&mut self) {
        self.palette = Some(Palette::default());
    }
    pub(super) fn modal_open(&self) -> bool {
        self.palette.is_some()
            || self.assistant.open
            || self.share.is_some()
            || self.projects.open
            || self.projects.busy()
            || self.prefs.open
            || self.examples.open
            || self.libraries.open
            || self.workspace.modal_open()
    }
    pub(super) fn available(&self, action: Action) -> bool {
        match action {
            Preview | Render | Export => self.workspace.runnable(),
            Stop => self.controls.running,
            FormatAs(ext) => self.workspace.runnable() && self.formats().contains(&ext),
            Picture => self.ready() || self.controls.playing,
            Check => self.can_check_print(),
            Queue => self.can_queue(),
            FoldAll(_) | Format | Rename | References | Definition => self.workspace.edits_source(),
            Assistant => self.assistant.program.is_some(),
            Share => self.workspace.can_share(),
            _ => true,
        }
    }
    fn matching(&self, query: &str) -> Vec<Entry> {
        let query = query.to_lowercase();
        COMMANDS
            .iter()
            .copied()
            .filter(|&(action, title, _)| {
                let title = title.to_lowercase();
                query.split_whitespace().all(|word| title.contains(word)) && self.available(action)
            })
            .collect()
    }
    pub(super) fn command_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.palette.take() else { return };
        let mut close = false;
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::unique("scad-command-palette")).show(ctx, |ui| {
            icons::theme(ui);
            ui.set_width((ctx.content_rect().width() - 48.).clamp(240., 480.));
            ui.horizontal(|ui| {
                ui.heading("All commands");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = Icon::X.tool(ui, "Close").clicked();
                });
            });
            let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            let up = key(Key::ArrowUp);
            let down = key(Key::ArrowDown);
            let enter = key(Key::Enter);
            let search = ui.add(
                egui::TextEdit::singleline(&mut state.query).hint_text("Search commands").desired_width(f32::INFINITY),
            );
            if !state.focused {
                search.request_focus();
                state.focused = true;
            }
            let found = self.matching(&state.query);
            if search.changed() || state.selected.is_none() {
                state.selected = found.first().map(|row| row.0);
            }
            // A render can finish while the user is choosing a command.
            // Never redirect Enter to the row that replaced the selected one.
            if up || down {
                let index = found
                    .iter()
                    .position(|row| Some(row.0) == state.selected)
                    .map_or(0, |i| if up { i.saturating_sub(1) } else { (i + 1).min(found.len() - 1) });
                state.selected = found.get(index).map(|row| row.0);
            }
            if enter {
                chosen = state.selected.filter(|a| found.iter().any(|row| row.0 == *a));
            }
            let height = (ctx.content_rect().height() - 190.).clamp(90., 348.);
            egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                if found.is_empty() {
                    ui.weak("No matching commands");
                }
                for (action, title, shortcut) in found {
                    let selected = Some(action) == state.selected;
                    let button = egui::Button::new(title)
                        .shortcut_text(shortcut)
                        .selected(selected)
                        .frame_when_inactive(selected);
                    let row = ui.push_id(action, |ui| ui.add_sized([ui.available_width(), 25.], button)).inner;
                    if row.clicked() {
                        chosen = Some(action);
                    }
                    if selected && (up || down || search.changed()) {
                        row.scroll_to_me(None);
                    }
                }
            });
        });
        if let Some(action) = chosen {
            // Dispatch after the modal relinquishes keyboard focus.
            self.pending_command = Some(action);
            ctx.request_repaint();
        } else if !close && !modal.should_close() {
            self.palette = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_and_multiword_matching() {
        let mut wb = Workbench::with_starter(Default::default(), "cube(1);".into());
        assert_eq!(wb.matching("  WHOle   model ")[0].0, Fit);
        assert!(wb.matching("export picture").is_empty());
        assert!(wb.available(Stop));
        wb.stop();
        assert!(!wb.available(Stop));
        assert!(wb.available(Check));
        wb.workspace.current_mut().path = Some("notes.md".into());
        assert!(!wb.available(Rename));
        assert!(!wb.available(FormatAs("step")));
        assert!(wb.available(Projects));
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn keyboard_opens_filters_selects_and_dispatches_once() {
        let config = egui_wgpu::WgpuConfiguration::default();
        let instance = pollster::block_on(config.wgpu_setup.new_instance());
        let gpu = pollster::block_on(RenderState::create(&config, &instance, None, Default::default())).unwrap();
        let ctx = egui::Context::default();
        let mut wb = Workbench::new(ctx.clone());
        let key =
            |key, modifiers| egui::Event::Key { key, modifiers, pressed: true, physical_key: None, repeat: false };
        let frame = |wb: &mut Workbench, events| {
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                wb.toolbar(
                    ui,
                    &gpu,
                    &shell::Host {
                        navigation: None,
                        thumbnail: None,
                        mark: egui::TextureId::default(),
                        apps: &[shell::SCAD],
                        utilities: &[],
                        version: "test",
                    },
                );
                wb.command_dialog(ui.ctx());
            })
            .textures_delta
            .clear();
        };
        let open = || key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        let enter = || key(Key::Enter, Modifiers::NONE);
        frame(&mut wb, vec![open()]);
        frame(&mut wb, vec![]);
        assert!(wb.modal_open());
        wb.palette.as_mut().unwrap().selected = Some(Stop);
        wb.stop();
        frame(&mut wb, vec![enter()]);
        assert!(wb.palette.is_some() && wb.pending_command.is_none());
        let before = wb.controls.console;
        frame(&mut wb, vec![key(Key::J, Modifiers::COMMAND), egui::Event::Text("hide the".into())]);
        assert_eq!(wb.controls.console, before);
        frame(&mut wb, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        frame(&mut wb, vec![enter()]);
        frame(&mut wb, vec![]);
        frame(&mut wb, vec![]);
        assert!(!wb.modal_open());
        assert_ne!(wb.controls.console, before);
        frame(&mut wb, vec![open()]);
        frame(&mut wb, vec![]);
        frame(&mut wb, vec![egui::Event::Text("settings".into())]);
        frame(&mut wb, vec![enter()]);
        frame(&mut wb, vec![]);
        assert!(wb.prefs.open && wb.palette.is_none());
    }
}
