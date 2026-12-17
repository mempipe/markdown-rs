//! Move across lists of events.

use crate::event::{Event, Kind, Name};

/// Skip from `index`, optionally past `names`.
pub fn opt(events: &[Event], index: usize, names: &[Name]) -> usize {
    skip_opt_impl(events, index, names, true)
}

/// Skip from `index`, optionally past `names`, backwards.
pub fn opt_back(events: &[Event], index: usize, names: &[Name]) -> usize {
    skip_opt_impl(events, index, names, false)
}

/// Skip from `index` forwards to `names`.
pub fn to(events: &[Event], index: usize, names: &[Name]) -> usize {
    to_impl(events, index, names, true)
}

/// Skip from `index` backwards to `names`.
pub fn to_back(events: &[Event], index: usize, names: &[Name]) -> usize {
    to_impl(events, index, names, false)
}

/// Skip to something.
fn to_impl(events: &[Event], mut index: usize, names: &[Name], forward: bool) -> usize {
    while index < events.len() {
        let current = &events[index].name;

        if names.contains(current) {
            break;
        }

        index = if forward { index + 1 } else { index - 1 };
    }

    index
}

/// Skip past things.
fn skip_opt_impl(events: &[Event], mut index: usize, names: &[Name], forward: bool) -> usize {
    let open = if forward { Kind::Enter } else { Kind::Exit };
    while index < events.len() && names.contains(&events[index].name) && events[index].kind == open
    {
        let end = matching(events, index);
        if !forward && end == 0 {
            return 0;
        }
        index = if forward { end + 1 } else { end - 1 };
    }
    index
}

/// Find the opposite boundary of one event, even when the next sibling
/// immediately follows with the same name.
pub fn matching(events: &[Event], mut index: usize) -> usize {
    let open = &events[index];
    let mut balance = 1usize;
    while balance > 0 {
        index = if open.kind == Kind::Enter {
            index + 1
        } else {
            index - 1
        };
        if events[index].kind == open.kind {
            balance += 1;
        } else {
            balance -= 1;
        }
    }
    debug_assert_eq!(events[index].name, open.name);
    index
}
