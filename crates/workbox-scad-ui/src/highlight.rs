use egui::{
    Color32, FontId, TextBuffer, TextFormat, Ui,
    text::{Galley, LayoutJob},
};
use scad_engine::syntax::{
    FileId,
    lexer::{Token, lex},
};
use std::sync::Arc;

pub fn layout(
    ui: &Ui,
    buffer: &dyn TextBuffer,
    width: Option<f32>,
    size: f32,
    folds: &super::fold::Folds,
    matches: &[std::ops::Range<usize>],
    cursor: Option<usize>,
) -> Arc<Galley> {
    let mut job = highlight(buffer.as_str(), ui.visuals().dark_mode, size, cursor);
    if !matches.is_empty() {
        let color =
            if ui.visuals().dark_mode { Color32::from_rgb(99, 73, 18) } else { Color32::from_rgb(255, 225, 140) };
        mark(&mut job, matches, color);
    }
    folds.project(&mut job);
    if let Some(width) = width {
        job.wrap.max_width = width;
    }
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn highlight(source: &str, dark: bool, size: f32, cursor: Option<usize>) -> LayoutJob {
    let colors = if dark {
        [0xdce5ee, 0x8acbff, 0xffc175, 0x9ad8ad, 0xc6a7ff, 0x93a5b8]
    } else {
        [0x202631, 0x005798, 0x8a4300, 0x22613c, 0x673597, 0x54677b]
    };
    let format = |index: usize| {
        let [_, r, g, b] = u32::to_be_bytes(colors[index]);
        TextFormat {
            line_height: Some(size * 1.45),
            ..TextFormat::simple(FontId::monospace(size), Color32::from_rgb(r, g, b))
        }
    };
    let lexed = lex(source, FileId(0));
    let pair = cursor.and_then(|index| {
        let mut chars = source.char_indices();
        let prev = index.checked_sub(1).and_then(|n| chars.nth(n));
        let next = chars.next();
        let (at, _) =
            prev.filter(|(_, c)| "()[]{}".contains(*c)).or_else(|| next.filter(|(_, c)| "()[]{}".contains(*c)))?;
        super::typing::pair_at(&lexed, at)
    });
    let mut spans: Vec<_> = lexed
        .tokens
        .into_iter()
        .map(|(token, span)| {
            let index = match token {
                Token::Ident(_) => 1,
                Token::Number(_) => 2,
                Token::String(_) | Token::Include(_) | Token::Use(_) => 3,
                Token::Punct(_) | Token::Eof => 0,
                _ => 4,
            };
            (span, index)
        })
        .chain(lexed.comments.into_iter().map(|span| (span, 5)))
        .collect();
    spans.sort_unstable_by_key(|(span, _)| span.start);
    let mut job = LayoutJob::default();
    let mut last = 0;
    for (span, index) in spans {
        let (start, end) = (span.start as usize, span.end as usize);
        if end <= last || start < last {
            continue;
        }
        if start > last {
            job.append(&source[last..start], 0., format(0));
        }
        let mut style = format(index);
        if pair.is_some_and(|(a, b)| start == a || start == b) {
            style.background = if dark { Color32::from_rgb(38, 93, 95) } else { Color32::from_rgb(166, 233, 231) };
            style.underline = egui::Stroke::new(1., style.color);
        }
        job.append(&source[start..end], 0., style);
        last = end;
    }
    if last < source.len() {
        job.append(&source[last..], 0., format(0));
    }
    job
}

#[test]
fn highlighting_never_drops_text() {
    for text in ["// Ø12\n cube([1,2,3]);", "/* unfinished", "echo(\"β\");\n", "\n  ", ""] {
        assert_eq!(highlight(text, true, 13., None).text, text);
    }
}

fn mark(job: &mut LayoutJob, matches: &[std::ops::Range<usize>], background: Color32) {
    let mut hits = matches.iter().peekable();
    for mut section in std::mem::take(&mut job.sections) {
        while let Some(hit) = hits.peek() {
            let hit = egui::text::ByteIndex(hit.start)..egui::text::ByteIndex(hit.end);
            if hit.end <= section.byte_range.start || hit.is_empty() {
                hits.next();
                continue;
            }
            if hit.start >= section.byte_range.end {
                break;
            }
            if hit.start > section.byte_range.start {
                let mut before = section.clone();
                before.byte_range.end = hit.start;
                job.sections.push(before);
                section.byte_range.start = hit.start;
            }
            let mut marked = section.clone();
            marked.byte_range.end = hit.end.min(section.byte_range.end);
            marked.format.background = background;
            section.byte_range.start = marked.byte_range.end;
            job.sections.push(marked);
            if section.byte_range.is_empty() {
                break;
            }
        }
        if !section.byte_range.is_empty() {
            job.sections.push(section);
        }
    }
}

#[test]
fn search_marks_cross_syntax_spans_without_losing_text() {
    let mut job = highlight("// 直径\ncube(2);", true, 13., None);
    let color = Color32::RED;
    mark(&mut job, &[3..9, 11..17], color);
    let mut last = 0;
    let mut painted = String::new();
    for section in &job.sections {
        let start: usize = section.byte_range.start.into();
        let end: usize = section.byte_range.end.into();
        assert_eq!(start, last);
        if section.format.background == color {
            painted.push_str(&job.text[start..end]);
        }
        last = end;
    }
    assert_eq!(last, job.text.len());
    assert_eq!(painted, "直径ube(2)");
}
