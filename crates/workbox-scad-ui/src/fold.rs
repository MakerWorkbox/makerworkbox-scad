//! Per-document SCAD folds. Keep all editor and language offsets in the original source.
use super::*;
use egui::text::LayoutJob;
use std::collections::HashSet;

struct Block {
    bytes: Range<usize>,
    chars: Range<usize>,
    line: usize,
    last: usize,
    closed: bool,
}
#[derive(Default)]
pub(super) struct Folds {
    source: String,
    blocks: Vec<Block>,
    // Outer collapsed blocks and the original line numbers of the remaining rows.
    hidden: Vec<usize>,
    lines: Vec<usize>,
}
impl Folds {
    pub fn refresh(&mut self, source: &str) {
        if self.source == source {
            return;
        }
        let mut preserved = HashSet::new();
        if !self.hidden.is_empty() {
            // Keep folds before and after a changed span. Reveal the edited block.
            let prefix = self.source.bytes().zip(source.bytes()).take_while(|(a, b)| a == b).count();
            let tail = self.source.bytes().rev().zip(source.bytes().rev()).take_while(|(a, b)| a == b).count();
            for block in self.blocks.iter().filter(|b| b.closed) {
                let r = &block.bytes;
                if r.end <= prefix {
                    preserved.insert(r.clone());
                } else if r.start >= self.source.len() - tail {
                    let shift = |p| source.len() - (self.source.len() - p);
                    preserved.insert(shift(r.start)..shift(r.end));
                }
            }
        }
        self.source = source.to_owned();
        let mut starts = vec![(0, 0)];
        for (i, (byte, c)) in source.char_indices().enumerate() {
            if c == '\n' {
                starts.push((byte + 1, i + 1));
            }
        }
        let locate = |byte: usize| {
            let line = starts.partition_point(|(b, _)| *b <= byte) - 1;
            let (start, count) = starts[line];
            (line, count + source[start..byte].chars().count())
        };
        self.blocks.clear();
        for f in scad_language::folds(source) {
            if !source.is_char_boundary(f.from) || !source.is_char_boundary(f.to) || f.to <= f.from {
                continue;
            }
            let (line, start) = locate(f.from);
            if self.blocks.last().is_some_and(|b| b.line == line) {
                continue;
            }
            let (last, end) = locate(f.to);
            let bytes = f.from..f.to;
            self.blocks.push(Block { closed: preserved.contains(&bytes), bytes, chars: start..end, line, last });
        }
        self.rebuild();
    }
    fn rebuild(&mut self) {
        self.hidden.clear();
        self.lines.clear();
        let mut next = 0;
        for (i, b) in self.blocks.iter().enumerate() {
            // A closing brace and the next opening brace can share a line.
            if b.closed
                && b.line + 1 >= next
                && self.hidden.last().is_none_or(|&last| self.blocks[last].bytes.end <= b.bytes.start)
            {
                self.hidden.push(i);
                self.lines.extend(next..=b.line);
                next = b.last + 1;
            }
        }
        if next != 0 {
            self.lines.extend(next..=self.source.bytes().filter(|&b| b == b'\n').count());
        }
    }
    pub fn line(&self, row: usize) -> usize {
        self.lines.get(row).copied().unwrap_or(row)
    }
    pub fn marker(&self, line: usize) -> Option<bool> {
        self.blocks.binary_search_by_key(&line, |b| b.line).ok().map(|i| self.blocks[i].closed)
    }
    pub fn reveal(&mut self, selection: Range<usize>) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let mut changed = false;
        for b in &mut self.blocks {
            if b.closed && selection.start < b.chars.end && b.chars.start < selection.end {
                b.closed = false;
                changed = true;
            }
        }
        if changed {
            self.rebuild();
        }
        changed
    }
    pub fn project(&self, job: &mut LayoutJob) {
        if self.hidden.is_empty() || job.text != self.source {
            return;
        }
        // TextEdit positions, clipboard operations, undo and assist use character indices.
        // One ellipsis and invisible continuation glyphs retain those indices even for UTF-8.
        let text = std::mem::take(&mut job.text);
        let mut hidden = self.hidden.iter().map(|i| &self.blocks[*i]).peekable();
        let mut at = 0;
        for section in std::mem::take(&mut job.sections) {
            let end: usize = section.byte_range.end.into();
            while at < end {
                if let Some(b) = hidden.peek()
                    && b.bytes.start == at
                {
                    let mut mask = String::from("…");
                    mask.extend(std::iter::repeat_n('\u{200b}', b.chars.len() - 1));
                    let mut style = section.format.clone();
                    style.background = style.color.gamma_multiply(0.14);
                    job.append(&mask, 0., style);
                    at = b.bytes.end;
                    hidden.next();
                } else {
                    let to = hidden.peek().map_or(end, |b| end.min(b.bytes.start));
                    job.append(&text[at..to], 0., section.format.clone());
                    at = to;
                }
            }
        }
    }
}
impl SourceEditor {
    pub(super) fn set_fold(&mut self, line: Option<usize>, closed: bool) {
        self.folds.refresh(&self.source);
        let mut through = None;
        for b in &mut self.folds.blocks {
            if line.is_some_and(|n| n != b.line) {
                continue;
            }
            if closed && through.is_some_and(|last| last > b.line) {
                continue;
            }
            b.closed = closed;
            if closed {
                through = Some(b.last);
            }
        }
        self.folds.rebuild();
        if closed
            && let Some(b) = self
                .folds
                .hidden
                .iter()
                .map(|i| &self.folds.blocks[*i])
                .find(|b| b.chars.start < self.cursor && self.cursor < b.chars.end)
        {
            self.selection = Some(b.chars.start..b.chars.start);
        }
    }
    pub(super) fn fold_keys(&mut self, ui: &Ui, id: egui::Id) {
        let one = if cfg!(target_os = "macos") {
            Modifiers::MAC_CMD | Modifiers::ALT
        } else {
            Modifiers::CTRL | Modifiers::SHIFT
        };
        for (mods, all) in [(Modifiers::CTRL | Modifiers::ALT, true), (one, false)] {
            for (key, closed) in [(Key::OpenBracket, true), (Key::CloseBracket, false)] {
                if ui.input_mut(|i| i.consume_key(mods, key)) {
                    let line = self.source[..self.byte_offset()].bytes().filter(|&c| c == b'\n').count();
                    let line = if closed {
                        line
                    } else {
                        self.folds
                            .hidden
                            .iter()
                            .map(|&i| &self.folds.blocks[i])
                            .find(|b| b.chars.start <= self.cursor && self.cursor <= b.chars.end)
                            .map_or(line, |b| b.line)
                    };
                    self.set_fold((!all).then_some(line), closed);
                    ui.ctx().request_repaint();
                    return;
                }
            }
        }
        if self.folds.hidden.is_empty() {
            return;
        }
        let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), id) else {
            return;
        };
        let Some(range) = state.cursor.char_range() else {
            return;
        };
        let pos: usize = range.primary.index.into();
        for &idx in &self.folds.hidden {
            let b = &self.folds.blocks[idx];
            let (arrow, delete, target) = if pos == b.chars.start {
                (Key::ArrowRight, Key::Delete, b.chars.end)
            } else if pos == b.chars.end {
                (Key::ArrowLeft, Key::Backspace, b.chars.start)
            } else {
                continue;
            };
            let event = ui.input_mut(|input| {
                let (index, key, mods) = input.events.iter().enumerate().find_map(|(i, event)| {
                    if let egui::Event::Key { pressed: true, key, modifiers, .. } = event {
                        Some((i, *key, *modifiers))
                    } else {
                        None
                    }
                })?;
                let shift = mods == Modifiers::SHIFT;
                if !((key == arrow && (shift || (range.is_empty() && mods == Modifiers::NONE)))
                    || (key == delete && range.is_empty() && mods == Modifiers::NONE))
                {
                    return None;
                }
                input.events.remove(index);
                Some((key, shift))
            });
            if let Some((key, shift)) = event {
                if key == arrow {
                    let cursor = CCursor::new(target);
                    let next =
                        if shift { CCursorRange::two(range.secondary, cursor) } else { CCursorRange::one(cursor) };
                    state.cursor.set_char_range(Some(next));
                    state.store(ui.ctx(), id);
                } else {
                    self.set_fold(Some(b.line), false);
                }
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, OutputCommand};
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }
    const SOURCE: &str = "// Ø12\nmodule demo() {\n  union() {\n    cube(12);\n  }\n}\ndemo();";
    fn editor() -> SourceEditor {
        let mut e = SourceEditor::default();
        e.load(SOURCE.into());
        e.select_bytes(10..10);
        e
    }
    fn frame(ctx: &egui::Context, e: &mut SourceEditor, events: Vec<Event>) -> (String, Vec<OutputCommand>) {
        let mut text = String::new();
        let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            e.show_with(ui, 13., false, true, |o| text = o.galley.text().to_owned());
        });
        out.textures_delta.clear();
        (text, out.platform_output.commands)
    }
    #[test]
    fn cursor_copy_edits_and_undo_use_real_source() {
        let mut e = editor();
        let ctx = egui::Context::default();
        frame(&ctx, &mut e, vec![]);
        let (text, _) = frame(&ctx, &mut e, vec![key(Key::OpenBracket, Modifiers::CTRL | Modifiers::ALT)]);
        assert!(text.contains('…'));
        assert_eq!(text.chars().count(), SOURCE.chars().count());
        assert_eq!(text.lines().count(), 3);
        assert_eq!(e.folds.line(2), 6);
        let (text, commands) = frame(&ctx, &mut e, vec![key(Key::A, Modifiers::COMMAND), Event::Copy]);
        assert!(commands.iter().any(|c| matches!(c,OutputCommand::CopyText(t) if t==SOURCE)));
        assert!(text.contains('…'));
        let pos = SOURCE.rfind("demo").unwrap();
        e.select_bytes(pos..pos);
        frame(&ctx, &mut e, vec![]);
        frame(&ctx, &mut e, vec![Event::Text("// ".into())]);
        assert_eq!(e.source(), SOURCE.replace("\ndemo();", "\n// demo();"));
        assert_eq!(e.folds.marker(1), Some(true));
        frame(&ctx, &mut e, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(e.source(), SOURCE);
        frame(&ctx, &mut e, vec![key(Key::CloseBracket, Modifiers::CTRL | Modifiers::ALT)]);
        assert_eq!(e.folds.marker(1), Some(false));
    }
    #[test]
    fn hidden_target_is_revealed_and_delete_at_boundary_is_safe() {
        let mut e = editor();
        let ctx = egui::Context::default();
        frame(&ctx, &mut e, vec![]);
        let start = SOURCE.find('{').unwrap() + 1;
        e.select_bytes(start..start);
        frame(&ctx, &mut e, vec![]);
        e.set_fold(None, true);
        frame(&ctx, &mut e, vec![key(Key::ArrowRight, Modifiers::NONE)]);
        assert_eq!(e.byte_offset(), SOURCE.rfind('}').unwrap());
        frame(&ctx, &mut e, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(e.source(), SOURCE);
        assert_eq!(e.folds.marker(1), Some(false));
        e.set_fold(None, true);
        e.request_find(Some("cube"));
        frame(&ctx, &mut e, vec![]);
        frame(&ctx, &mut e, vec![key(Key::F3, Modifiers::NONE)]);
        assert_eq!(e.folds.marker(1), Some(false));
    }
    #[test]
    fn nested_folds_move_with_unicode_edits_and_reload_clears_them() {
        let mut e = editor();
        e.set_fold(Some(2), true);
        e.set_fold(Some(1), true);
        e.source.insert_str(0, "// π\n");
        e.folds.refresh(&e.source);
        assert_eq!(e.folds.marker(2), Some(true));
        e.set_fold(Some(2), false);
        assert_eq!(e.folds.marker(3), Some(true));
        e.load("/* hello\nworld */\nv=[\n  1,2\n];\n// REGION a\ncube();\n// ENDREGION".into());
        e.folds.refresh(&e.source);
        assert!(e.folds.hidden.is_empty());
        e.set_fold(None, true);
        assert_eq!(e.folds.hidden.len(), 3);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gutter_clicks_fold_and_restore_lines() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::new_ui_state(
            |ui, e: &mut SourceEditor| {
                e.show(ui);
            },
            editor(),
        );
        h.run();
        h.get_by_label("Fold line 2").click();
        h.run();
        assert_eq!(h.state().folds.marker(1), Some(true));
        h.get_by_label("Unfold line 2").click();
        h.run();
        assert_eq!(h.state().folds.marker(1), Some(false));
        assert_eq!(h.state().source(), SOURCE);
    }

    #[test]
    fn shift_arrows_select_the_whole_collapsed_range() {
        let mut e = editor();
        let ctx = egui::Context::default();
        let start = SOURCE.find('{').unwrap() + 1;
        let end = SOURCE.rfind('}').unwrap();
        e.select_bytes(start..start);
        frame(&ctx, &mut e, vec![]);
        e.set_fold(None, true);
        let (_, commands) = frame(&ctx, &mut e, vec![key(Key::ArrowRight, Modifiers::SHIFT), Event::Copy]);
        assert!(commands.iter().any(|c| matches!(c,OutputCommand::CopyText(t) if *t==SOURCE[start..end])));
    }
    #[test]
    fn unfold_from_closing_edge() {
        let mut e = editor();
        let ctx = egui::Context::default();
        let start = SOURCE.find('{').unwrap() + 1;
        e.select_bytes(start..start);
        frame(&ctx, &mut e, vec![]);
        let mods = if cfg!(target_os = "macos") {
            Modifiers::MAC_CMD | Modifiers::ALT
        } else {
            Modifiers::CTRL | Modifiers::SHIFT
        };
        frame(&ctx, &mut e, vec![key(Key::OpenBracket, mods)]);
        frame(&ctx, &mut e, vec![key(Key::ArrowRight, Modifiers::NONE)]);
        frame(&ctx, &mut e, vec![key(Key::CloseBracket, mods)]);
        assert_eq!(e.folds.marker(1), Some(false));
    }
    #[test]
    fn fold_all_includes_else_on_a_shared_line() {
        let mut e = editor();
        e.load("if (x) {\n cube();\n} else {\n sphere();\n}\necho(1);".into());
        e.set_fold(None, true);
        assert_eq!(e.folds.hidden.len(), 2);
        assert_eq!(e.folds.line(1), 5);
        let ctx = egui::Context::default();
        let (text, _) = frame(&ctx, &mut e, vec![]);
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains("sphere"));
    }
}
