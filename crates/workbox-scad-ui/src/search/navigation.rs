use super::*;

fn word(text: &str, offset: usize) -> Range<usize> {
    let separator = |c: char| !(c == '_' || c.is_alphanumeric());
    let start = text[..offset].char_indices().rev().find(|(_, c)| separator(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[offset..].find(separator).map_or(text.len(), |i| offset + i);
    start..end
}
fn line_number(text: &str, offset: usize) -> usize {
    text[..offset].bytes().filter(|c| *c == b'\n').count() + 1
}
fn destination(text: &str, offset: usize, value: &str) -> Option<usize> {
    let input = value.trim();
    let percent = input.ends_with('%');
    let spec = input.strip_suffix('%').unwrap_or(input);
    let (line, col) = spec.split_once(':').unwrap_or((spec, "0"));
    let col = col.parse::<usize>().ok()?;
    let here = line_number(text, offset) as f64;
    let total = line_number(text, text.len());
    let target = if line.is_empty() {
        here
    } else {
        let delta = line.parse::<i64>().ok()? as f64;
        let origin = if line.starts_with(['+', '-']) { here } else { 0. };
        origin + if percent { delta * total as f64 / 100. } else { delta }
    };
    let n = (target.round() as usize).clamp(1, total);
    let start = if n == 1 { 0 } else { text.match_indices('\n').nth(n - 2)?.0 + 1 };
    let row = text[start..].split('\n').next()?.trim_end_matches('\r');
    Some(start + row.char_indices().nth(col).map_or(row.len(), |(i, _)| i))
}
impl SourceEditor {
    pub(super) fn goto(&mut self, ui: &mut Ui, id: egui::Id, open: bool) {
        let field = id.with("goto");
        if open {
            self.search.linked = None;
            self.search.goto = Some(line_number(&self.source, self.byte_offset()).to_string());
        }
        let Some(value) = self.search.goto.as_mut() else { return };
        let mut go = ui.memory(|m| m.has_focus(field)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
        ui.horizontal_wrapped(|ui| {
            ui.label("Go to line");
            let input = ui
                .add(TextEdit::singleline(value).id(field).desired_width(90.))
                .on_hover_text("Line, line:column, relative offset (+4 or -2), or percentage (50%)");
            if open {
                input.request_focus();
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), field).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(value.len()))));
                state.store(ui.ctx(), field);
            }
            go |= ui.button("Go").clicked();
            close |= ui.button("×").clicked();
        });
        if go {
            let value = self.search.goto.as_deref().unwrap();
            if let Some(pos) = destination(&self.source, self.byte_offset(), value) {
                self.select_bytes(pos..pos);
                close = true;
            } else {
                ui.colored_label(ui.visuals().error_fg_color, "Enter a line number, offset, or percentage.");
                ui.memory_mut(|m| m.request_focus(field));
            }
        }
        if close {
            self.search.goto = None;
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    pub(super) fn add_occurrence(&mut self, selection: Range<usize>) {
        if selection.is_empty() {
            self.search.linked = None;
            self.select_bytes(word(&self.source, selection.start));
            return;
        }
        let text = &self.source[selection.clone()];
        let by_word = word(&self.source, selection.start) == selection;
        let mut ranges = self
            .search
            .linked
            .take()
            .filter(|l| {
                l.inserted.is_empty()
                    && l.text == self.source
                    && l.ranges.contains(&selection)
                    && l.ranges.iter().all(|r| &self.source[r.clone()] == text)
            })
            .map_or_else(|| vec![selection.clone()], |l| l.ranges);
        self.find = true;
        self.search.pattern =
            Pattern { query: text.replace('\\', "\\\\").replace('\n', "\\n"), case: true, word: by_word, regex: false };
        self.search.refresh(&self.source);
        let hits = &self.search.hits;
        let split = hits.partition_point(|r| r.start < selection.end);
        let next = hits[split..]
            .iter()
            .chain(&hits[..split])
            .find(|r| {
                let i = ranges.partition_point(|old| old.end <= r.start);
                ranges.get(i).is_none_or(|old| old.start >= r.end)
            })
            .cloned();
        if let Some(next) = next {
            ranges.insert(ranges.partition_point(|r| r.start < next.start), next.clone());
            self.select_bytes(next);
        }
        if ranges.len() > 1 {
            self.search.linked = Some(Linked { text: self.source.clone(), ranges, inserted: String::new() });
        }
    }
}

#[test]
fn jump_supports_relative_percent_columns_and_unicode() {
    let t = "a\n部品\nthird\n";
    assert_eq!(destination(t, 0, "2:1"), Some(5));
    assert_eq!(destination(t, 0, "50%"), Some(2));
    assert_eq!(destination(t, 2, "+1:99"), Some(t.len() - 1));
    assert_eq!(destination(t, 2, "-10"), Some(0));
    assert_eq!(destination(t, 0, "3x"), None);
}
