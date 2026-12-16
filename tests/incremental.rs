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

// Exact inputs from the single-edit sweep, including the surrounding siblings.
fn regression(source: &str) -> markdown::mdast::Root {
    let full = to_mdast(source, &ParseOptions::default()).unwrap();
    assert_eq!(full, to_mdast(source, &dialect()).unwrap());
    let mut parser = IncrementalParser::new(dialect());
    let before = "# Start\n\nend";
    parser.parse(before).unwrap();
    assert_eq!(parser.parse(source).unwrap(), &full);
    check(&mut parser, before);
    match full {
        markdown::mdast::Node::Root(root) => root,
        _ => unreachable!(),
    }
}

#[test]
fn consecutive_underlines_followed_by_a_heading() {
    use markdown::mdast::Node;
    let root = regression("# Start\n\n---\nFoo\n-\n--\nBar\n---\nBaz\n\n\nend");
    assert!(matches!(root.children[3], Node::Heading(_)));
    assert_eq!(root.children[3].to_string(), "--\nBar");
    assert_eq!(root.children[4].to_string(), "Baz");
}

#[test]
fn bullet_interrupts_a_fence_in_an_ordered_item() {
    use markdown::mdast::Node;
    // Eight insertions into the first example and six into the second.
    for (example, indent, lines) in [
        (
            "# Start\n\n1.  foo\n\n    ```\n    bar\n    ```\n\n    baz\n\n    > bam\n\n\nend",
            4,
            [5, 6],
        ),
        (
            "# Start\n\n1. ```\n   foo\n   ```\n\n   bar\n\n\nend",
            3,
            [3, 4],
        ),
    ] {
        for line in lines {
            let start: usize = example.split_inclusive('\n').take(line).map(str::len).sum();
            for column in 0..indent {
                let mut input = example.to_owned();
                input.insert(start + column, '*');
                let root = regression(&input);
                for (i, ordered) in [(1, true), (2, false)] {
                    match &root.children[i] {
                        Node::List(list) => {
                            assert_eq!(list.ordered, ordered, "{:?}", input);
                            assert_eq!(list.children.len(), 1);
                        }
                        _ => panic!("expected two sibling lists in {:?}", input),
                    }
                }
            }
        }
    }
}

#[test]
fn whitespace_before_line_break_in_link_strings() {
    use markdown::mdast::Node;
    for (input, title) in [
        (
            "# Start\n\n[link](/url \"title \n\\\"&quot;\")\n\n\nend",
            "title\n\"\"",
        ),
        (
            "# Start\n\n[link](/url 'title \n\"and\" title')\n\n\nend",
            "title\n\"and\" title",
        ),
        (
            "# Start\n\n[link](/url 'title \"and\" \ntitle')\n\n\nend",
            "title \"and\"\ntitle",
        ),
        (
            "# Start\n\n[text](doc.md \"see \n[[A]]\")\n\nend",
            "see\n[[A]]",
        ),
    ] {
        let root = regression(input);
        match &root.children[1].children().unwrap()[0] {
            Node::Link(link) => assert_eq!(link.title.as_deref(), Some(title)),
            _ => panic!("expected a link in {:?}", input),
        }
    }
    let root = regression("# Start\n\n[Foo\n  bar]: /url\n\n[Baz][Foo \nbar]\n\n\nend");
    match &root.children[2].children().unwrap()[0] {
        Node::LinkReference(link) => assert_eq!(link.identifier, "foo bar"),
        _ => panic!("expected a resolved reference"),
    }
}

#[test]
fn failed_frontmatter_probe_keeps_following_containers() {
    for marker in ["---", "+++"] {
        let input = format!("{}\n\nbody\n\n--\n\n>end", marker);
        let root = regression(&input);
        assert!(matches!(
            root.children.last(),
            Some(markdown::mdast::Node::Blockquote(_))
        ));
    }
}

#[test]
fn ordered_marker_after_paragraph_after_list() {
    let mut parser = IncrementalParser::new(dialect());
    for input in [
        "- item\n\np\n3- x",
        "- item\n\np\n3. x",
        "- item\n\np\n3- x",
    ] {
        check(&mut parser, input);
        assert_eq!(
            to_mdast(input, &dialect())
                .unwrap()
                .children()
                .unwrap()
                .len(),
            2
        );
    }
}

#[test]
fn table_ends_before_container_with_unfinished_html_at_eof() {
    use markdown::mdast::Node;
    for input in ["o\n-:\n><", "o\n-:\nx\n> ><", "o\n-:\n- <"] {
        let full = to_mdast(input, &dialect()).unwrap();
        let children = full.children().unwrap();
        assert_eq!(children.len(), 2);
        assert!(matches!(children[0], Node::Table(_)));
        assert!(matches!(children[1], Node::Blockquote(_) | Node::List(_)));
        let mut parser = IncrementalParser::new(dialect());
        check(&mut parser, &format!("{}a", input));
        check(&mut parser, input);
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
