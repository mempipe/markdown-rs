//! Equality here includes the position of every node.
use markdown::{to_mdast, Constructs, IncrementalParser, ParseOptions, Reparse};

fn dialect() -> ParseOptions {
    ParseOptions {
        constructs: Constructs {
            wiki: true,
            frontmatter: true,
            gfm_footnote_definition: true,
            gfm_label_start_footnote: true,
            gfm_table: true,
            gfm_task_list_item: true,
            gfm_strikethrough: true,
            ..Constructs::default()
        },
        gfm_strikethrough_single_tilde: false,
        ..ParseOptions::default()
    }
}

fn check(parser: &mut IncrementalParser, source: &str) {
    assert_eq!(
        parser.parse(source).unwrap(),
        &to_mdast(source, &dialect()).unwrap(),
        "{:?}",
        source
    );
}

#[test]
fn reuse_and_invalidate() {
    let mut parser = IncrementalParser::new(dialect());
    for (source, work) in [
        ("---\n\nbody\n\n--\n\nend", Reparse::Full),
        ("---\n\nbody\n\n---\n\nend", Reparse::Full),
        ("# A\n\nFirst\n\nLast", Reparse::Full),
        ("# A\n\nFirst **字**\n\nLast", Reparse::Block),
        ("# A\n\nFirst **字**\n\nLast", Reparse::Unchanged),
        ("# A\n\nFirst **字**\n\nLast 😀", Reparse::Block),
        ("# A\n\n```\n\nLast 😀", Reparse::Full),
        ("# A\n\n[x]\n\n[x]: /one", Reparse::Full),
        ("# A\n\n[x]\n\n[y]: /one", Reparse::Full),
        ("# A\n\n[x]\n\n[y] /one", Reparse::Full),
        ("# A\n\n[x]\n\n[y]: /one", Reparse::Full),
    ] {
        check(&mut parser, source);
        assert_eq!(parser.last_reparse(), work);
    }
}

#[test]
fn undo_and_redo_every_boundary() {
    for source in [
        "# Hi\n\ntext\nnext *foo**bar**baz*\n\nend",
        "---\ntitle: demo\n---\n\n# 東京\n\n[[note|label]]\n\n![[map.png]]",
        "x\n\n- [ ] todo\n- [x] done\n\n1. item\n\n    continuation\n\ny\n",
        "x\n\n```rs\n[[literal]]\n```\n\n> quoted\n> more\n\ny",
        "x\n\n| a | **b** |\n|:-|--:|\n| 一 | `two` |\n\ny",
        "a\n\n😀\tá\n\n> test\n\n\tcode\n\n# heading",
        "a\n\n[^id]\n\n[^id]: footnote\n\nb",
        "\u{feff}a\r\n\r\nb\r\n",
        "# Start\n\n- a\n - b\n  - c\n   - d\n  - e\n - f\n- g\n\n\nend",
        "before\n\n<!-- comment\n\n-->\n\nafter",
    ] {
        let mut parser = IncrementalParser::new(dialect());
        check(&mut parser, source);
        for (i, ch) in source.char_indices() {
            for s in [
                "x", "🌊", "\n", " ", "*", "\t", "`", ">", "#", "-", "|", "[", "_", "",
            ] {
                let mut edited = source.to_owned();
                let end = if s.is_empty() { i + ch.len_utf8() } else { i };
                edited.replace_range(i..end, s);
                check(&mut parser, &edited);
                check(&mut parser, source);
            }
        }
    }
}

#[test]
fn split_join_and_blank_lines_rebase_the_suffix() {
    let mut parser = IncrementalParser::new(dialect());
    for suffix in ["", "\n\n## After\n\n- **one**\n- two\n"] {
        let text = |body: &str| format!("## Title\n\n{}{}", body, suffix);
        let mut p = IncrementalParser::new(dialect());
        for (i, body) in ["abc🌊", "a\nbc🌊", "abc🌊", "abc🌊\n", "abc🌊\n\n", "abc🌊"]
            .iter()
            .enumerate()
        {
            let s = text(body);
            let (tree, change) = p.parse_with_change(&s).unwrap();
            assert_eq!(tree, &to_mdast(&s, &dialect()).unwrap(), "{:?}", s);
            if i > 0 {
                assert_eq!(change, Some(1), "{:?}", s);
            }
        }
    }
    check(&mut parser, "abc\n\nother");
    check(&mut parser, "a\n\nbc\n\nother");
    assert_eq!(parser.last_reparse(), Reparse::Full);
}
