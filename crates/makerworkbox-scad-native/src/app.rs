//! Standalone native SCAD host. No suite project or printer queue is required.
use eframe::egui;
use std::path::PathBuf;
use workbox_scad_ui::{Workbench, shell};

struct Editor {
    editor: Workbench,
    capture: Option<PathBuf>,
}
impl eframe::App for Editor {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        workbox_scad_ui::shell::close_request(ctx, || self.editor.can_close());
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.editor.show(ui, frame.wgpu_render_state().expect("wgpu renderer"));
        if self.editor.ready()
            && let Some(path) = self.capture.take()
        {
            let ctx = ui.ctx().clone();
            ui.ctx().request_screenshot(move |shot| {
                let bytes: Vec<_> = shot.pixels.iter().flat_map(|p| p.to_array()).collect();
                let mut file = std::io::BufWriter::new(std::fs::File::create_new(path.join("scad.png")).unwrap());
                use image::ImageEncoder;
                image::codecs::png::PngEncoder::new(&mut file)
                    .write_image(&bytes, shot.width() as _, shot.height() as _, image::ExtendedColorType::Rgba8)
                    .unwrap();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
    }
}
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut project = None;
    let mut capture = None;
    if let Some(arg) = args.next() {
        if arg == "--smoke" {
            capture = Some(PathBuf::from(args.next().ok_or("Choose a new capture folder.")?));
        } else {
            project = Some(PathBuf::from(arg).canonicalize()?);
        }
    }
    if args.next().is_some() {
        return Err("Open one project folder or SCAD file.".into());
    }
    if let Some(dir) = &capture {
        std::fs::create_dir(dir)?;
    }
    let icon = image::load_from_memory(include_bytes!("../../../desktop/icons/128x128.png"))?.to_rgba8();
    let options = eframe::NativeOptions {
        depth_buffer: 32,
        multisampling: 4,
        renderer: eframe::Renderer::Wgpu,
        viewport: shell::viewport(egui::ViewportBuilder::default())
            .with_icon(egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() })
            .with_inner_size([1280., 900.])
            .with_min_inner_size([780., 560.]),
        ..Default::default()
    };
    eframe::run_native(
        "Maker Workbox SCAD Native",
        options,
        Box::new(move |cc| {
            if let Some(gpu) = &cc.wgpu_render_state {
                workbox_cad_ui::register_msaa4(gpu);
            }
            workbox_cad_ui::theme::install(&cc.egui_ctx);
            shell::fonts(&cc.egui_ctx);
            let mut editor = Workbench::new(cc.egui_ctx.clone());
            if capture.is_none() {
                editor.restore_standalone_preferences(&cc.egui_ctx);
            } else {
                cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
            }
            if let Some(path) = project {
                if path.is_dir() {
                    editor.open_folder(&path, None)?;
                } else {
                    editor.open_folder(path.parent().ok_or("Missing project folder.")?, Some(&path))?;
                }
            }
            Ok(Box::new(Editor { editor, capture }))
        }),
    )?;
    Ok(())
}
