//! Configure the desktop stdio server for the open folder. Copying setup text never starts it.
use super::*;

#[derive(Default)]
pub(in crate::native) struct Setup {
    pub open: bool,
    pub program: Option<PathBuf>,
    copied: Option<usize>,
}

fn quote(value: &str) -> String {
    // Use literal strings in PowerShell and POSIX shells.
    let escape = if cfg!(windows) { "''" } else { "'\\''" };
    format!("'{}'", value.replace('\'', escape))
}

fn variants(program: &Path, project: &Path) -> Result<[String; 3], String> {
    let program = program.to_str().ok_or("The program path must be valid Unicode.")?;
    let project = project.to_str().ok_or("The project path must be valid Unicode.")?;
    if [program, project].iter().any(|s| s.chars().any(char::is_control)) {
        return Err("Choose a path without control characters.".into());
    }
    if cfg!(windows) && [program, project].iter().any(|s| s.contains(['‘', '’', '‚', '‛'])) {
        return Err("For PowerShell, choose a path without curly apostrophes.".into());
    }
    let args = format!("mcp add makerworkbox-desktop-scad -- {} mcp {}", quote(program), quote(project));
    let json = serde_json::json!({"mcpServers":{"makerworkbox-desktop-scad":{
        "command":program, "args":["mcp",project]
    }}});
    Ok([format!("claude {args}"), format!("codex {args}"), json.to_string()])
}

impl Workbench {
    /// Opt in only when the host implements the monitored mcp <folder> entry point.
    pub fn set_assistant_program(&mut self, program: PathBuf) {
        self.assistant.program = Some(program);
    }
    pub fn show_assistant(&mut self) {
        self.assistant.open = self.assistant.program.is_some();
        self.assistant.copied = None;
    }
    pub(in crate::native) fn assistant_dialog(&mut self, ctx: &egui::Context) {
        let mut projects = false;
        let state = &mut self.assistant;
        if !state.open {
            return;
        }
        let id = egui::Id::unique("scad-assistant");
        let area = egui::Modal::default_area(id).fade_in(false);
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            icons::theme(ui);
            ui.set_width((ctx.content_rect().width() - 68.).clamp(320., 565.));
            ui.horizontal(|ui| {
                ui.heading("Connect an AI assistant");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {state.open=false;}
                });
            });
            ui.separator();
            let Some(project) = self.workspace.project.as_ref() else {
                ui.label("Save the file in a project folder or open an existing project first.");
                if ui.button("Open or create a project").clicked() {
                    state.open=false;
                    projects=true;
                }
                return;
            };
            let Some(program) = &state.program else {return;};
            let root=project.root();
            egui::ScrollArea::vertical().max_height(ctx.content_rect().height()-145.).show(ui,|ui|{
                ui.strong("Project folder");
                ui.add(egui::Label::new(egui::RichText::new(root.display().to_string()).monospace()).wrap());
                ui.label("The assistant can read, edit, run and export saved files in this folder and its subfolders. Models can use installed libraries. Your assistant may send data to its provider.");
                if self.workspace.dirty() {
                    ui.colored_label(ui.visuals().warn_fg_color,"Save your changes first. The assistant can’t see unsaved edits.");
                }
                ui.add_space(4.);
                ui.label(if cfg!(windows) {"Run one command in PowerShell or use the JSON configuration."}else{"Run one command in a terminal or use the JSON configuration."});
                match variants(program,root) {
                    Ok(items)=>{
                        for (i,(label,text)) in ["Claude Code","Codex","Other programs"].into_iter().zip(items).enumerate() {
                            ui.separator();
                            ui.horizontal(|ui|{
                                ui.add_sized([105.,25.],egui::Label::new(egui::RichText::new(label).strong()));
                                let preview=egui::Label::new(egui::RichText::new(&text).monospace()).selectable(false).truncate();
                                ui.add_sized([ui.available_width()-70.,25.],preview).on_hover_text(&text);
                                let copy=ui.button(if state.copied==Some(i){"Copied"}else{"Copy"});
                                copy.widget_info(||egui::WidgetInfo::labeled(egui::Role::Button,true,format!("Copy {label}")));
                                if copy.clicked(){ctx.copy_text(text);state.copied=Some(i);}
                            });
                        }
                    }
                    Err(e)=>{ui.colored_label(ui.visuals().error_fg_color,e);}
                }
                ui.separator();
                ui.label("Use Disconnect in the assistant window to end the session. Remove the client configuration to prevent reconnection.");
            });
        });
        if modal.should_close() {
            state.open = false;
        }
        if projects {
            self.show_projects();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_each_variant_only_after_a_click() {
        use egui_kittest::{Harness, kittest::Queryable};
        let dir = tempfile::tempdir().unwrap();
        let mut bench = Workbench::new(Default::default());
        assert!(!bench.available(commands::Action::Assistant));
        let program = PathBuf::from("Desktop/makerworkbox");
        let expected = variants(&program, dir.path()).unwrap();
        bench.set_assistant_program(program);
        bench.open_folder(dir.path(), None).unwrap();
        bench.show_assistant();
        let mut h = Harness::new_ui_state(
            |ui, (bench, copied): &mut (Workbench, Vec<String>)| {
                bench.assistant_dialog(ui.ctx());
                ui.ctx().output(|o| {
                    for cmd in &o.commands {
                        if let egui::OutputCommand::CopyText(text) = cmd {
                            copied.push(text.clone());
                        }
                    }
                });
            },
            (bench, Vec::new()),
        );
        h.run();
        assert!(h.state().1.is_empty());
        for label in ["Copy Claude Code", "Copy Codex", "Copy Other programs"] {
            h.get_by_label(label).click();
            h.run();
        }
        assert_eq!(h.state().1, expected);
    }
    #[test]
    fn shell_and_json_preserve_literal_paths() {
        if cfg!(windows) {
            assert!(variants(Path::new("app"), Path::new("Jeff’s projects")).is_err());
        }
        let app = Path::new("Tools & CAD/desktop");
        let folder = Path::new("Projects/Jeff's $part (日本)");
        let [claude, codex, json] = variants(app, folder).unwrap();
        assert!(claude.starts_with("claude mcp add makerworkbox-desktop-scad -- 'Tools & CAD/desktop' mcp "));
        assert!(codex.ends_with(if cfg!(windows) {
            "'Projects/Jeff''s $part (日本)'"
        } else {
            "'Projects/Jeff'\\''s $part (日本)'"
        }));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let server = &value["mcpServers"]["makerworkbox-desktop-scad"];
        assert_eq!(server["command"], app.to_str().unwrap());
        assert_eq!(server["args"], serde_json::json!(["mcp", folder]));
        assert!(variants(app, Path::new("folder\nnext")).is_err());
    }
}
