//! Run the shared editor outside the suite.
use eframe::egui;
use workbox_scad_ui::Workbench;
struct Editor(Workbench);

impl eframe::App for Editor {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        workbox_scad_ui::shell::close_request(ctx, || self.0.can_close());
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.show(ui, frame.wgpu_render_state().expect("wgpu renderer"));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        depth_buffer: 32,
        renderer: eframe::Renderer::Wgpu,
        viewport: workbox_scad_ui::shell::viewport(egui::ViewportBuilder::default())
            .with_inner_size([1190., 770.])
            .with_min_inner_size([760., 460.]),
        ..Default::default()
    };
    eframe::run_native(
        "Maker Workbox SCAD • Rust preview",
        options,
        Box::new(|cc| {
            workbox_cad_ui::theme::install(&cc.egui_ctx);
            Ok(Box::new(Editor(Workbench::new(cc.egui_ctx.clone()))))
        }),
    )
}
