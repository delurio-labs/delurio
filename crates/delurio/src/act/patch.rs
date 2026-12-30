//! Where the pieces of a patch are in the file it was put on. An agent program reports an edit as pieces of text with
//! the lines around them, some with the line they begin at and some without: each is looked for in the file as it is
//! now, and the change is known only where every piece is found, and found once.

use delurio_core::affected::Hunk;

/// One piece: its lines, each with what became of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Piece {
    /// the line it begins at in the file as it is now, from 1
    pub at: Option<usize>,
    /// a line of the file that it comes after
    pub after: Option<String>,
    pub lines: Vec<(Side, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Both,
    Added,
    Taken,
}

/// a line of a patch: a space, `+` or `-`, and its text. None for `\ No newline at end of file`.
pub fn line(text: &str) -> Option<(Side, String)> {
    let side = match text.chars().next() {
        Some('+') => Side::Added,
        Some('-') => Side::Taken,
        Some(' ') => Side::Both,
        // an empty line whose space an editor or a model left out
        None => return Some((Side::Both, String::new())),
        _ => return None,
    };
    Some((side, text[1..].trim_end_matches('\r').to_string()))
}

/// A change as it was found: its regions, without the lines around them, and the file as it was before it.
#[derive(Debug, PartialEq, Eq)]
pub struct Placed {
    pub hunks: Vec<Hunk>,
    pub before: String,
}

/// the one place at or after `from` where `wanted` stands in `now`; None where it stands in none or in several
fn only_place(now: &[&str], wanted: &[&str], from: usize) -> Option<usize> {
    let mut places = (from..=now.len().checked_sub(wanted.len())?).filter(|&i| now[i..].starts_with(wanted));
    let first = places.next()?;
    places.next().is_none().then_some(first)
}

/// Whether every run of lines that the pieces add stands in `now`: a patch that was refused left none.
pub fn stands(now: &str, pieces: &[Piece]) -> bool {
    let lines: Vec<&str> = now.lines().collect();
    pieces.iter().flat_map(|piece| piece.lines.split(|(side, _)| *side != Side::Added)).all(|run| {
        let run: Vec<&str> = run.iter().map(|(_, text)| text.as_str()).collect();
        run.is_empty() || lines.windows(run.len()).any(|w| w == run)
    })
}

/// Finds each piece in `now`, in their order.
pub fn placed(now: &str, pieces: &[Piece]) -> Option<Placed> {
    let lines: Vec<&str> = now.lines().collect();
    let (mut hunks, mut before, mut next) = (Vec::new(), Vec::<&str>::new(), 0);
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    for piece in pieces {
        let stands: Vec<&str> =
            piece.lines.iter().filter(|(side, _)| *side != Side::Taken).map(|(_, text)| text.as_str()).collect();
        // with nothing left of it in the file, only its line says where it was
        let start = match piece.at {
            Some(at) if lines.get(at.saturating_sub(1)..).is_some_and(|l| l.starts_with(&stands)) => {
                at.saturating_sub(1)
            }
            _ if stands.is_empty() => return None,
            _ => {
                let after = piece
                    .after
                    .as_deref()
                    .and_then(|a| lines.iter().skip(next).position(|l| l.trim() == a.trim()).map(|i| next + i + 1));
                only_place(&lines, &stands, after.unwrap_or(next))?
            }
        };
        before.extend(lines.get(next..start)?);
        let mut at = start;
        let mut region: Option<Hunk> = None;
        for (side, text) in &piece.lines {
            if *side == Side::Both {
                hunks.extend(region.take());
                before.push(text);
                at += 1;
                continue;
            }
            // as `git diff -U0` counts: a side with no lines is at the line before
            let h = region.get_or_insert(Hunk {
                old_start: count(before.len()),
                old_lines: 0,
                new_start: count(at),
                new_lines: 0,
            });
            if *side == Side::Added {
                h.new_start += u64::from(h.new_lines == 0);
                h.new_lines += 1;
                at += 1;
            } else {
                h.old_start += u64::from(h.old_lines == 0);
                h.old_lines += 1;
                before.push(text);
            }
        }
        hunks.extend(region);
        next = at;
    }
    before.extend(lines.get(next..)?);
    let mut before = before.join("\n");
    if !before.is_empty() {
        before.push('\n');
    }
    Some(Placed { hunks, before })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(at: Option<usize>, lines: &str) -> Piece {
        Piece { at, after: None, lines: lines.lines().filter_map(line).collect() }
    }

    fn hunk(old_start: u64, old_lines: u64, new_start: u64, new_lines: u64) -> Hunk {
        Hunk { old_start, old_lines, new_start, new_lines }
    }

    #[test]
    fn a_change_is_found_as_git_counts_it() {
        let now = "a\nB\nB2\nc\nd\nf\n";
        let pieces = [piece(Some(1), " a\n-b\n+B\n+B2\n c"), piece(Some(5), " d\n-e\n f")];
        let found = placed(now, &pieces).unwrap();
        assert_eq!(found.before, "a\nb\nc\nd\ne\nf\n");
        assert_eq!(found.hunks, [hunk(2, 1, 2, 2), hunk(5, 1, 5, 0)]);
        let added = placed("a\nx\nb\n", &[piece(None, " a\n+x\n b")]).unwrap();
        assert_eq!((added.before.as_str(), added.hunks), ("a\nb\n", vec![hunk(1, 0, 2, 1)]));
    }

    #[test]
    fn a_piece_that_stands_nowhere_or_twice_is_not_placed() {
        assert_eq!(placed("a\nb\n", &[piece(None, "-x\n+z")]), None);
        assert_eq!(placed("a\nb\na\n", &[piece(None, "-x\n+a")]), None);
        assert_eq!(placed("a\n", &[piece(None, "-x")]), None);
        // but once after the line it is said to follow
        let after = Piece { after: Some("b".into()), ..piece(None, "-x\n+a") };
        assert_eq!(placed("a\nb\na\n", &[after]).unwrap().before, "a\nb\nx\n");
        // a line that no longer holds it is not believed
        assert_eq!(placed("a\nb\nc\n", &[piece(Some(1), "-x\n+c")]).unwrap().hunks, [hunk(3, 1, 3, 1)]);
    }
}
