use super::{Tab, Ui, egui};
pub(crate) mod navigation {
    pub fn queued(ctx: &eframe::egui::Context) {
        crate::shell::navigate(ctx, crate::Tab::Queue);
    }
}

pub fn switch(ctx: &egui::Context) -> Option<Tab> {
    ctx.data_mut(|d| {
        d.remove_temp::<Option<Tab>>(egui::Id::unique("destination"))
            .flatten()
    })
}

pub fn tools(ui: &mut Ui, _mark: egui::TextureId, _tab: Tab, actions: impl FnOnce(&mut Ui)) {
    egui::Panel::top("workbench-tools").show(ui, |ui| ui.horizontal_wrapped(actions));
}
