//! Incremental mdast for repeated edits. The ordinary parser is the only
//! grammar. Reuse is limited to blocks with independent restart boundaries.

use crate::{mdast::Node, message, to_mdast, ParseOptions};
use alloc::{string::String, vec, vec::Vec};
use core::mem::discriminant;

/// Work performed by the most recent successful parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reparse {
    /// Rebuilt the entire tree.
    Full,
    /// Reparsed a single top-level block.
    Block,
    /// The source was identical.
    Unchanged,
}

/// A reusable Markdown parser with fixed options. The tree is borrowed so
/// callers can consume the result without cloning the unchanged subtrees.
///
/// ```
/// use markdown::{IncrementalParser, ParseOptions, Reparse};
/// let mut parser = IncrementalParser::new(ParseOptions::default());
/// parser.parse("# Heading\n\nA note.").unwrap();
/// parser.parse("# Heading\n\nA longer note.").unwrap();
/// assert_eq!(parser.last_reparse(), Reparse::Block);
/// ```
pub struct IncrementalParser {
    options: ParseOptions,
    previous: Option<(String, Node)>,
    reusable: bool,
    last: Reparse,
}

impl IncrementalParser {
    /// Start a document. Create another parser to change the dialect.
    #[must_use]
    pub fn new(options: ParseOptions) -> Self {
        Self {
            options,
            previous: None,
            reusable: false,
            last: Reparse::Full,
        }
    }

    /// Return the path taken by the last successful parse.
    #[must_use]
    pub fn last_reparse(&self) -> Reparse {
        self.last
    }

    /// Parse the new source, retaining unaffected blocks and their positions
    /// for edits within a single blank-line-separated block.
    /// Definitions, MDX, structural changes and ambiguous block boundaries
    /// use the full parser. Suffix offsets are adjusted in place, so work
    /// still depends on document size even when only one block is parsed.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`to_mdast`]. Failed parses leave the last
    /// successful document intact.
    pub fn parse(&mut self, value: &str) -> Result<&Node, message::Message> {
        self.parse_with_change(value).map(|(tree, _)| tree)
    }

    /// Return the tree and the index of the single replaced top-level block,
    /// including changes to the blank lines following it. A full parse or
    /// unchanged input has no such index.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::parse`].
    pub fn parse_with_change(
        &mut self,
        value: &str,
    ) -> Result<(&Node, Option<usize>), message::Message> {
        let mut work = Reparse::Full;
        let mut changed = None;
        if let Some((old, tree)) = &mut self.previous {
            if self.reusable && old == value {
                work = Reparse::Unchanged;
            } else if self.reusable {
                changed = replace_block(old, value, tree, &self.options);
                if changed.is_some() {
                    old.clear();
                    old.push_str(value);
                    work = Reparse::Block;
                }
            }
        }
        if work == Reparse::Full {
            let root = to_mdast(value, &self.options)?;
            let c = &self.options.constructs;
            // Definitions can resolve references anywhere. MDX callbacks
            // may depend on external state. An unclosed frontmatter opener
            // can become valid after an edit arbitrarily far away.
            self.reusable = !(c.mdx_esm
                || c.mdx_expression_flow
                || c.mdx_expression_text
                || c.mdx_jsx_flow
                || c.mdx_jsx_text
                || c.math_flow
                || self.options.mdx_expression_parse.is_some()
                || self.options.mdx_esm_parse.is_some()
                || value.contains('\r')
                || value.starts_with('\u{feff}')
                || (c.frontmatter
                    && (value.starts_with("---") || value.starts_with("+++"))
                    && !matches!(
                        root.children().and_then(|v| v.first()),
                        Some(Node::Yaml(_) | Node::Toml(_))
                    ))
                || has_definitions(&root));
            self.previous = Some((String::from(value), root));
        }
        self.last = work;
        Ok((&self.previous.as_ref().unwrap().1, changed))
    }
}

fn has_definitions(root: &Node) -> bool {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if matches!(node, Node::Definition(_) | Node::FootnoteDefinition(_)) {
            return true;
        }
        if let Some(children) = node.children() {
            stack.extend(children);
        }
    }
    false
}

// Offsets are absolute throughout mdast. Suffix blocks start on later
// lines, so their columns never change. Walk iteratively for nested lists.
fn shift(nodes: &mut [Node], old_base: usize, new_base: usize, old_line: usize, new_line: usize) {
    let mut stack: Vec<_> = nodes.iter_mut().collect();
    while let Some(node) = stack.pop() {
        if let Some(p) = node.position_mut() {
            for point in [&mut p.start, &mut p.end] {
                point.offset = point.offset - old_base + new_base;
                point.line = point.line - old_line + new_line;
            }
        }
        if let Some(children) = node.children_mut() {
            stack.extend(children);
        }
    }
}

// A nested or loose list can own trailing blank lines differently at
// EOF. Keep the restart case to ordinary one-line items.
fn simple_list(node: &Node) -> bool {
    if let Node::List(list) = node {
        !list.spread
            && list.children.iter().all(|item| {
                // The last item can own blank lines after its paragraph.
                // Check the actual content for continuations.
                match item.children().map(Vec::as_slice) {
                    Some([]) => true,
                    Some([Node::Paragraph(paragraph)]) => {
                        item.position().unwrap().start.line
                            == paragraph.position.as_ref().unwrap().end.line
                    }
                    _ => false,
                }
            })
    } else {
        true
    }
}

fn replace_block(old: &str, new: &str, tree: &mut Node, options: &ParseOptions) -> Option<usize> {
    let root = match tree {
        Node::Root(root) => root,
        _ => return None,
    };
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let index = root
        .children
        .partition_point(|node| node.position().unwrap().end.offset < prefix);
    // Common prefixes include matching LFs. When Enter extends a blank
    // separator the first difference is at the next block or EOF.
    let gap = if matches!(root.children.last(), Some(n) if n.position().unwrap().end.offset == prefix)
    {
        root.children.len()
    } else {
        index
    };
    if gap > 0 && old.len() != new.len() {
        let index = gap;
        let prev = &root.children[index - 1];
        let pos = prev.position()?;
        let end = &pos.end;
        let next = root
            .children
            .get(index)
            .map_or(old.len(), |n| n.position().unwrap().start.offset);
        let tail = &old[next..];
        if matches!(prev, Node::Paragraph(_) | Node::Heading(_))
            // Flushing incomplete HTML at EOF can change whether a
            // paragraph continues an adjacent list or quote.
            && (!tail.is_empty()
                || pos.start.offset == 0
                || old[..pos.start.offset].ends_with("\n\n"))
            && prefix <= next
            && new.ends_with(tail)
            && new.len() - tail.len() >= end.offset
        {
            let limit = new.len() - tail.len();
            let left = &old[end.offset..next];
            let right = &new[end.offset..limit];
            if (tail.is_empty() || (left.len() >= 2 && right.len() >= 2))
                && left.bytes().chain(right.bytes()).all(|b| b == b'\n')
            {
                let column = end.column;
                shift(
                    &mut root.children[index..],
                    next,
                    limit,
                    left.len(),
                    right.len(),
                );
                let doc = &mut root.position.as_mut().unwrap().end;
                doc.offset = new.len();
                doc.line = doc.line - left.len() + right.len();
                if tail.is_empty() {
                    doc.column = if right.is_empty() { column } else { 1 };
                }
                return Some(index - 1);
            }
        }
    }
    // Appending an item can share the final LF with the old source,
    // putting the first differing byte just beyond the last list.
    let index =
        if index == root.children.len() && matches!(root.children.last(), Some(Node::List(_))) {
            index - 1
        } else {
            index
        };
    let original = root.children.get(index)?;
    let p = original.position().unwrap();
    let (start, end) = (p.start.offset, p.end.offset);
    // Lists can own all but the last LF in a blank separator. Check
    // independence at the content boundary, but reparse the owned LFs
    // too so list and item positions match the full document.
    let is_list = matches!(original, Node::List(_));
    let content_end = if is_list {
        old[..end].trim_end_matches('\n').len()
    } else {
        end
    };
    let suffix = &old[content_end..];
    if prefix < start
        || p.start.column != 1
        || !(start == 0 || old[..start].ends_with("\n\n"))
        || !(suffix.is_empty() || suffix == "\n" || suffix.starts_with("\n\n"))
        || !new.ends_with(suffix)
        || new.len() - suffix.len() <= start
    {
        return None;
    }
    let next_content_end = new.len() - suffix.len();
    let before = &old[start..content_end];
    let after = &new[start..next_content_end];
    // Never move a block into the previous list, change its indentation,
    // or turn a line break into part of another construct.
    if after.starts_with([' ', '\t', '\u{feff}'])
        || after.contains('\r')
        || (!matches!(original, Node::Paragraph(_) | Node::List(_))
            && before.lines().count() != after.lines().count())
        || before.ends_with('\n')
        || after.ends_with('\n')
        || (start == 0
            && options.constructs.frontmatter
            && (after.starts_with("---") || after.starts_with("+++")))
    {
        return None;
    }
    match original {
        Node::Paragraph(_) | Node::Heading(_) | Node::Table(_) | Node::Blockquote(_) => {}
        Node::List(_) => {
            // Keep the same list marker and exclude a following indented
            // block whose membership could change with the last item's width.
            let marker = before.split_whitespace().next().unwrap_or("");
            if !simple_list(original)
                || after.split_whitespace().next() != Some(marker)
                || suffix.trim_start_matches('\n').starts_with([' ', '\t'])
            {
                return None;
            }
        }
        Node::Code(_) => {
            // Both fence lines must survive. An inserted early closer is
            // detected by the extent and single-child checks below.
            if !before.starts_with("```") && !before.starts_with("~~~") {
                return None;
            }
            let opener = before.lines().next().unwrap();
            let closer = before.lines().last().unwrap();
            let fence = opener.as_bytes()[0];
            let width = opener.bytes().take_while(|b| *b == fence).count();
            if before.lines().count() < 3
                || after.lines().next() != Some(opener)
                || after.lines().last() != Some(closer)
                || closer.len() < width
                || !closer.bytes().all(|b| b == fence)
            {
                return None;
            }
        }
        _ => return None,
    }
    // Preserve one leading LF so the local parser cannot treat a later
    // block as the start of the document (frontmatter, BOM). Include the
    // original line ending for inline delimiter lookahead.
    let base = start.saturating_sub(1);
    // An empty final list item owns no trailing LFs. Let the grammar
    // decide how many belong to the new list, including on the first key.
    let limit = next_content_end
        + if is_list {
            suffix.bytes().take_while(|&b| b == b'\n').count()
        } else {
            usize::from(!suffix.is_empty())
        };
    let mut parsed = match to_mdast(&new[base..limit], options) {
        Ok(Node::Root(root)) if root.children.len() == 1 => root,
        _ => return None,
    };
    let mut node = parsed.children.pop().unwrap();
    let local = node.position().unwrap();
    let next_end = local.end.offset + base;
    if discriminant(&node) != discriminant(original)
        || local.start.offset + base != start
        || next_end < next_content_end
        || (!is_list && next_end != next_content_end)
        || !simple_list(&node)
        || has_definitions(&node)
    {
        return None;
    }
    let lines = p.start.line - local.start.line;
    // Rebase from the last content byte, independent of which node
    // owns each LF. The separator itself did not change.
    let old_line = p.end.line - (end - content_end);
    let new_line = local.end.line + lines - (next_end - next_content_end);
    shift(core::slice::from_mut(&mut node), 0, base, 0, lines);
    root.children[index] = node;
    if next_content_end != content_end || old_line != new_line {
        shift(
            &mut root.children[index + 1..],
            content_end,
            next_content_end,
            old_line,
            new_line,
        );
    }
    let document_end = &mut root.position.as_mut().unwrap().end;
    document_end.offset = new.len();
    document_end.line = document_end.line - old_line + new_line;
    if suffix.is_empty() {
        document_end.column = parsed.position.unwrap().end.column;
    }
    Some(index)
}
