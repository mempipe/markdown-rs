use markdown::{to_mdast, Constructs, ParseOptions};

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

// Exact inputs from the single-edit sweep, including the surrounding siblings.
fn regression(source: &str) -> markdown::mdast::Root {
    let full = to_mdast(source, &ParseOptions::default()).unwrap();
    assert_eq!(full, to_mdast(source, &dialect()).unwrap());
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
            "title \n\"\"",
        ),
        (
            "# Start\n\n[link](/url 'title \n\"and\" title')\n\n\nend",
            "title \n\"and\" title",
        ),
        (
            "# Start\n\n[link](/url 'title \"and\" \ntitle')\n\n\nend",
            "title \"and\" \ntitle",
        ),
        (
            "# Start\n\n[text](doc.md \"see \n[[A]]\")\n\nend",
            "see \n[[A]]",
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
    let frontmatter = markdown::Options {
        parse: dialect(),
        ..markdown::Options::default()
    };
    for marker in ["---", "+++"] {
        let input = format!("{}\n\nbody\n\n--\n\n>end", marker);
        let root = regression(&input);
        assert!(matches!(
            root.children.last(),
            Some(markdown::mdast::Node::Blockquote(_))
        ));
        assert_eq!(
            markdown::to_html_with_options(&format!("\u{feff}{input}"), &frontmatter),
            markdown::to_html_with_options(&input, &frontmatter),
            "a byte order mark should not change the result"
        );
    }
}

#[test]
fn ordered_marker_after_paragraph_after_list() {
    for input in ["- item\n\np\n3- x", "- item\n\np\n3. x"] {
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
fn ordered_marker_at_start_of_new_item() {
    for (input, expected) in [
        (
            "p\n- 3. x",
            "<p>p</p>\n<ul>\n<li>\n<ol start=\"3\">\n<li>x</li>\n</ol>\n</li>\n</ul>",
        ),
        (
            ">     c\np\n- 3. x",
            "<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>\n<p>p</p>\n<ul>\n<li>\n<ol start=\"3\">\n<li>x</li>\n</ol>\n</li>\n</ul>",
        ),
    ] {
        assert_eq!(markdown::to_html(input), expected, "{input:?}");
    }
}

#[test]
fn block_starts_in_new_container_after_paragraph() {
    for (input, expected) in [
        (
            "p\n>     c",
            "<p>p</p>\n<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>",
        ),
        (
            "p\n-     c",
            "<p>p</p>\n<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "p\n> -",
            "<p>p</p>\n<blockquote>\n<ul>\n<li></li>\n</ul>\n</blockquote>",
        ),
        (
            "p\n> <b>",
            "<p>p</p>\n<blockquote>\n&lt;b&gt;\n</blockquote>",
        ),
        (
            "*p\n> <b>",
            "<p>*p</p>\n<blockquote>\n&lt;b&gt;\n</blockquote>",
        ),
        (
            "*p\n1.     c",
            "<p>*p</p>\n<ol>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ol>",
        ),
    ] {
        assert_eq!(markdown::to_html(input), expected, "{input:?}");
        // With tables, the first line is first tried as a table head.
        assert_eq!(
            markdown::to_html_with_options(input, &markdown::Options::gfm()).unwrap(),
            expected,
            "{input:?} (gfm)"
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
    }
}

#[test]
fn email_in_image_title_or_address() {
    use markdown::{mdast::Node, to_html_with_options, Options};
    let gfm = Options::gfm();
    for (input, url, title, html) in [
        (
            "![a](/u \"x\nfoo@example.com\")",
            "/u",
            Some("x\nfoo@example.com"),
            "<p><img src=\"/u\" alt=\"a\" title=\"x\nfoo@example.com\" /></p>",
        ),
        (
            "![a](/u \"foo@example.com\nbar\")",
            "/u",
            Some("foo@example.com\nbar"),
            "<p><img src=\"/u\" alt=\"a\" title=\"foo@example.com\nbar\" /></p>",
        ),
        (
            "![a](/u \"Q&amp;A foo@example.com\")",
            "/u",
            Some("Q&A foo@example.com"),
            "<p><img src=\"/u\" alt=\"a\" title=\"Q&amp;A foo@example.com\" /></p>",
        ),
        (
            "![a](/u \"say \\\"foo@example.com\\\"\")",
            "/u",
            Some("say \"foo@example.com\""),
            "<p><img src=\"/u\" alt=\"a\" title=\"say &quot;foo@example.com&quot;\" /></p>",
        ),
        (
            "![a](mailto:foo@example.com?a=1&amp;b=2)",
            "mailto:foo@example.com?a=1&b=2",
            None,
            // `mailto:` is not a safe protocol for images.
            "<p><img src=\"\" alt=\"a\" /></p>",
        ),
    ] {
        assert_eq!(to_html_with_options(input, &gfm).unwrap(), html);
        let tree = to_mdast(input, &gfm.parse).unwrap();
        match &tree.children().unwrap()[0].children().unwrap()[0] {
            Node::Image(image) => {
                assert_eq!(image.url, url);
                assert_eq!(image.title.as_deref(), title);
            }
            _ => panic!("expected an image in {:?}", input),
        }
    }
}

#[test]
fn unfinished_last_line_continues_its_container() {
    use markdown::{to_html, to_html_with_options, Options};
    // No final line ending: the last line is still a lazy continuation.
    for (input, expected) in [
        ("> a\n<a", "<blockquote>\n<p>a\n&lt;a</p>\n</blockquote>"),
        ("- a\n<", "<ul>\n<li>a\n&lt;</li>\n</ul>"),
        ("1. a\nb\n--", "<ol>\n<li>a\nb\n--</li>\n</ol>"),
    ] {
        assert_eq!(to_html(input), expected, "{input:?}");
        assert_eq!(
            to_html(&format!("{input}\n")),
            format!("{expected}\n"),
            "a final line ending should not move the last line: {input:?}"
        );
    }
    for (input, expected) in [
        (
            "> | a |\n<a b",
            "<blockquote>\n<p>| a |\n&lt;a b</p>\n</blockquote>",
        ),
        (
            "2. ||\n<a b",
            "<ol start=\"2\">\n<li>||\n&lt;a b</li>\n</ol>",
        ),
    ] {
        assert_eq!(
            to_html_with_options(input, &Options::gfm()).unwrap(),
            expected,
            "{input:?}"
        );
    }
}

// The source that each node spans, in document order.
fn spans(source: &str) -> Vec<&str> {
    use markdown::mdast::Node;
    fn walk<'a>(node: &Node, source: &'a str, result: &mut Vec<&'a str>) {
        for child in node.children().into_iter().flatten() {
            let position = child.position().unwrap();
            result.push(&source[position.start.offset..position.end.offset]);
            walk(child, source, result);
        }
    }
    let mut result = vec![];
    walk(&to_mdast(source, &dialect()).unwrap(), source, &mut result);
    result
}

#[test]
fn blocks_start_after_their_indent() {
    assert_eq!(
        spans(" - a\n - b"),
        ["- a\n - b", "- a", "a", "a", "- b", "b", "b"]
    );
    assert_eq!(
        spans("  a\n\n  # b\n\n  > c\n\n  [d]: e\n\n  ***"),
        ["a", "a", "# b", "b", "> c", "c", "c", "[d]: e", "***"]
    );
    assert_eq!(
        spans("- a\n\n   b\n   - c"),
        [
            "- a\n\n   b\n   - c",
            "- a\n\n   b\n   - c",
            "a",
            "a",
            "b",
            "b",
            "- c",
            "- c",
            "c",
            "c"
        ]
    );
    assert_eq!(
        spans(" | a |\n | - |\n | b |"),
        [
            "| a |\n | - |\n | b |",
            "| a |",
            "| a |",
            "a",
            "| b |",
            "| b |",
            "b"
        ]
    );
    // HTML keeps its indent: it is part of the value.
    assert_eq!(spans(" <div>\n\n a"), [" <div>", "a", "a"]);
}

#[test]
fn items_end_before_a_blank_line_in_a_block_quote() {
    // The list still ends after the `>`.
    assert_eq!(
        spans("> - a\n>\n> b"),
        ["> - a\n>\n> b", "- a\n>", "- a", "a", "a", "b", "b"]
    );
    assert_eq!(
        spans("> - a\n>\n> - b"),
        [
            "> - a\n>\n> - b",
            "- a\n>\n> - b",
            "- a",
            "a",
            "a",
            "- b",
            "b",
            "b"
        ]
    );
    // Also in a footnote in a block quote.
    assert_eq!(
        spans("> [^a]: - a\n>"),
        ["> [^a]: - a\n>", "[^a]: - a\n>", "- a\n>", "- a", "a", "a"]
    );
    // Not when its last child is a container, or in a quote in a footnote, as
    // in the reference.
    assert_eq!(
        spans("> - -\n>"),
        ["> - -\n>", "- -\n>", "- -\n>", "-", "-"]
    );
    assert_eq!(spans("> - >\n>"), ["> - >\n>", "- >\n>", "- >\n>", ">"]);
    // Indented code includes a whitespace-only line as deep as it, the item
    // ends with it.
    assert_eq!(
        spans("> -     a\n>       \n"),
        [
            "> -     a\n>       ",
            "-     a\n>       ",
            "-     a\n>       ",
            "    a\n>       "
        ]
    );
    assert_eq!(
        spans("> -     a\n>\n"),
        ["> -     a\n>", "-     a\n>", "-     a", "    a"]
    );
    assert_eq!(
        spans("[^a]: > - a\n    >"),
        [
            "[^a]: > - a\n    >",
            "> - a\n    >",
            "- a\n    >",
            "- a\n    >",
            "a",
            "a"
        ]
    );
}

#[test]
fn a_point_in_a_tab_is_after_it() {
    assert_eq!(
        spans(">\t -\n>\t\t\t-"),
        [">\t -\n>\t\t\t-", "-\n>\t\t\t-", "-\n>\t\t\t-", "\t-"]
    );
}

#[test]
fn trimmed_whitespace_counts_tabs_to_the_next_tab_stop() {
    // Columns after a tab follow tab stops here (see #21).
    let tree = to_mdast("[a]: b\n \tc", &dialect()).unwrap();
    let paragraph = &tree.children().unwrap()[1];
    assert_eq!(paragraph.position().unwrap().start.column, 5);
}

#[test]
fn the_rest_of_a_tab_in_code_is_spaces() {
    let tree = to_mdast(">\t -\n>\t\t\t-", &dialect()).unwrap();
    assert_eq!(tree.to_string(), " -");
}

#[test]
fn footnotes_leave_the_whitespace_of_a_blank_line_to_their_content() {
    assert_eq!(
        spans("> [^a]: -     a\n>       \n> b"),
        [
            "> [^a]: -     a\n>       \n> b",
            "[^a]: -     a\n>       ",
            "-     a\n>       ",
            "-     a\n>       ",
            "    a\n>       ",
            "b",
            "b"
        ]
    );
}

#[test]
fn unclosed_code_ends_with_its_item() {
    assert_eq!(
        spans("- ~~~\n  a\n\nb"),
        ["- ~~~\n  a\n", "- ~~~\n  a\n", "~~~\n  a\n", "b", "b"]
    );
    assert_eq!(
        spans("- <!--\n  a\n\nb"),
        ["- <!--\n  a\n", "- <!--\n  a\n", "<!--\n  a\n", "b", "b"]
    );
}

#[test]
fn text_starts_at_its_backslash() {
    assert_eq!(spans("\\*a"), ["\\*a", "\\*a"]);
    assert_eq!(
        spans("a *\\*b* \\# c"),
        ["a *\\*b* \\# c", "a ", "*\\*b*", "\\*b", " \\# c"]
    );
    assert_eq!(
        spans("[\\[a\\]](b)"),
        ["[\\[a\\]](b)", "[\\[a\\]](b)", "\\[a\\]"]
    );
}
