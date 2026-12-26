//! Document-local search. All match offsets stay in UTF-8 bytes until handed to egui.
use super::*;
mod navigation;
use regex::{Regex, RegexBuilder};

#[derive(Default, Clone, PartialEq)]
struct Pattern {
    query: String,
    case: bool,
    regex: bool,
    word: bool,
}

#[derive(Default)]
pub(super) struct Search {
    pattern: Pattern,
    replacement: String,
    cached: Option<(Pattern, String)>,
    compiled: Option<Regex>,
    hits: Vec<Range<usize>>,
    error: Option<String>,
    linked: Option<Linked>,
    goto: Option<String>,
    pub(super) request_jump: bool,
    request_find: Option<Option<String>>,
    pub(super) keep_focus: bool,
}
struct Linked {
    text: String,
    ranges: Vec<Range<usize>>,
    inserted: String,
}

fn unquote(s: &str) -> String {
    let mut chars = s.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('n' | 't' | 'r' | '\\')) {
            out.push(match chars.next().unwrap() {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                _ => '\\',
            });
        } else {
            out.push(c);
        }
    }
    out
}

const LIMIT: usize = 32 * 1024 * 1024;
const LARGE: &str = "The replacement is too large. Try a smaller selection.";
fn expand(out: &mut String, mut template: &str, caps: &regex::Captures<'_>) -> Result<(), String> {
    while let Some((before, rest)) = template.split_once('$') {
        out.push_str(before);
        template = rest;
        if let Some(s) = rest.strip_prefix('$') {
            out.push('$');
            template = s;
        } else if let Some(s) = rest.strip_prefix('&') {
            out.push_str(&caps[0]);
            template = s;
        } else {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).take(10).count();
            let group = (1..=digits).rev().find_map(|n| {
                let i = rest[..n].parse::<usize>().ok()?;
                (i > 0 && i < caps.len()).then_some((i, n))
            });
            if let Some((i, n)) = group {
                if let Some(value) = caps.get(i) {
                    out.push_str(value.as_str());
                }
                template = &rest[n..];
            } else {
                out.push('$');
            }
        }
        if out.len() > LIMIT {
            return Err(LARGE.into());
        }
    }
    out.push_str(template);
    Ok(())
}

impl Search {
    fn refresh(&mut self, source: &str) {
        if self.cached.as_ref().is_some_and(|(p, s)| p == &self.pattern && s == source) {
            return;
        }
        self.hits.clear();
        self.error = None;
        self.compiled = None;
        self.cached = None;
        if self.pattern.query.is_empty() {
            return;
        }
        self.cached = Some((self.pattern.clone(), source.to_owned()));
        let pattern =
            if self.pattern.regex { self.pattern.query.clone() } else { regex::escape(&unquote(&self.pattern.query)) };
        let pattern = if self.pattern.word { format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}") } else { pattern };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!self.pattern.case)
            .multi_line(true)
            .size_limit(2 * 1024 * 1024)
            .build();
        let Ok(regex) = regex else {
            self.error = Some("Invalid or overly complex regular expression.".into());
            return;
        };
        for hit in regex.find_iter(source) {
            if self.hits.len() == 100_000 {
                self.error = Some("More than 100,000 matches. Narrow the search.".into());
                self.hits.clear();
                return;
            }
            self.hits.push(hit.range());
        }
        self.compiled = Some(regex);
    }
    fn index(&self, selection: &Range<usize>) -> Option<usize> {
        self.hits.binary_search_by_key(&selection.start, |r| r.start).ok().filter(|i| self.hits[*i] == *selection)
    }
    fn navigate(&self, selection: &Range<usize>, back: bool) -> Option<Range<usize>> {
        let n = self.hits.len();
        if n == 0 {
            return None;
        }
        let i = if back {
            (self.hits.partition_point(|r| r.start < selection.start) + n - 1) % n
        } else if let Some(i) = self.index(selection) {
            (i + 1) % n
        } else {
            self.hits.partition_point(|r| r.start < selection.end) % n
        };
        Some(self.hits[i].clone())
    }
    fn replace(&self, source: &str, only: Option<usize>) -> Result<(String, usize), String> {
        let template = unquote(&self.replacement);
        let mut out = String::new();
        let mut last = 0;
        let mut end = 0;
        for (i, r) in self.hits.iter().enumerate() {
            if only.is_some_and(|j| j != i) {
                continue;
            }
            out.push_str(&source[last..r.start]);
            if self.pattern.regex {
                let caps = self
                    .compiled
                    .as_ref()
                    .and_then(|re| re.captures_at(source, r.start))
                    .ok_or("The match changed.")?;
                expand(&mut out, &template, &caps)?;
            } else {
                out.push_str(&template);
            }
            end = out.len();
            if end > LIMIT {
                return Err(LARGE.into());
            }
            last = r.end;
        }
        out.push_str(&source[last..]);
        if out.len() > LIMIT {
            return Err(LARGE.into());
        }
        Ok((out, end))
    }
    pub(super) fn marks(&self, source: &str) -> &[Range<usize>] {
        if let Some(linked) = &self.linked
            && linked.text == source
        {
            return &linked.ranges;
        }
        if self.cached.as_ref().is_some_and(|(_, s)| s == source) { &self.hits } else { &[] }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Next,
    Previous,
    Replace,
    ReplaceAll,
    All,
}

impl SourceEditor {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn request_find(&mut self, text: Option<&str>) {
        self.search.request_find = Some(text.map(str::to_owned));
        self.search.goto = None;
    }
    pub(super) fn current_range(&self, ui: &Ui, id: egui::Id) -> Range<usize> {
        let Some(range) = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|s| s.cursor.char_range()) else {
            let i = self.byte_offset();
            return i..i;
        };
        let r = range.as_sorted_char_range();
        let offset = |index: usize| self.source.char_indices().nth(index).map_or(self.source.len(), |(i, _)| i);
        offset(r.start.into())..offset(r.end.into())
    }
    fn search_action(&mut self, selection: Range<usize>, action: Action) -> bool {
        self.search.refresh(&self.source);
        if self.search.hits.is_empty() {
            return false;
        }
        self.search.linked = None;
        let index = self.search.index(&selection);
        match action {
            Action::All => {
                let ranges = self.search.hits.clone();
                self.select_bytes(ranges[0].clone());
                self.search.linked = Some(Linked { text: self.source.clone(), ranges, inserted: String::new() });
            }
            Action::ReplaceAll | Action::Replace if matches!(action, Action::ReplaceAll) || index.is_some() => {
                let only = index.filter(|_| matches!(action, Action::Replace));
                match self.search.replace(&self.source, only) {
                    Ok((new, end)) => {
                        let changed = self.source != new;
                        if changed {
                            self.before_edit.push(std::mem::replace(&mut self.source, new));
                        }
                        self.search.refresh(&self.source);
                        let next = only.and_then(|_| self.search.navigate(&(end..end), false)).unwrap_or(end..end);
                        self.select_bytes(next);
                        return changed;
                    }
                    Err(msg) => self.search.error = Some(msg),
                }
            }
            _ => {
                if let Some(r) = self.search.navigate(&selection, matches!(action, Action::Previous)) {
                    self.select_bytes(r);
                }
            }
        }
        false
    }
    pub(super) fn linked_input(&mut self, ui: &Ui, id: egui::Id) -> bool {
        let Some(mut linked) = self.search.linked.take() else { return false };
        if !self.find
            || !ui.memory(|m| m.has_focus(id))
            || self.source != linked.text
            || self.selection.is_some()
            || ui.input(|i| {
                i.pointer.any_pressed()
                 || i.events.iter().any(|e| matches!(e,egui::Event::Key{key:Key::A|Key::Z|Key::Y|Key::F|Key::G,modifiers,pressed:true,..} if modifiers.command))
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key {
                                pressed: true,
                                key: Key::Escape
                                    | Key::ArrowLeft
                                    | Key::ArrowRight
                                    | Key::ArrowUp
                                    | Key::ArrowDown
                                    | Key::Home
                                    | Key::End
                                    | Key::Tab
                                    | Key::PageUp
                                    | Key::PageDown,
                                ..
                            }
                        )
                    })
            })
        {
            return false;
        }
        let mut edit = false;
        let mut copy = false;
        ui.input_mut(|i| {
            i.events.retain(|e| {
                match e {
                    egui::Event::Text(t) | egui::Event::Paste(t) => linked.inserted.push_str(t),
                    egui::Event::Key { key: Key::Backspace, pressed: true, .. } => {
                        linked.inserted.pop();
                    }
                    egui::Event::Key { key: Key::Delete, pressed: true, .. } => {}
                    egui::Event::Key { key: Key::Enter, pressed: true, .. } => linked.inserted.push('\n'),
                    egui::Event::Cut => {
                        copy = true;
                        linked.inserted.clear();
                    }
                    egui::Event::Copy => {
                        copy = true;
                        return false;
                    }
                    _ => return true,
                }
                edit = true;
                false
            })
        });
        if copy {
            ui.ctx().copy_text(linked.ranges.iter().map(|r| &linked.text[r.clone()]).collect::<Vec<_>>().join("\n"));
        }
        if !edit {
            self.search.linked = Some(linked);
            return false;
        }
        let unchanged = self.source.len() - linked.ranges.iter().map(Range::len).sum::<usize>();
        if linked.inserted.len().saturating_mul(linked.ranges.len()).saturating_add(unchanged) > LIMIT {
            self.message = LARGE.into();
            return false;
        }
        let mut out = String::new();
        let mut last = 0;
        let mut next = vec![];
        for r in &linked.ranges {
            out.push_str(&self.source[last..r.start]);
            let start = out.len();
            out.push_str(&linked.inserted);
            next.push(start..out.len());
            last = r.end;
        }
        out.push_str(&self.source[last..]);
        let pos = next[0].end;
        self.select_after_linked(out, pos, &mut linked, next);
        self.search.linked = Some(linked);
        true
    }
    fn select_after_linked(&mut self, out: String, pos: usize, linked: &mut Linked, ranges: Vec<Range<usize>>) {
        self.before_edit.push(std::mem::replace(&mut self.source, out));
        self.select_bytes(pos..pos);
        linked.text.clone_from(&self.source);
        linked.ranges = ranges;
    }
    pub(super) fn search_panel(&mut self, ui: &mut Ui, id: egui::Id, focus: bool) -> bool {
        let q = id.with("find");
        let r = id.with("replace");
        self.search.keep_focus = false;
        let active = ui.memory(|m| m.has_focus(id) || m.has_focus(q) || m.has_focus(r));
        let ctx = ui.ctx().clone();
        let key = |mods, key| active && ctx.input_mut(|i| i.consume_key(mods, key));
        let jump = std::mem::take(&mut self.search.request_jump) || key(Modifiers::COMMAND | Modifiers::ALT, Key::G);
        if jump || self.search.goto.is_some() {
            self.goto(ui, id, jump);
            return false;
        }
        if ui.memory(|m| m.has_focus(id)) && key(Modifiers::COMMAND, Key::D) {
            self.add_occurrence(self.current_range(ui, id));
            return false;
        }
        let mut action = None;
        if key(Modifiers::SHIFT, Key::F3) || key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G) {
            action = Some(Action::Previous);
        } else if key(Modifiers::NONE, Key::F3) || key(Modifiers::COMMAND, Key::G) {
            action = Some(Action::Next);
        }
        let all = key(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
        let request = self.search.request_find.take();
        let focus = focus || request.is_some() || key(Modifiers::COMMAND, Key::F);
        if !self.find && !focus && !all && action.is_none() {
            return false;
        }
        let selection = self.current_range(ui, id);
        if all {
            if selection.is_empty() {
                return false;
            }
            self.search.pattern = Pattern { case: true, ..Default::default() };
            action = Some(Action::All);
        }
        if focus || all || action.is_some() && !self.find {
            self.find = true;
            if !selection.is_empty() && (all || self.source[selection.clone()].chars().count() <= 100) {
                let text = &self.source[selection.clone()];
                self.search.pattern.query = if self.search.pattern.regex {
                    regex::escape(text)
                } else {
                    text.replace('\\', "\\\\").replace('\n', "\\n")
                };
            }
        }
        if let Some(Some(text)) = request {
            self.search.pattern =
                Pattern { query: text.replace('\\', "\\\\").replace('\n', "\\n"), ..Default::default() };
        }
        if let Some(linked) = &self.search.linked {
            ui.small(format!("Editing {} matches · Esc to stop", linked.ranges.len()));
        }
        let mut close = (active || ui.memory(|m| m.focused().is_none())) && ui.input(|i| i.key_pressed(Key::Escape));
        let editing = ui.memory(|m| m.has_focus(q) || m.has_focus(r));
        if editing {
            if key(Modifiers::SHIFT, Key::Enter) {
                action = Some(Action::Previous);
            } else if key(Modifiers::NONE, Key::Enter) {
                action = Some(if ui.memory(|m| m.has_focus(r)) { Action::Replace } else { Action::Next });
            }
        }
        let width = (ui.available_width() - 194.).max(84.);
        ui.horizontal_wrapped(|ui| {
            let query = ui
                .add(TextEdit::singleline(&mut self.search.pattern.query).id(q).desired_width(width).hint_text("Find"));
            if focus {
                query.request_focus();
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), q).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(self.search.pattern.query.chars().count()),
                )));
                state.store(ui.ctx(), q);
            }
            if ui.button("Next").on_hover_text("F3 or Ctrl+G").clicked() {
                action = Some(Action::Next);
            }
            if ui.button("Previous").on_hover_text("Shift+F3 or Ctrl+Shift+G").clicked() {
                action = Some(Action::Previous);
            }
            if ui.button("All").on_hover_text("Select all matches and edit them together").clicked() {
                action = Some(Action::All);
            }
            close |= ui.button("×").on_hover_text("Close search (Esc)").clicked();
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.search.pattern.case, "Match case");
            ui.checkbox(&mut self.search.pattern.regex, "Regexp")
                .on_hover_text("Rust regular expressions. Replace groups with $1, $2 or $&.");
            ui.checkbox(&mut self.search.pattern.word, "By word");
        });
        self.search.refresh(&self.source);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search.replacement).id(r).desired_width(width).hint_text("Replace with"),
            );
            ui.add_enabled_ui(!self.search.hits.is_empty(), |ui| {
                if ui.button("Replace").clicked() {
                    action = Some(Action::Replace);
                }
                if ui.button("Replace all").clicked() {
                    action = Some(Action::ReplaceAll);
                }
            });
            let n = self.search.hits.len();
            if !self.search.pattern.query.is_empty() && self.search.error.is_none() {
                ui.small(
                    self.search.index(&selection).map_or_else(|| format!("{n} found"), |i| format!("{}/{n}", i + 1)),
                );
            }
        });
        if let Some(msg) = &self.search.error {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        }
        if close {
            self.find = false;
            self.search.linked = None;
            ui.memory_mut(|m| m.request_focus(id));
            return false;
        }
        self.search.keep_focus = editing && !matches!(action, None | Some(Action::All));
        action.is_some_and(|a| self.search_action(selection, a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;
    #[test]
    fn unicode_case_words_and_wrapping() {
        let mut editor = SourceEditor::default();
        editor.load("// 直径\nCube cube_1 cube".into());
        editor.search.pattern.query = "直径".into();
        editor.search_action(0..0, Action::Next);
        assert_eq!(editor.selection, Some(3..5));
        let s = &mut editor.search;
        s.pattern.query = "cube".into();
        s.pattern.word = true;
        s.refresh(&editor.source);
        assert_eq!(s.hits, vec![10..14, 22..26]);
        assert_eq!(s.navigate(&(10..14), true), Some(22..26));
        assert_eq!(s.navigate(&(22..26), false), Some(10..14));
        s.pattern.case = true;
        s.refresh(&editor.source);
        assert_eq!(s.hits, vec![22..26]);
    }
    #[test]
    fn capture_replacement_and_invalid_expressions_are_atomic() {
        let mut e = SourceEditor::default();
        e.load("x1 x2 x3".into());
        e.search.pattern.query = r"x(\d)".into();
        e.search.pattern.regex = true;
        e.search.replacement = r"[$1 $$ $&]\n".into();
        assert!(!e.search_action(0..0, Action::Replace));
        assert_eq!(e.selection, Some(0..2));
        assert!(e.search_action(0..2, Action::Replace));
        assert_eq!(e.source(), "[1 $ x1]\n x2 x3");
        assert_eq!(e.selection, Some(10..12));
        e.search.pattern.query = "([".into();
        assert!(!e.search_action(0..0, Action::ReplaceAll));
        assert!(e.search.error.is_some());
        assert_eq!(e.source(), "[1 $ x1]\n x2 x3");
        e.search.pattern.query = r"x(\d)".into();
        e.search.replacement = "gear_$1".into();
        assert!(e.search_action(0..0, Action::ReplaceAll));
        assert_eq!(e.source(), "[1 $ gear_1]\n gear_2 gear_3");
        assert_eq!(e.before_edit.len(), 2);
    }
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, modifiers, physical_key: None, pressed: true, repeat: false }
    }
    fn frame(e: &mut SourceEditor, ctx: &egui::Context, events: Vec<Event>) -> Range<usize> {
        let mut range = 0..0;
        ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            let id = ui.make_persistent_id(("scad-source", e.document));
            e.show(ui);
            range = e.current_range(ui, id);
        })
        .textures_delta
        .clear();
        range
    }
    #[test]
    fn ctrl_d_matches_words_and_ctrl_a_exits_group() {
        let mut e = SourceEditor::default();
        let ctx = egui::Context::default();
        e.load("cube(1); cube_2; cube(2);".into());
        e.select_bytes(1..1);
        frame(&mut e, &ctx, vec![]);
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::D, Modifiers::COMMAND)]), 0..4);
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::D, Modifiers::COMMAND)]), 17..21);
        assert_eq!(e.search.linked.as_ref().unwrap().ranges.len(), 2);
        frame(&mut e, &ctx, vec![key(Key::A, Modifiers::COMMAND)]);
        frame(&mut e, &ctx, vec![Event::Text("sphere(5);".into())]);
        assert_eq!(e.source(), "sphere(5);");
    }
    #[test]
    fn regex_word_alternatives() {
        let mut search = Search {
            pattern: Pattern { query: "foo|foobar".into(), word: true, regex: true, case: true },
            ..Default::default()
        };
        search.refresh("foobar foo foobar_1");
        assert_eq!(search.hits, vec![0..6, 7..10]);
    }
    #[test]
    fn linked_size_counts_replaced_bytes_once() {
        let mut e = SourceEditor::default();
        let ctx = egui::Context::default();
        let text = "a".repeat(1024);
        e.load(text.repeat(20 * 1024));
        e.find = true;
        e.search.pattern.query = text;
        e.search_action(0..0, Action::All);
        e.selection = None;
        ctx.run_ui(egui::RawInput { events: vec![Event::Paste("b".repeat(768))], ..Default::default() }, |ui| {
            let id = ui.make_persistent_id("test");
            ui.memory_mut(|m| m.request_focus(id));
            e.linked_input(ui, id);
        })
        .textures_delta
        .clear();
        assert_eq!(e.source.len(), 15 * 1024 * 1024);
    }
    #[test]
    fn jump_shortcut_selects_line_column() {
        let ctx = egui::Context::default();
        let mut e = SourceEditor::default();
        e.load("a\n部品\nthird".into());
        e.select_bytes(0..0);
        frame(&mut e, &ctx, vec![]);
        frame(&mut e, &ctx, vec![key(Key::G, Modifiers::COMMAND | Modifiers::ALT)]);
        frame(&mut e, &ctx, vec![Event::Text("2:1".into())]);
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::Enter, Modifiers::NONE)]), 5..5);
        assert!(e.search.goto.is_none());
        assert_eq!(e.source(), "a\n部品\nthird");
    }
    #[test]
    fn shortcuts_use_selection_and_undo_all_occurrences() {
        let mut e = SourceEditor::default();
        let ctx = egui::Context::default();
        e.load("cube(1); cube(2);".into());
        e.select_bytes(0..4);
        frame(&mut e, &ctx, vec![]);
        frame(&mut e, &ctx, vec![key(Key::F, Modifiers::COMMAND)]);
        assert_eq!(e.search.pattern.query, "cube");
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::Enter, Modifiers::NONE)]), 9..13);
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::Enter, Modifiers::SHIFT)]), 0..4);
        assert_eq!(frame(&mut e, &ctx, vec![key(Key::F3, Modifiers::SHIFT)]), 9..13);
        frame(&mut e, &ctx, vec![key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT)]);
        frame(&mut e, &ctx, vec![Event::Text("sphere".into())]);
        assert_eq!(e.source(), "sphere(1); sphere(2);");
        frame(&mut e, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!e.find);
        frame(&mut e, &ctx, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(e.source(), "cube(1); cube(2);");
    }
}
