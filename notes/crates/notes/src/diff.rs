//! A line diff: the lines two texts have in common, in order, and the changed ranges between them.

use std::ops::Range;

/// Above this table size, everything between the common prefix and suffix counts as one change.
const MOST_CELLS: usize = 4_000_000;

pub(crate) fn kept<T: PartialEq>(old: &[T], new: &[T]) -> Vec<(usize, usize)> {
    let head = old
        .iter()
        .zip(new)
        .take_while(|(one, other)| one == other)
        .count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(one, other)| one == other)
        .count();
    let (one, other) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut pairs: Vec<(usize, usize)> = (0..head).map(|line| (line, line)).collect();
    if one.len().saturating_mul(other.len()) <= MOST_CELLS {
        let width = other.len() + 1;
        let mut longest = vec![0_u32; (one.len() + 1) * width];
        for at in (0..one.len()).rev() {
            for to in (0..other.len()).rev() {
                longest[at * width + to] = if one[at] == other[to] {
                    longest[(at + 1) * width + to + 1] + 1
                } else {
                    longest[(at + 1) * width + to].max(longest[at * width + to + 1])
                };
            }
        }
        let (mut at, mut to) = (0, 0);
        while at < one.len() && to < other.len() {
            if one[at] == other[to] {
                pairs.push((head + at, head + to));
                at += 1;
                to += 1;
            } else if longest[(at + 1) * width + to] >= longest[at * width + to + 1] {
                at += 1;
            } else {
                to += 1;
            }
        }
    }
    pairs.extend((0..tail).map(|line| (old.len() - tail + line, new.len() - tail + line)));
    pairs
}

/// The changes from `old` to `new`, each as the range of lines replaced in `old` and the range of
/// lines that replace them in `new`. Either range may be empty, and two changes are never
/// adjacent.
pub(crate) fn changed<T: PartialEq>(old: &[T], new: &[T]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut stretches = Vec::new();
    let (mut from, mut to) = (0, 0);
    for (at, other) in kept(old, new).into_iter().chain([(old.len(), new.len())]) {
        if at > from || other > to {
            stretches.push((from..at, to..other));
        }
        (from, to) = (at + 1, other + 1);
    }
    stretches
}
