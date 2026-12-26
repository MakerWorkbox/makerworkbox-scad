//! Native smoke host. Run with --capture to save a frame and exit.
use eframe::egui;
use scad_engine::{Engine, Job, MemoryFiles};
use workbox_cad_ui::{DimensionField, SolidView};

struct Example {
    engine: Engine,
    view: SolidView,
    width: f64,
    field: DimensionField,
    capture: bool,
}

impl Example {
    fn rebuild(&mut self, gpu: &egui_wgpu::RenderState) {
        let mut files = MemoryFiles::default();
        files.insert(
            "fixture.scad",
            format!(
                "difference() {{ cube([{},60,24]); translate([3,3,3]) cube([{},54,24]); }}",
                self.width,
                self.width - 6.
            )
            .into_bytes(),
        );
        let result = self.engine.render(&Job {
            path: "fixture.scad",
            files: &files,
            overrides: &[],
            options: Default::default(),
            cancelled: &|| false,
        });
        assert!(!result.has_errors());
        self.view.replace(gpu, result.rendered.geometry.unwrap()).unwrap();
    }
}

impl eframe::App for Example {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        egui::Panel::left("properties").show(ui, |ui| {
            ui.heading("Open tray");
            ui.separator();
            if let Some(width) = self.field.show(ui, "Width", self.width, 10.0..=180.0) {
                self.width = width;
                self.rebuild(frame.wgpu_render_state().unwrap());
            }
            ui.label("Depth 60 mm");
            ui.label("Height 24 mm");
            ui.label("Wall 3 mm");
        });
        egui::CentralPanel::default().show(ui, |ui| self.view.show(ui));
        if std::mem::take(&mut self.capture) {
            let ctx = ui.ctx().clone();
            ui.ctx().request_screenshot(move |image| {
                let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                let file = std::fs::File::create_new(format!("solid-preview-{}.png", std::process::id())).unwrap();
                let mut png = png::Encoder::new(file, image.width() as u32, image.height() as u32);
                png.set_color(png::ColorType::Rgba);
                png.write_header().unwrap().write_image_data(&rgba).unwrap();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        depth_buffer: 32,
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([900., 560.]),
        ..Default::default()
    };
    eframe::run_native(
        "SCAD solid preview",
        options,
        Box::new(|cc| {
            let mut app = Example {
                engine: Engine::default(),
                view: SolidView::default(),
                width: 84.,
                field: DimensionField::default(),
                capture: std::env::args().any(|s| s == "--capture"),
            };
            app.rebuild(cc.wgpu_render_state.as_ref().unwrap());
            Ok(Box::new(app))
        }),
    )
}
