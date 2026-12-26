//! Shared editor controls for Maker Workbox.
pub mod theme;
use egui::{Key, TextEdit, Ui};
use std::ops::RangeInclusive;

/// Keep one draft per property. Only the caller changes the project and its history.
#[derive(Default)]
pub struct DimensionField {
    text: String,
    original: Option<f64>,
    error: Option<String>,
}

impl DimensionField {
    /// Returns a new value in millimeters on Enter or focus loss. Escape discards the draft.
    /// Use a stable, unique label within the current egui ID scope.
    pub fn show(&mut self, ui: &mut Ui, label: &str, current: f64, limits: RangeInclusive<f64>) -> Option<f64> {
        if self.original.is_none() {
            self.text = current.to_string();
        }
        let response = ui
            .horizontal(|ui| {
                let caption = ui.label(label);
                let response =
                    ui.add(TextEdit::singleline(&mut self.text).id_salt(label).desired_width(84.0).char_limit(32));
                ui.label("mm");
                response.labelled_by(caption.id)
            })
            .inner;
        if response.gained_focus() || response.changed() {
            self.original.get_or_insert(current);
            self.error = None;
        }
        let mut change = None;

        if response.lost_focus() {
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            change = self.finish(current, limits, cancelled);
        }
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        change
    }

    fn finish(&mut self, current: f64, limits: RangeInclusive<f64>, cancelled: bool) -> Option<f64> {
        let original = self.original.take()?;
        if cancelled || self.text == original.to_string() {
            return None;
        }
        if current != original {
            self.error = Some("The value changed during editing. Enter your change again.".into());
            return None;
        }
        match self.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() && limits.contains(&value) => (value != current).then_some(value),
            _ => {
                self.error = Some(format!("Enter a value from {} to {} mm.", limits.start(), limits.end()));
                None
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn validates_before_commit() {
        for text in ["NaN", "inf", "0", "101", "1 mm", ""] {
            let mut field = DimensionField { text: text.into(), original: Some(2.0), error: None };
            assert_eq!(field.finish(2.0, 1.0..=100.0, false), None);
            assert!(field.error.is_some());
        }
    }

    #[test]
    fn commits_once_and_respects_cancel_and_external_edits() {
        let mut h = Harness::new_ui_state(
            |ui, (field, value, count)| {
                if let Some(next) = field.show(ui, "Width", *value, 1.0..=100.0) {
                    *value = next;
                    *count += 1;
                }
            },
            (DimensionField::default(), 2.0, 0),
        );
        for (key, external, expected) in [(Key::Escape, false, 2.0), (Key::Enter, true, 5.0), (Key::Enter, false, 12.5)]
        {
            h.get_by_label("Width").click();
            h.run();
            h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
            h.run();
            h.get_by_label("Width").type_text("12.5");
            h.run();
            if external {
                h.state_mut().1 = 5.0;
            }
            h.key_press(key);
            h.run();
            assert_eq!(h.state().1, expected);
        }
        assert_eq!(h.state().2, 1);
    }
    #[test]
    fn fast_edit_and_enter_in_one_frame() {
        let mut h = Harness::new_ui_state(
            |ui, (field, value)| {
                if let Some(next) = field.show(ui, "Width", *value, 1.0..=100.0) {
                    *value = next;
                }
            },
            (DimensionField::default(), 2.0),
        );
        h.get_by_label("Width").click();
        h.run();
        h.input_mut().events.extend([
            egui::Event::Text("3".into()),
            egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        ]);
        h.step();
        h.run();
        assert_eq!(h.state().1, 23.0);
        assert!(h.state().0.original.is_none());
    }

    #[test]
    fn blur_commits_and_untouched_drafts_follow_external_changes() {
        let mut h = Harness::new_ui_state(
            |ui, (field, value)| {
                if let Some(next) = field.show(ui, "Width", *value, 1.0..=100.0) {
                    *value = next;
                }
                let _ = ui.button("Next");
            },
            (DimensionField::default(), 2.0),
        );
        h.get_by_label("Width").click();
        h.run();
        h.state_mut().1 = 4.0;
        h.key_press(Key::Tab);
        h.run();
        assert_eq!(h.state().0.text, "4");
        assert!(h.state().0.error.is_none());
        for (text, tab) in [("7", true), ("9", false)] {
            h.get_by_label("Width").click();
            h.run();
            h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
            h.run();
            h.get_by_label("Width").type_text(text);
            h.run();
            if tab {
                h.key_press(Key::Tab);
            } else {
                h.get_by_label("Next").click();
            }
            h.run();
            assert_eq!(h.state().1.to_string(), text);
        }
    }
}
