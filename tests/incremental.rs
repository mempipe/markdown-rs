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

#[test]
fn edit_tight_lists_with_trailing_blank_lines() {
    for suffix in [
        "",
        "\n",
        "\n\n",
        "\n\n> quote\n\n## Next",
        "\n\n\nAfter **bold**\n",
    ] {
        for marker in ["- ", "* ", "+ ", "1. ", "2) "] {
            let mut parser = IncrementalParser::new(dialect());
            let text = |items: &[&str]| {
                let mut s = String::from("## Tasks\n");
                for item in items {
                    s.push('\n');
                    s.push_str(marker);
                    s.push_str(item);
                }
                s + suffix
            };
            check(
                &mut parser,
                &text(&["[ ] Revisit item 28", "[x] Done", "Plain"]),
            );
            for items in [
                &["[ ] Revisit item 28🌊", "[x] Done", "Plain"][..],
                &["[x] Revisit item 28🌊", "[x] Done", "Plain"],
                &["[x] Revisit item 28🌊", "[x] Done", "Plain **text**"],
                &["First", "Second"],
                &["First", "Second", "Third"],
                &["First", "Second"],
                &["First!", "Second"],
                &["First!", ""],
                &["First!", "N"],
                &["First!", "N", "[ ] "],
                &["First!", "N", "[ ] 🌊"],
            ] {
                let s = text(items);
                let (tree, changed) = parser.parse_with_change(&s).unwrap();
                assert_eq!(tree, &to_mdast(&s, &dialect()).unwrap(), "{:?}", s);
                assert_eq!(changed, Some(1), "{:?}", s);
            }
        }
    }
}

#[test]
fn edit_and_undo_inside_the_outer_list() {
    for suffix in ["", "\n", "\n\n", "\n\n> after", "\n\n\nNext 🌊\n\n# End"] {
        for (before, after) in [
            ("- one\n- two", "- one\n  - nested"),
            ("- one\n- two", "- one\n\n- loose"),
            ("- one\n- two", "- one\ncontinued"),
            ("- a\n  - [ ] b\n- c", "- a\n  - [x] b\n- c"),
            ("1. a\n   - b\n     1. c", "1. a\n   - b\n     1. c🌊"),
            ("* a\n\n* b\n\n* c", "* a\n\n* **b**\n\n* c"),
            ("- [ ] a\n  b\n- c", "- [ ] a\n  b🌊\n- c"),
            ("- a\n\n  b", "- a\n\n  b\n  c"),
            ("- a\n  - b\n- c", "- a\n\n  - b\n    continued\n\n- c"),
            ("- a\n  - b", "- a\n  - b\n  - "),
            ("- a\n  - b\n  - ", "- a\n  - b\n  - c"),
        ] {
            let text = |body| format!("# Title\n\n{}{}", body, suffix);
            let mut parser = IncrementalParser::new(dialect());
            check(&mut parser, &text(before));
            for body in [after, before] {
                let source = text(body);
                let (tree, change) = parser.parse_with_change(&source).unwrap();
                assert_eq!(
                    tree,
                    &to_mdast(&source, &dialect()).unwrap(),
                    "{:?}",
                    source
                );
                assert_eq!(change, Some(1), "{:?}", source);
            }
        }
    }
}

#[test]
fn unclosed_containers_observe_the_line_after_the_list() {
    for open in ["<!--", "```", "~~~"] {
        for suffix in ["\n\n<", "\n\nNext", "\n\n\n# Next\n\nMore"] {
            let mut parser = IncrementalParser::new(dialect());
            for label in ["a", "ab", "a"] {
                let source = format!("- {}\n  {}{}", label, open, suffix);
                check(&mut parser, &source);
                if label == "ab" {
                    assert_eq!(parser.last_reparse(), Reparse::Block, "{:?}", source);
                }
            }
        }
    }
}

#[test]
fn ambiguous_list_changes_reparse_the_document() {
    for body in [
        "* one\n* two",
        "- one\n# Heading",
        "- one\n\n  [id]: /link",
        "- one\n\nparagraph",
        "- one\n\n  - two\n\n1. next",
    ] {
        let mut parser = IncrementalParser::new(dialect());
        check(&mut parser, "- one\n- two\n\n> next");
        check(&mut parser, &format!("{}\n\n> next", body));
        assert_eq!(parser.last_reparse(), Reparse::Full, "{:?}", body);
    }
}

#[test]
fn final_newline_can_change_lazy_continuation() {
    for lead in ["- a", "- [ ] task", "1. item", "> quote"] {
        let mut parser = IncrementalParser::new(dialect());
        let input = format!("{}\n<", lead);
        check(&mut parser, &input);
        check(&mut parser, &format!("{}\n", input));
        assert_eq!(parser.last_reparse(), Reparse::Full);
        check(&mut parser, &input);
    }
}

#[test]
fn report_and_reuse_a_single_item() {
    for (marker, indent) in [
        ("- ", "  "),
        ("1. ", "   "),
        ("2) ", "   "),
        ("* ", "  "),
        ("+ ", "  "),
    ] {
        for gap in ["\n", "\n\n"] {
            for suffix in ["", "\n", "\n\n> Next 🌊\n\nAfter"] {
                let source = |a: &str, b: &str, c: &str| {
                    format!(
                        "# Tasks\n\n{0}{1}{2}{0}{3}{2}{0}{4}{5}",
                        marker, a, gap, b, c, suffix
                    )
                };
                let mut parser = IncrementalParser::new(dialect());
                let plain = source("a", "[ ] b", "c");
                check(&mut parser, &plain);
                for (item, edited) in [
                    (0, source("**a**", "[ ] b", "c")),
                    (1, source("a", "[x] b", "c")),
                    (
                        1,
                        source("a", &format!("[ ] b\n{}- nested 🌊", indent), "c"),
                    ),
                    (1, source("a", &format!("[ ] b\n{}continued", indent), "c")),
                    (2, source("a", "[ ] b", "c🌊")),
                ] {
                    for text in [&edited, &plain] {
                        let (tree, change) = parser.parse_with_detail(text).unwrap();
                        assert_eq!(tree, &to_mdast(text, &dialect()).unwrap(), "{:?}", text);
                        assert_eq!(
                            change,
                            Some(markdown::BlockChange {
                                block: 1,
                                item: Some(item)
                            }),
                            "{:?}",
                            text
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn changes_that_can_regroup_siblings_are_not_item_edits() {
    for (before, after) in [
        ("- > x\n- a\n  \n  b\n- c", "- > x\n- a\n  \n  \n- c"),
        ("- a\n- b\n- c", "- a\n- b\n\n  \n- c"),
        ("- a\n- b\n- c", "- a\n- b\n\n- c"),
        ("- a\n- b\n- c", "- a\n- b\n- new\n- c"),
        ("- a\n- b\n- c", "- a\n  - b\n- c"),
        ("- a\n- b\n- c", "- a\n* b\n- c"),
        ("- a\n- b\n- c", "- a\n- [x]: /ref\n- c"),
        ("- a\n- b\n- c", "- a\n- <!--\n- c"),
    ] {
        let mut parser = IncrementalParser::new(dialect());
        check(&mut parser, before);
        for text in [after, before] {
            check(&mut parser, text);
            assert_eq!(parser.last_list_item(), None, "{:?}", text);
        }
    }
}
