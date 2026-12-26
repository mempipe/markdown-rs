//! Deal with several changes in events, batching them together.
//!
//! Preferably, changes should be kept to a minimum.
//! Sometimes, it’s needed to change the list of events, because parsing can be
//! messy, and it helps to expose a cleaner interface of events to the compiler
//! and other users.
//! It can also help to merge many adjacent similar events.
//! And, in other cases, it’s needed to parse subcontent: pass some events
//! through another tokenizer and inject the result.

use crate::event::Event;
use alloc::{vec, vec::Vec};
use core::convert::TryFrom;

/// Shift `previous` and `next` links according to `jumps`.
///
/// This fixes links in case there are events removed or added between them.
fn shift_links(events: &mut [Event], jumps: &[(usize, usize, usize)]) {
    let mut jump_index = 0;
    let mut index = 0;
    let mut add = 0;
    let mut rm = 0;

    while index < events.len() {
        let rm_curr = rm;

        while jump_index < jumps.len() && jumps[jump_index].0 <= index {
            add = jumps[jump_index].2;
            rm = jumps[jump_index].1;
            jump_index += 1;
        }

        // Ignore items that will be removed.
        if rm > rm_curr {
            index += rm - rm_curr;
        } else {
            if let Some(link) = &events[index].link {
                if let Some(next) = link.next {
                    events[next].link.as_mut().unwrap().previous = Some(index + add - rm);

                    while jump_index < jumps.len() && jumps[jump_index].0 <= next {
                        add = jumps[jump_index].2;
                        rm = jumps[jump_index].1;
                        jump_index += 1;
                    }

                    events[index].link.as_mut().unwrap().next = Some(next + add - rm);
                    index = next;
                    continue;
                }
            }

            index += 1;
        }
    }
}

/// Tracks a bunch of edits.
#[derive(Debug)]
pub struct EditMap {
    /// Record of changes: where, order at that place, events to remove, and
    /// events to add.
    map: Vec<(usize, isize, usize, Vec<Event>)>,
}

impl EditMap {
    /// Create a new edit map.
    pub fn new() -> EditMap {
        EditMap { map: vec![] }
    }
    /// Create an edit: a remove and/or add at a certain place.
    pub fn add(&mut self, index: usize, remove: usize, add: Vec<Event>) {
        add_impl(self, index, remove, add, false);
    }
    /// Create an edit: but insert `add` before existing additions.
    pub fn add_before(&mut self, index: usize, remove: usize, add: Vec<Event>) {
        add_impl(self, index, remove, add, true);
    }
    /// Done, change the events.
    pub fn consume(&mut self, events: &mut Vec<Event>) {
        if self.map.is_empty() {
            return;
        }

        // Merge edits at the same place.
        self.map.sort_unstable_by_key(|edit| (edit.0, edit.1));
        self.map.dedup_by(|edit, previous| {
            let same = edit.0 == previous.0;
            if same {
                previous.2 += edit.2;
                previous.3.append(&mut edit.3);
            }
            same
        });

        // Calculate jumps: where items in the current list move to.
        let mut jumps = Vec::with_capacity(self.map.len());
        let mut add_acc = 0;
        let mut remove_acc = 0;
        for (at, _, remove, add) in &self.map {
            remove_acc += remove;
            add_acc += add.len();
            jumps.push((*at, remove_acc, add_acc));
        }

        shift_links(events, &jumps);

        let mut result = Vec::with_capacity(events.len() + add_acc - remove_acc);
        let mut start = 0;
        for (at, _, remove, mut add) in self.map.drain(..) {
            result.extend_from_slice(&events[start..at]);
            result.append(&mut add);
            start = at + remove;
        }
        result.extend_from_slice(&events[start..]);
        *events = result;
    }
}

/// Create an edit.
fn add_impl(edit_map: &mut EditMap, at: usize, remove: usize, add: Vec<Event>, before: bool) {
    if remove == 0 && add.is_empty() {
        return;
    }

    // Later edits go after earlier ones, or before all of them if `before`.
    let order = isize::try_from(edit_map.map.len()).unwrap();
    let order = if before { -order } else { order };
    edit_map.map.push((at, order, remove, add));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Kind, Name, Point};

    #[test]
    fn test_edit_map() {
        let events = |indices: &[usize]| -> Vec<Event> {
            indices
                .iter()
                .map(|index| Event {
                    kind: Kind::Enter,
                    name: Name::Data,
                    point: Point {
                        line: 1,
                        column: 1,
                        index: *index,
                        vs: 0,
                    },
                    link: None,
                })
                .collect()
        };
        let mut list = events(&[0, 1, 2, 3]);
        let mut map = EditMap::new();

        map.add(3, 0, events(&[30]));
        map.add(1, 1, events(&[10]));
        map.add_before(1, 1, events(&[11]));
        map.add(1, 0, events(&[12]));
        map.add_before(1, 0, events(&[13]));
        map.add(2, 0, vec![]);
        map.consume(&mut list);

        assert_eq!(
            list.iter().map(|d| d.point.index).collect::<Vec<_>>(),
            vec![0, 13, 11, 10, 12, 30, 3],
            "should merge edits at one place in order, and ignore empty edits"
        );
    }
}
