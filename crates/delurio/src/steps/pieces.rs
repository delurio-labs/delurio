//! How a change of one file is cut into pieces (D:AgentAct.places): a piece is one connected part of the diff with the
//! function or the graph's part around it, never each of its lines. Two changed regions are one piece where one
//! function, or one part of a graph, holds both; and a region that runs over several is one piece with all of them, as a
//! new file is.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use delurio_core::affected::Hunk;

/// some regions of the change that belong together, by their place in the list they were given in
pub type Together = Vec<usize>;

/// The regions that share a holder, together; one that has none stands alone. In the order of the first of each.
pub fn together(holders: &[HashSet<usize>]) -> Vec<Together> {
    let mut out: Vec<(HashSet<usize>, Together)> = Vec::new();
    for (i, own) in holders.iter().enumerate() {
        let (mut all, mut regions) = (own.clone(), vec![i]);
        // a region may join pieces that had nothing in common before it
        let mut place = None;
        let mut n = 0;
        out.retain_mut(|(held, before)| {
            let joins = !held.is_disjoint(own);
            if joins {
                place.get_or_insert(n);
                all.extend(held.drain());
                regions.append(before);
            } else {
                n += 1;
            }
            !joins
        });
        regions.sort_unstable();
        out.insert(place.unwrap_or(out.len()), (all, regions));
    }
    out.into_iter().map(|(_, regions)| regions).collect()
}

fn lines(start: u64, count: u64) -> Option<RangeInclusive<usize>> {
    let at = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    (count > 0).then(|| at(start)..=at(start.saturating_add(count - 1)))
}

/// the lines of the file as it is now that a region changed or added; none where it only took lines away
pub fn now(hunk: &Hunk) -> Option<RangeInclusive<usize>> {
    lines(hunk.new_start, hunk.new_lines)
}

/// the lines of the file as it was that a region changed or took away
pub fn then(hunk: &Hunk) -> Option<RangeInclusive<usize>> {
    lines(hunk.old_start, hunk.old_lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_with_one_holder_are_one_piece() {
        let of = |holders: &[&[usize]]| {
            together(&holders.iter().map(|h| h.iter().copied().collect()).collect::<Vec<HashSet<usize>>>())
        };
        assert_eq!(of(&[&[1], &[2], &[1]]), [vec![0, 2], vec![1]]);
        // no holder joins nothing, not even another without one
        assert_eq!(of(&[&[], &[], &[3]]), [vec![0], vec![1], vec![2]]);
        // one that runs over two joins what each holds
        assert_eq!(of(&[&[1], &[2], &[1, 2], &[5]]), [vec![0, 1, 2], vec![3]]);
        assert_eq!(of(&[]), Vec::<Together>::new());
    }

    #[test]
    fn the_lines_of_a_region() {
        let taken = Hunk { old_start: 4, old_lines: 2, new_start: 3, new_lines: 0 };
        assert_eq!((now(&taken), then(&taken)), (None, Some(4..=5)));
        let added = Hunk { old_start: 3, old_lines: 0, new_start: 4, new_lines: 1 };
        assert_eq!((now(&added), then(&added)), (Some(4..=4), None));
    }
}
