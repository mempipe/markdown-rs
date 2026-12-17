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
    /// Reparsed one top-level block or one item within it.
    Block,
    /// The source was identical.
    Unchanged,
}

/// A local edit. Indices refer to the returned tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockChange {
    /// Index in the root's children.
    pub block: usize,
    /// Index within a top-level list when only one item was reparsed.
    /// The item owns its nested children.
    pub item: Option<usize>,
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
    last_item: Option<usize>,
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
            last_item: None,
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
        self.parse_with_detail(value)
            .map(|(root, change)| (root, change.map(|c| c.block)))
    }

    /// Index of the updated item when the last block edit reused its siblings.
    #[must_use]
    pub fn last_list_item(&self) -> Option<usize> {
        self.last_item
    }

    /// Like [`Self::parse_with_change`], with item-level invalidation for lists.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::parse`].
    pub fn parse_with_detail(
        &mut self,
        value: &str,
    ) -> Result<(&Node, Option<BlockChange>), message::Message> {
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
        self.last_item = changed.and_then(|c| c.item);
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

fn replace_block(
    old: &str,
    new: &str,
    tree: &mut Node,
    options: &ParseOptions,
) -> Option<BlockChange> {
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
                return Some(BlockChange {
                    block: index - 1,
                    item: None,
                });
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
    if matches!(root.children.get(index), Some(Node::List(_))) {
        if let Some(item) = replace_item(old, new, root, index, prefix, options) {
            return Some(BlockChange {
                block: index,
                item: Some(item),
            });
        }
    }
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
            // Item reuse was unsafe. Indentation, lazy continuation,
            // task markers and spread can affect items beyond the edited one.
            // Keep the same list marker and exclude a following indented
            // block whose membership could change with the last item's width.
            let marker = before.split_whitespace().next().unwrap_or("");
            if after.split_whitespace().next() != Some(marker)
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
    // A nested fence or HTML block closes differently at EOF. Include
    // the first unindented line after the separator so the grammar sees
    // the real container exit. Reuse the suffix only if it stays separate.
    let lookahead = is_list && limit < new.len();
    let stop = if lookahead {
        limit + new[limit..].split_inclusive('\n').next()?.len()
    } else {
        limit
    };
    let mut parsed = match to_mdast(&new[base..stop], options) {
        Ok(Node::Root(root)) => root,
        _ => return None,
    };
    if lookahead && parsed.children.pop()?.position()?.start.offset + base != limit {
        return None;
    }
    if parsed.children.len() != 1 {
        return None;
    }
    let mut node = parsed.children.pop()?;
    let local = node.position().unwrap();
    let next_end = local.end.offset + base;
    if discriminant(&node) != discriminant(original)
        || local.start.offset + base != start
        || next_end < next_content_end
        || (!is_list && next_end != next_content_end)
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
    Some(BlockChange {
        block: index,
        item: None,
    })
}

// Blank lines after an empty item, a quote or an open fence can belong
// to a different container. Only reuse boundaries between ordinary items.
fn paragraph_edges(item: &Node, content: usize) -> bool {
    let mut children = match item.children() {
        Some(children) if matches!(children.first(), Some(Node::Paragraph(_))) => children,
        _ => return false,
    };
    loop {
        match children.last() {
            Some(p @ Node::Paragraph(_)) => return p.position().unwrap().end.offset == content,
            Some(Node::List(list)) => children = &list.children,
            Some(Node::ListItem(item)) => children = &item.children,
            _ => return false,
        }
    }
}

fn replace_item(
    old: &str,
    new: &str,
    root: &mut crate::mdast::Root,
    index: usize,
    prefix: usize,
    options: &ParseOptions,
) -> Option<usize> {
    let list = match &mut root.children[index] {
        Node::List(list) => list,
        _ => return None,
    };
    let items = &mut list.children;
    // A new continuation can share the old separator's first LF.
    // Find the item before those LFs, even for an insertion at EOF.
    let prefix = prefix
        - old.as_bytes()[..prefix]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\n')
            .count();
    let i = items.partition_point(|n| n.position().unwrap().end.offset < prefix);
    let item = items.get(i)?;
    let pos = item.position()?;
    let start = pos.start.offset;
    let end = pos.end.offset;
    let content = old[..end].trim_end_matches('\n').len();
    let tail = &old[content..];
    let final_item = i + 1 == items.len();
    // The next marker must be outside the item's indentation. At the
    // list boundary retain the same isolation as a whole-block reparse.
    let rest = tail.trim_start_matches('\n');
    let gap = tail.len() - rest.len();
    if prefix < start
        || prefix > content
        || pos.start.column != 1
        || (i == 0 && start != 0 && !old[..start].ends_with("\n\n"))
        || (final_item && !rest.is_empty() && gap < 2)
        || rest.starts_with([' ', '\t'])
        || !new.ends_with(tail)
        || new.len() - tail.len() <= start
        || !paragraph_edges(item, content)
    {
        return None;
    }
    let next = new.len() - tail.len();
    let after = &new[start..next];
    // Keep the marker and padding fixed. A changed marker can regroup
    // siblings or become a thematic break.
    let before = &old[start..content];
    let marker = before.find([' ', '\t', '\n'])? + 1;
    if prefix < start + marker
        || !before[..marker].ends_with(' ')
        || before[marker..].starts_with([' ', '\t', '\n'])
        || after.starts_with([' ', '\t'])
        || after.get(marker..)?.starts_with([' ', '\t', '\n'])
        || after.contains('\r')
        || after.ends_with('\n')
    {
        return None;
    }
    let base = start.saturating_sub(1);
    let mut parsed = match to_mdast(&new[base..next + gap], options).ok()? {
        Node::Root(root) if root.children.len() == 1 => root,
        _ => return None,
    };
    let mut replacement = match parsed.children.pop()? {
        Node::List(mut l) if l.children.len() == 1 => l.children.pop()?,
        _ => return None,
    };
    let p = replacement.position()?;
    if p.start.offset + base != start
        || p.end.offset + base != next + (end - content)
        || !paragraph_edges(&replacement, next - base)
        || has_definitions(&replacement)
    {
        return None;
    }
    let lines = pos.start.line - p.start.line;
    let old_line = pos.end.line;
    let new_line = p.end.line + lines;
    let new_end = p.end.offset + base;
    shift(core::slice::from_mut(&mut replacement), 0, base, 0, lines);
    items[i] = replacement;
    let list_end = &mut list.position.as_mut().unwrap().end;
    if final_item {
        *list_end = items[i].position().unwrap().end.clone();
    } else {
        list_end.offset = list_end.offset - end + new_end;
        list_end.line = list_end.line - old_line + new_line;
    }
    if end != new_end || old_line != new_line {
        shift(&mut items[i + 1..], end, new_end, old_line, new_line);
        shift(
            &mut root.children[index + 1..],
            end,
            new_end,
            old_line,
            new_line,
        );
    }
    let doc = &mut root.position.as_mut().unwrap().end;
    doc.offset = new.len();
    doc.line = doc.line - old_line + new_line;
    if tail.is_empty() {
        doc.column = parsed.position.unwrap().end.column;
    }
    Some(i)
}
