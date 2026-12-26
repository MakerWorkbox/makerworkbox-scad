//! SCAD editing commands run after completion and before the text widget.
use super::*;
use egui::Event;
use scad_engine::syntax::{
    FileId,
    lexer::{Lexed, Token, lex},
};

#[derive(Default)]
pub(super) struct Typing {
    // Distances from opposite ends survive edits inside nested pairs.
    step: String,
    pairs: Vec<(usize, usize, char)>,
    pub(super) typed: bool,
}

#[derive(Clone, Copy)]
enum Command {
    Indent,
    Outdent,
    Comment,
    Newline,
    Backspace,
    Delimiter(char),
}

fn command(event: &Event) -> Option<Command> {
    match event {
        Event::Key { key: Key::Slash, modifiers, pressed: true, .. } if modifiers.command && !modifiers.alt => {
            Some(Command::Comment)
        }
        Event::Key { key, modifiers, pressed: true, .. }
            if !modifiers.command && !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd =>
        {
            match key {
                Key::Tab => Some(if modifiers.shift { Command::Outdent } else { Command::Indent }),
                Key::Enter => Some(Command::Newline),
                Key::Backspace => Some(Command::Backspace),
                _ => None,
            }
        }
        Event::Text(s) if s.len() == 1 && "(){}[]\"".contains(s.as_str()) => {
            Some(Command::Delimiter(s.as_bytes()[0] as char))
        }
        _ => None,
    }
}
fn indent(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
}
fn unit(source: &str) -> &str {
    source
        .lines()
        .find_map(|line| {
            let prefix = indent(line);
            (prefix.len() < line.len() && (prefix == "\t" || (2..=8).contains(&prefix.len()) && !prefix.contains('\t')))
                .then_some(prefix)
        })
        .unwrap_or("    ")
}
fn unindent(line: &str, step: &str) -> usize {
    if line.starts_with('\t') {
        1
    } else {
        line.bytes().take(if step == "\t" { 4 } else { step.len() }).take_while(|&c| c == b' ').count()
    }
}
fn line_start(s: &str, at: usize) -> usize {
    s[..at].rfind('\n').map_or(0, |i| i + 1)
}
fn lines(
    s: &str,
    step: &str,
    pairs: &mut [(usize, usize, char)],
    range: Range<usize>,
    cmd: Command,
) -> (String, Range<usize>) {
    let start = line_start(s, range.start);
    let end = if !range.is_empty() && s[..range.end].ends_with('\n') {
        range.end - 1
    } else {
        s[range.end..].find('\n').map_or(s.len(), |i| range.end + i)
    };
    let block = &s[start..end];
    let multiline = block.contains('\n');
    let nonempty = block.split('\n').filter(|line| !line.trim().is_empty());
    let comment =
        nonempty.clone().any(|line| !line.trim_start_matches([' ', '\t']).starts_with("//")) || block.trim().is_empty();
    let common = nonempty.map(|line| indent(line).len()).min().unwrap_or(block.len());
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..start]);
    let mut mapped = range.clone();
    let mut mapped_pairs = pairs.to_vec();
    let mut origin = start;
    for (i, line) in block.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (at, remove, insert) = match cmd {
            Command::Indent => (0, 0, step),
            Command::Outdent => (0, unindent(line, step), ""),
            _ if line.trim().is_empty() && multiline => (0, 0, ""),
            _ if comment => (common.min(indent(line).len()), 0, "// "),
            _ => (indent(line).len(), if line.trim_start().starts_with("// ") { 3 } else { 2 }, ""),
        };
        let map = |p: usize| {
            out.len()
                + if p < origin + at { p - origin } else { at + insert.len() + p.saturating_sub(origin + at + remove) }
        };
        if (origin..=origin + line.len()).contains(&range.start) {
            mapped.start = map(range.start);
        }
        if (origin..=origin + line.len()).contains(&range.end) {
            mapped.end = map(range.end);
        }
        for (&(left, right, _), new) in pairs.iter().zip(&mut mapped_pairs) {
            if (origin..=origin + line.len()).contains(&left) {
                new.0 = map(left);
            }
            let close = s.len() - right;
            if (origin..=origin + line.len()).contains(&close) {
                new.1 = map(close);
            }
        }
        out.push_str(&line[..at]);
        out.push_str(insert);
        out.push_str(&line[at + remove..]);
        origin += line.len() + 1;
    }
    if range.end > end {
        mapped.end = out.len() + 1;
    }
    out.push_str(&s[end..]);
    for ((left, right, _), mapped) in pairs.iter_mut().zip(mapped_pairs) {
        if (start..=end).contains(left) {
            *left = mapped.0;
        }
        if (start..=end).contains(&(s.len() - *right)) {
            *right = out.len() - mapped.1;
        }
    }
    (out, mapped)
}
pub(super) fn closer(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '{' => Some('}'),
        '[' => Some(']'),
        '"' => Some('"'),
        _ => None,
    }
}
/// Only real punctuation participates, so delimiters inside strings and comments are ignored.
pub(super) fn pair_at(tokens: &Lexed, at: usize) -> Option<(usize, usize)> {
    let mut stack = Vec::new();
    for (token, span) in &tokens.tokens {
        let Token::Punct(p) = token else { continue };
        let pos = span.start as usize;
        let c = p.chars().next()?;
        if let Some(end) = closer(c) {
            stack.push((pos, end));
        } else if ")]}".contains(c)
            && let Some((start, expected)) = stack.pop()
            && (start == at || pos == at)
        {
            return (expected == c).then_some((start, pos));
        }
    }
    None
}
fn code_at(s: &str, at: usize) -> bool {
    let prefix = &s[..at];
    let tokens = lex(prefix, FileId(0));
    if let Some(span) = tokens.comments.last().filter(|span| span.end as usize == at) {
        let comment = &prefix[span.start as usize..];
        if comment.starts_with("//") || !comment.ends_with("*/") {
            return false;
        }
    }
    !tokens.diagnostics.iter().any(|d| d.message.starts_with("Unterminated"))
}
fn newline(s: &str, step: &str, r: Range<usize>) -> (String, Range<usize>) {
    let prefix = &s[..r.start];
    let before = prefix.rsplit('\n').find(|line| !line.trim().is_empty()).unwrap_or("");
    let after = &s[r.end..];
    let eol = if s.contains("\r\n") { "\r\n" } else { "\n" };
    let parsed = lex(prefix, FileId(0));
    let literal = parsed.diagnostics.iter().any(|d| d.message.starts_with("Unterminated string"));
    if literal || prefix.is_empty() || prefix.ends_with('\n') {
        let p = prefix.len() + eol.len();
        return (format!("{prefix}{eol}{after}"), p..p);
    }
    let start = prefix.rfind(before).unwrap_or(0);
    let open = parsed
        .tokens
        .iter()
        .rev()
        .find(|(token, _)| !matches!(token, Token::Eof))
        .is_some_and(|(t, span)| span.start as usize >= start && matches!(t, Token::Punct("(" | "[" | "{")));
    let close = after.trim_start_matches([' ', '\t']).starts_with([')', ']', '}']);
    let mut spacing = indent(before).to_string();
    if open {
        spacing.push_str(step);
    } else if close {
        spacing.truncate(spacing.len() - unindent(&spacing, step));
    }
    let mut out = format!("{prefix}{eol}{spacing}");
    let cursor = out.len();
    if open && close {
        out.push_str(eol);
        out.push_str(indent(before));
    }
    out.push_str(after.trim_start_matches([' ', '\t']));
    (out, cursor..cursor)
}
impl Typing {
    pub(super) fn new(source: &str) -> Self {
        Self { step: unit(source).to_owned(), ..Default::default() }
    }
    fn apply(&mut self, s: &str, r: Range<usize>, cmd: Command) -> Option<(String, Range<usize>)> {
        let step = if self.step.is_empty() { "    " } else { &self.step };
        let at = r.start;
        let rest = &s[r.end..];
        self.pairs.retain(|&(left, right, c)| {
            left < at
                && right <= rest.len()
                && s.get(left..).is_some_and(|t| t.starts_with(c))
                && s.get(s.len() - right..).is_some_and(|t| t.starts_with(closer(c).unwrap()))
        });
        match cmd {
            Command::Indent | Command::Outdent | Command::Comment => Some(lines(s, step, &mut self.pairs, r, cmd)),
            Command::Newline => Some(newline(s, step, r)),
            Command::Backspace => {
                if !r.is_empty() {
                    return None;
                }
                let begin = line_start(s, at);
                if self.pairs.last().is_some_and(|&(left, right, _)| left + 1 == at && right == rest.len()) {
                    self.pairs.pop();
                    let p = at - 1;
                    return Some((format!("{}{}", &s[..p], &rest[1..]), p..p));
                }
                let leading = &s[begin..at];
                if leading.is_empty() || !leading.bytes().all(|c| c == b' ') {
                    return None;
                }
                let width = if step == "\t" { 4 } else { step.len() };
                let p = at - 1 - (leading.len() - 1) % width;
                Some((format!("{}{}", &s[..p], rest), p..p))
            }
            Command::Delimiter(c) => {
                let escaped = c == '"' && s[..at].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1;
                if escaped {
                    return None;
                }
                if r.is_empty()
                    && self.pairs.last().is_some_and(|&(left, right, op)| {
                        right == rest.len()
                            && closer(op) == Some(c)
                            && (c == '"' || pair_at(&lex(s, FileId(0)), at) == Some((left, at)))
                    })
                {
                    self.pairs.pop();
                    return Some((s.into(), at + 1..at + 1));
                }
                if let Some(close) = closer(c) {
                    if r.is_empty()
                        && (rest.starts_with(|n: char| !n.is_whitespace() && !")]}:;>,".contains(n)) || !code_at(s, at))
                    {
                        return None;
                    }
                    let out = format!("{}{c}{}{close}{rest}", &s[..at], &s[r.clone()]);
                    self.pairs.push((at, rest.len() + 1, c));
                    return Some((out, at + 1..r.end + 1));
                }
                let start = line_start(s, at);
                let line = &s[start..at];
                if r.is_empty() && !line.is_empty() && indent(line) == line && code_at(s, at) {
                    let p = at - unindent(line, step);
                    return Some((format!("{}{c}{rest}", &s[..p]), p + 1..p + 1));
                }
                None
            }
        }
    }
}
impl SourceEditor {
    pub(super) fn type_code(&mut self, ui: &Ui, id: egui::Id) -> bool {
        let event = ui.input(|i| {
            let mut edits = i.events.iter().enumerate().filter(|(_, e)| {
                matches!(
                    e,
                    Event::Text(_)
                        | Event::Paste(_)
                        | Event::Cut
                        | Event::Key {
                            pressed: true,
                            key: Key::Enter
                                | Key::Tab
                                | Key::Backspace
                                | Key::Delete
                                | Key::ArrowLeft
                                | Key::ArrowRight
                                | Key::ArrowUp
                                | Key::ArrowDown,
                            ..
                        }
                ) || matches!(command(e), Some(Command::Comment))
            });
            let (index, e) = edits.next()?;
            if edits.next().is_some() || i.pointer.any_pressed() {
                return None;
            }
            Some((index, command(e)?))
        });
        let Some((index, cmd)) = event else {
            return false;
        };
        if matches!(cmd, Command::Indent | Command::Outdent) {
            // A programmatic selection can receive Tab before TextEdit installs its focus lock.
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        let r = self.current_range(ui, id);
        let Some((out, next)) = self.typing.apply(&self.source, r, cmd) else {
            return false;
        };
        ui.input_mut(|i| {
            i.events.remove(index);
        });
        let changed = out != self.source;
        if changed {
            self.before_edit.push(std::mem::replace(&mut self.source, out));
            self.message.clear();
        }
        self.typing.typed = matches!(cmd, Command::Delimiter(_)) && changed;
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let start = self.source[..next.start].chars().count();
        let end = start + self.source[next].chars().count();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
        state.store(ui.ctx(), id);
        ui.ctx().request_repaint();
        changed
    }
}

#[cfg(test)]
mod tests;
