#![no_main]
use libfuzzer_sys::fuzz_target;
use markdown::{to_mdast, Constructs, IncrementalParser, ParseOptions};

fn options() -> ParseOptions {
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

// Seed directly with Markdown. Use a deterministic edit so a saved input
// reproduces the same parse, edit and undo, including all node positions.
fuzz_target!(|source: &str| {
    let hash = source
        .bytes()
        .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    let mut start = hash as usize % (source.len() + 1);
    while !source.is_char_boundary(start) {
        start -= 1;
    }
    let edits = ["", "\n", " ", "x", "*", "🌊", "|", ">", "[", "-", "`", "\t"];
    let insert = edits[(hash >> 8) as usize % edits.len()];
    let mut edited = source.to_owned();
    let end = if insert.is_empty() || hash & 128 != 0 {
        start + source[start..].chars().next().map_or(0, char::len_utf8)
    } else {
        start
    };
    edited.replace_range(start..end, insert);
    let mut parser = IncrementalParser::new(options());
    let original = to_mdast(source, &options()).unwrap();
    assert_eq!(parser.parse(source).unwrap(), &original);
    assert_eq!(
        parser.parse(&edited).unwrap(),
        &to_mdast(&edited, &options()).unwrap()
    );
    assert_eq!(parser.parse(source).unwrap(), &original);
});
