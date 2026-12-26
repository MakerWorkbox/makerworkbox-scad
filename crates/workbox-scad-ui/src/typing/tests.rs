use super::*;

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
fn fixture(s: &str, range: Range<usize>) -> (SourceEditor, egui::Context) {
    let ctx = egui::Context::default();
    let mut e = SourceEditor::default();
    e.load(s.into());
    e.select_bytes(range);
    frame(&mut e, &ctx, vec![]);
    (e, ctx)
}

#[test]
fn toggle_selection_and_indent_preserve_unicode_crlf_and_next_line() {
    for indent in ["  ", "\t", "    "] {
        let original = format!("{indent}echo(\"部品\");\r\n{indent}{indent}cube();\r\nsphere();");
        let end = original.find("sphere").unwrap();
        let (mut e, c) = fixture(&original, 0..end);
        frame(&mut e, &c, vec![key(Key::Tab, Modifiers::NONE)]);
        assert_eq!(
            e.source(),
            format!("{indent}{indent}echo(\"部品\");\r\n{indent}{indent}{indent}cube();\r\nsphere();")
        );
        frame(&mut e, &c, vec![key(Key::Tab, Modifiers::SHIFT)]);
        assert_eq!(e.source(), original);
        frame(&mut e, &c, vec![key(Key::Slash, Modifiers::COMMAND)]);
        assert_eq!(e.source(), format!("{indent}// echo(\"部品\");\r\n{indent}// {indent}cube();\r\nsphere();"));
        frame(&mut e, &c, vec![key(Key::Slash, Modifiers::COMMAND)]);
        assert_eq!(e.source(), original);
        frame(&mut e, &c, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert!(e.source().contains("// echo"));
    }
}
#[test]
fn nested_pairs_skip_generated_closers_only() {
    let (mut e, c) = fixture("cube", 4..4);
    for t in ["(", "[", "12", "]", ")", ";"] {
        frame(&mut e, &c, vec![Event::Text(t.into())]);
    }
    assert_eq!(e.source(), "cube([12]);");
    let (mut e, c) = fixture("f(g(4)", 5..5);
    frame(&mut e, &c, vec![Event::Text(")".into())]);
    assert_eq!(e.source(), "f(g(4))");
}

#[test]
fn newline_splits_block_and_pair_backspace_is_undoable() {
    let (mut e, c) = fixture("  union() ", 10..10);
    frame(&mut e, &c, vec![Event::Text("{".into())]);
    assert_eq!(e.source(), "  union() {}");
    frame(&mut e, &c, vec![key(Key::Backspace, Modifiers::NONE)]);
    assert_eq!(e.source(), "  union() ");
    frame(&mut e, &c, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(e.source(), "  union() {}");
    e.select_bytes(11..11);
    frame(&mut e, &c, vec![]);
    assert_eq!(frame(&mut e, &c, vec![key(Key::Enter, Modifiers::NONE)]), 16..16);
    assert_eq!(e.source(), "  union() {\n    \n  }");
}

#[test]
fn delimiters_wrap_selection_and_ignore_comments_and_strings() {
    let (mut e, c) = fixture("直径", 0..6);
    assert_eq!(frame(&mut e, &c, vec![Event::Text("[".into())]), 1..7);
    assert_eq!(e.source(), "[直径]");
    for prefix in ["// note ", "/* comment ", "echo(\"abc ", "echo(\"escaped\\\" "] {
        let (mut e, c) = fixture(prefix, prefix.len()..prefix.len());
        frame(&mut e, &c, vec![Event::Text("(".into())]);
        assert_eq!(e.source(), format!("{prefix}("));
    }
    let (mut e, c) = fixture("color(", 6..6);
    for t in ["\"", "red", "\""] {
        frame(&mut e, &c, vec![Event::Text(t.into())]);
    }
    assert_eq!(e.source(), "color(\"red\"");
    assert_eq!(e.byte_offset(), e.source.len());
}

#[test]
fn match_skips_string_and_comment_brackets() {
    let s = "echo(\"}\", /* ) */ [1,2])";
    let tokens = lex(s, FileId(0));
    assert_eq!(pair_at(&tokens, 4), Some((4, s.len() - 1)));
    assert_eq!(pair_at(&tokens, 6), None);
    assert_eq!(pair_at(&tokens, s.len() - 2), Some((s.find('[').unwrap(), s.len() - 2)));
}

#[test]
fn newline_preserves_indentation_and_literal_spaces() {
    for (text, loc, expected) in [("  cube();", 0, "\n  cube();"), ("echo(\"a   b\");", 7, "echo(\"a\n   b\");")] {
        let (mut e, c) = fixture(text, loc..loc);
        frame(&mut e, &c, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(e.source(), expected);
    }
}
#[test]
fn newline_after_url_still_opens_block() {
    let text = "if (url == \"https://example.com\") { // begin";
    let (mut e, c) = fixture(text, text.len()..text.len());
    frame(&mut e, &c, vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(e.source(), format!("{text}\n    "));
}
#[test]
fn indent_keeps_automatic_closer() {
    let (mut e, c) = fixture("cube", 4..4);
    frame(&mut e, &c, vec![Event::Text("(".into())]);
    frame(&mut e, &c, vec![key(Key::Tab, Modifiers::NONE)]);
    frame(&mut e, &c, vec![Event::Text(")".into())]);
    assert_eq!(e.source(), "    cube()");
}
