#[cfg(test)]
mod render;
use crate::{Desktop, Tab, shell};
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Rect, Stroke, Ui, vec2};
use std::io::Cursor;

struct Card {
    title: &'static str,
    blurb: &'static str,
    color: u32,
    art: &'static [u8],
}
const CARDS: [Card; 9] = [
    Card {
        title: "Planner",
        blurb: "Arrange bins to fit a drawer or case.",
        color: 0xeee9fa,
        art: include_bytes!("home/planner.webp"),
    },
    Card {
        title: "Baseplates",
        blurb: "Size and split Gridfinity baseplates for your drawers.",
        color: 0xe5f2ec,
        art: include_bytes!("home/plates.webp"),
    },
    Card {
        title: "Gridfinity bins",
        blurb: "Add dividers and snap-in label holders.",
        color: 0xe1f1f3,
        art: include_bytes!("home/bins.webp"),
    },
    Card {
        title: "HF bins",
        blurb: "Fit Harbor Freight Storehouse organizers 93928 and 93927.",
        color: 0xf5efce,
        art: include_bytes!("home/hf.webp"),
    },
    Card {
        title: "Cases",
        blurb: "Design a rugged Gridfinity case with a solid or clear lid.",
        color: 0xe5f2ec,
        art: include_bytes!("home/case.webp"),
    },
    Card {
        title: "SBC cases",
        blurb: "Build a board enclosure with extra layers and port openings.",
        color: 0xe2f1fb,
        art: include_bytes!("home/sbc.webp"),
    },
    Card {
        title: "Labels",
        blurb: "Make snap labels for bins and slide-in nameplates for cases.",
        color: 0xf8edd9,
        art: include_bytes!("home/labels.webp"),
    },
    Card {
        title: "Cut optimizer",
        blurb: "Plan linear and panel cuts and print both lists together.",
        color: 0xe7eef7,
        art: include_bytes!("home/cuts.webp"),
    },
    Card {
        title: "SCAD Editor",
        blurb: "Write OpenSCAD code or customize a template with a live 3D preview.",
        color: 0x1c3042,
        art: include_bytes!("home/bracket.webp"),
    },
];

fn decode(data: &[u8]) -> Option<ColorImage> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(data)).ok()?;
    let (w, h) = decoder.dimensions();
    let mut pixels = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    let size = [w as usize, h as usize];
    Some(if decoder.has_alpha() {
        ColorImage::from_rgba_unmultiplied(size, &pixels)
    } else {
        ColorImage::from_rgb(size, &pixels)
    })
}
fn texture(ui: &Ui, card: &Card) -> egui::TextureHandle {
    let id = egui::Id::unique(("workbox-art", card.title));
    if let Some(t) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let handle = ui.ctx().load_texture(
        card.title,
        decode(card.art).expect("embedded launcher artwork"),
        egui::TextureOptions::LINEAR,
    );
    ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}
pub(crate) fn model_art(ui: &Ui, title: &str, rect: Rect) {
    if let Some(card) = CARDS.iter().find(|card| card.title == title) {
        paint_art(ui, card, rect);
    }
}
pub(crate) fn workspace_art(ui: &Ui, name: &str, rect: Rect) -> bool {
    let title = match name {
        "Bins" => "Gridfinity bins",
        "SCAD models" => "SCAD Editor",
        "SCAD Editor" => return false,
        name => name,
    };
    let Some(card) = CARDS.iter().find(|c| c.title == title) else {
        return false;
    };
    paint_art(ui, card, rect);
    true
}
fn heading(ui: &Ui, size: f32) -> FontId {
    if !ui.fonts(|f| {
        f.families()
            .contains(&egui::FontFamily::Name("Workbox heading".into()))
    }) {
        return FontId::proportional(size);
    }
    FontId::new(size, egui::FontFamily::Name("Workbox heading".into()))
}
fn paint_art(ui: &Ui, card: &Card, art: Rect) {
    let p = ui.painter();
    let [_, red, g, b] = card.color.to_be_bytes();
    p.rect_filled(art, 8., Color32::from_rgb(red, g, b));
    let t = texture(ui, card);
    let fit = art;
    let size = t.size_vec2();
    let img = Rect::from_center_size(
        fit.center(),
        size * (fit.width() / size.x).min(fit.height() / size.y),
    );
    p.image(
        t.id(),
        img,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
}
pub(crate) fn tile(ui: &Ui, title: &str, r: Rect, highlight: bool) -> egui::Response {
    let card = CARDS
        .iter()
        .find(|c| c.title == title)
        .expect("built-in card artwork");
    let pad = 12.;
    let res = ui
        .interact(r, ui.make_persistent_id(card.title), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    res.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, res.enabled(), card.title));
    let p = ui.painter();
    let dark = ui.visuals().dark_mode;
    let active = highlight || res.hovered() || res.has_focus();
    let border = if active {
        workbox_cad_ui::theme::accent(ui)
    } else if dark {
        Color32::from_rgb(69, 81, 86)
    } else {
        Color32::from_gray(196)
    };
    let fill = if dark {
        Color32::from_rgb(37, 43, 47)
    } else {
        Color32::WHITE
    };
    p.rect(
        r,
        14.,
        fill,
        Stroke::new(if active { 2. } else { 1. }, border),
        egui::StrokeKind::Inside,
    );
    let inner = r.shrink(pad);
    let mut art = inner;
    art.max.y -= if pad >= 17. { 94. } else { 78. };
    paint_art(ui, card, art);
    let fg = ui.visuals().strong_text_color();
    let title = art.left_bottom() + vec2(0., if pad >= 17. { 15. } else { 7. });
    p.text(title, Align2::LEFT_TOP, card.title, heading(ui, 20.), fg);
    p.arrow(
        egui::pos2(inner.right() - 15., title.y + 12.),
        vec2(13., 0.),
        Stroke::new(1.4, fg),
    );
    let muted = if dark {
        Color32::from_rgb(193, 208, 205)
    } else {
        Color32::from_gray(71)
    };
    let desc = p.layout(
        card.blurb.into(),
        FontId::proportional(if inner.width() < 270. { 13. } else { 15. }),
        muted,
        inner.width(),
    );
    p.galley(title + vec2(0., 29.), desc, muted);
    res
}
impl Desktop {
    pub fn home_ui(&mut self, ui: &mut Ui) {
        self.project_bar(ui);
        shell::tools(ui, self.mark.id(), Tab::Home, |ui| {
            ui.strong("Model library");
            if ui.button("Open project…").clicked() {
                self.files.pending = Some(crate::Action::Open);
            }
            self.recent_menu(ui);
            shell::output_tools(ui, |ui| self.printer_button(ui));
        });
        self.printer_dialog(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            let w = (ui.available_width() - 40.).clamp(260., 1020.);
            ui.add_space(16.);
            ui.horizontal_top(|ui| {
                ui.add_space(
                    ((ui.available_width() - w) / 2. - ui.spacing().item_spacing.x).max(0.),
                );
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("SCAD projects").font(heading(ui, 30.)));
                        ui.add_space(14.);
                        if ui.button("New SCAD file").clicked() {
                            match self.editor.new_source() {
                                Ok(()) => shell::navigate(ui.ctx(), Tab::Scad),
                                Err(e) => self.error = Some(e),
                            }
                        }
                        if ui.button("Open SCAD file…").clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .add_filter("OpenSCAD", &["scad"])
                                .pick_file()
                        {
                            self.error = self.open_editor_file(&path).err();
                            ui.ctx().request_repaint();
                        }
                        if ui.button("Folders and ZIPs…").clicked() {
                            self.editor.show_projects();
                            shell::navigate(ui.ctx(), Tab::Scad);
                        }
                    });
                    ui.add_space(12.);
                    self.model_library(ui, false);
                });
            });
        });
    }
}
#[test]
fn all_card_art_decodes() {
    for card in &CARDS {
        assert!(decode(card.art).is_some(), "{}", card.title);
    }
}
