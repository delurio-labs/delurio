use super::*;

#[test]
fn an_error_found_in_a_text_is_worded_as_read_yaml_throws_it() {
    let texts = [
        "a: 1\nb\n  c: 2\n",
        "a: 1\nb: 'open\n",
        "a: [1, 2\n",
        "ağaç: 1\n日本 語\nx: 2\n",
        "a:\n  - x\n  y: 1\n",
        "a: 1\r\nb\r\n  c: 2\r\n",
        "a: 1\na: 2\n",
        "  a: 1\n b: 2\n",
        "a: b: c\n",
        "a: 1\n\n\nb\n",
        &format!("a: {}\nb\n", "x".repeat(200)),
    ];
    for text in texts {
        let cst = parse::parser::parse(text);
        let mut lines = vec![0];
        lines.extend(text.encode_utf16().enumerate().filter(|&(_, c)| c == 0x0a).map(|(i, _)| i + 1));
        assert_eq!(cst.line_starts, lines, "{text:?}");
        let parsed = parse_document(text);
        let Some(first) = parsed.doc.errors.first().cloned() else { continue };
        let Err(theirs) = read_yaml(text) else { panic!("{text:?} reads") };
        let ours = thrown_in(text, first);
        assert_eq!((ours.message, ours.line_pos), (theirs.message, theirs.line_pos), "{text:?}");
    }
}
