//! The merge model: a diff3-style split of three texts into chunks.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, Hunk, InternedInput};

use crate::alignment::Pane;

/// How the two sides of a chunk relate to the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChunkKind {
    Unchanged,
    /// Changed in LOCAL only.
    LeftOnly,
    /// Changed in REMOTE only.
    RightOnly,
    /// Changed identically on both sides.
    BothSame,
    /// Changed differently on both sides.
    Conflict,
}

/// What a changed chunk does to the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    Added,
    Deleted,
    Modified,
    Conflict,
}

/// Zero-based line ranges that correspond across the three texts.
///
/// A line includes its terminator, so CRLF against LF, or a missing final
/// newline, is a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub kind: ChunkKind,
    pub base: Range<usize>,
    pub local: Range<usize>,
    pub remote: Range<usize>,
}

impl Chunk {
    pub fn range(&self, pane: Pane) -> Range<usize> {
        match pane {
            Pane::Local => self.local.clone(),
            Pane::Base => self.base.clone(),
            Pane::Remote => self.remote.clone(),
        }
    }

    /// The change to highlight in `pane`, if any: changes show in the center
    /// and on the sides that made them.
    pub fn change_in(&self, pane: Pane) -> Option<Change> {
        let (shown, side) = match self.kind {
            ChunkKind::Unchanged => return None,
            ChunkKind::Conflict => return Some(Change::Conflict),
            ChunkKind::LeftOnly => (pane != Pane::Remote, &self.local),
            ChunkKind::RightOnly => (pane != Pane::Local, &self.remote),
            ChunkKind::BothSame => (true, &self.local),
        };
        let change = if self.base.is_empty() {
            Change::Added
        } else if side.is_empty() {
            Change::Deleted
        } else {
            Change::Modified
        };
        shown.then_some(change)
    }
}

/// The chunks of a merge, in order. They tile all three texts.
///
/// Without a common base every base range is empty and the merge is two-way:
/// lines on which the sides agree are `Unchanged`, and every difference is a
/// `Conflict`, since nothing tells which side changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeModel {
    chunks: Vec<Chunk>,
}

impl MergeModel {
    pub fn new(base: Option<&str>, local: &str, remote: &str) -> Self {
        Self {
            chunks: match base {
                Some(base) => three_way(base, local, remote),
                None => two_way(local, remote),
            },
        }
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    /// Changes that do not conflict.
    pub fn change_count(&self) -> usize {
        self.count(|kind| !matches!(kind, ChunkKind::Unchanged | ChunkKind::Conflict))
    }

    pub fn conflict_count(&self) -> usize {
        self.count(|kind| kind == ChunkKind::Conflict)
    }

    fn count(&self, matches: impl Fn(ChunkKind) -> bool) -> usize {
        self.chunks.iter().filter(|c| matches(c.kind)).count()
    }
}

/// Split into lines as the diff does: terminators kept, only `\n` ends a line.
pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

fn hunks(before: &str, after: &str) -> Vec<Hunk> {
    let input = InternedInput::new(before, after);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks().collect()
}

fn three_way(base: &str, local: &str, remote: &str) -> Vec<Chunk> {
    let mut left = hunks(base, local).into_iter().peekable();
    let mut right = hunks(base, remote).into_iter().peekable();
    let (base, local, remote) = (lines(base), lines(local), lines(remote));

    let mut chunks = Vec::new();
    // The first line of each text that no chunk covers yet.
    let (mut b, mut l, mut r) = (0, 0, 0);
    while let Some(start) = [left.peek(), right.peek()]
        .into_iter()
        .flatten()
        .map(|hunk| hunk.before.start)
        .min()
    {
        push_unchanged(&mut chunks, start as usize - b, &mut b, &mut l, &mut r);

        // Hunks that overlap or touch form one chunk, as in Git and diff3:
        // with no unchanged line between them, their order would be a guess.
        let mut end = start;
        // How many lines each side gains over the base within the chunk.
        let (mut l_gain, mut r_gain) = (0, 0);
        loop {
            let (hunk, gain) = if let Some(hunk) = left.next_if(|h| h.before.start <= end) {
                (hunk, &mut l_gain)
            } else if let Some(hunk) = right.next_if(|h| h.before.start <= end) {
                (hunk, &mut r_gain)
            } else {
                break;
            };
            end = end.max(hunk.before.end);
            *gain += hunk.after.len() as isize - hunk.before.len() as isize;
        }

        let b_end = end as usize;
        let l_end = (l + b_end - b).strict_add_signed(l_gain);
        let r_end = (r + b_end - b).strict_add_signed(r_gain);
        chunks.push(Chunk {
            kind: classify(&base[b..b_end], &local[l..l_end], &remote[r..r_end]),
            base: b..b_end,
            local: l..l_end,
            remote: r..r_end,
        });
        (b, l, r) = (b_end, l_end, r_end);
    }
    push_unchanged(&mut chunks, base.len() - b, &mut b, &mut l, &mut r);
    chunks
}

fn classify(base: &[&str], local: &[&str], remote: &[&str]) -> ChunkKind {
    match (local == base, remote == base) {
        (true, true) => ChunkKind::Unchanged,
        (false, true) => ChunkKind::LeftOnly,
        (true, false) => ChunkKind::RightOnly,
        (false, false) if local == remote => ChunkKind::BothSame,
        (false, false) => ChunkKind::Conflict,
    }
}

fn push_unchanged(
    chunks: &mut Vec<Chunk>,
    len: usize,
    b: &mut usize,
    l: &mut usize,
    r: &mut usize,
) {
    if len == 0 {
        return;
    }
    let take = |position: &mut usize| {
        let start = *position;
        *position += len;
        start..*position
    };
    chunks.push(Chunk {
        kind: ChunkKind::Unchanged,
        base: take(b),
        local: take(l),
        remote: take(r),
    });
}

fn two_way(local: &str, remote: &str) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut push = |kind, local: Range<usize>, remote: Range<usize>| {
        if !(local.is_empty() && remote.is_empty()) {
            chunks.push(Chunk {
                kind,
                base: 0..0,
                local,
                remote,
            });
        }
    };
    let (mut l, mut r) = (0, 0);
    for hunk in hunks(local, remote) {
        let (l_start, l_end) = (hunk.before.start as usize, hunk.before.end as usize);
        let (r_start, r_end) = (hunk.after.start as usize, hunk.after.end as usize);
        push(ChunkKind::Unchanged, l..l_start, r..r_start);
        push(ChunkKind::Conflict, l_start..l_end, r_start..r_end);
        (l, r) = (l_end, r_end);
    }
    push(
        ChunkKind::Unchanged,
        l..lines(local).len(),
        r..lines(remote).len(),
    );
    chunks
}

#[cfg(test)]
mod tests {
    use super::{ChunkKind::*, *};

    /// Kind, base, local, remote.
    type Row = (ChunkKind, Range<usize>, Range<usize>, Range<usize>);

    /// Build the model, check its invariants, and return its chunks.
    #[track_caller]
    fn chunks(base: Option<&str>, local: &str, remote: &str) -> Vec<Row> {
        let model = MergeModel::new(base, local, remote);
        check(&model, base, local, remote);
        let tuple = |c: &Chunk| (c.kind, c.base.clone(), c.local.clone(), c.remote.clone());
        model.chunks().iter().map(tuple).collect()
    }

    /// The chunks tile all three texts, and each kind is true of its lines.
    #[track_caller]
    fn check(model: &MergeModel, base: Option<&str>, local: &str, remote: &str) {
        let context = format!("{base:?} {local:?} {remote:?} {model:?}");
        let texts = [lines(base.unwrap_or("")), lines(local), lines(remote)];
        let mut position = [0; 3];
        for chunk in model.chunks() {
            let ranges = [&chunk.base, &chunk.local, &chunk.remote];
            for (position, range) in position.iter_mut().zip(ranges) {
                assert_eq!(*position, range.start, "gap or overlap: {context}");
                assert!(range.start <= range.end, "{context}");
                *position = range.end;
            }
            assert!(ranges.iter().any(|r| !r.is_empty()), "empty: {context}");
            let [b, l, r] = std::array::from_fn(|i| &texts[i][ranges[i].clone()]);
            let true_kind = match base {
                Some(_) => classify(b, l, r),
                None if l == r => Unchanged,
                None => Conflict,
            };
            assert_eq!(chunk.kind, true_kind, "{context}");
        }
        assert_eq!(position, texts.map(|t| t.len()), "not covered: {context}");
    }

    const BASE: &str = "a\nb\nc\nd\ne\n";

    #[test]
    fn identical_texts_are_one_unchanged_chunk() {
        assert_eq!(
            chunks(Some(BASE), BASE, BASE),
            [(Unchanged, 0..5, 0..5, 0..5)]
        );
    }

    #[test]
    fn insertion() {
        assert_eq!(
            chunks(Some(BASE), "a\nb\nX\nY\nc\nd\ne\n", BASE),
            [
                (Unchanged, 0..2, 0..2, 0..2),
                (LeftOnly, 2..2, 2..4, 2..2),
                (Unchanged, 2..5, 4..7, 2..5),
            ]
        );
    }

    #[test]
    fn deletion() {
        assert_eq!(
            chunks(Some(BASE), BASE, "a\nd\ne\n"),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (RightOnly, 1..3, 1..3, 1..1),
                (Unchanged, 3..5, 3..5, 1..3),
            ]
        );
    }

    #[test]
    fn modifications_on_each_side() {
        assert_eq!(
            chunks(Some(BASE), "a\nB\nc\nd\ne\n", "a\nb\nc\nD\nD2\ne\n"),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (LeftOnly, 1..2, 1..2, 1..2),
                (Unchanged, 2..3, 2..3, 2..3),
                (RightOnly, 3..4, 3..4, 3..5),
                (Unchanged, 4..5, 4..5, 5..6),
            ]
        );
    }

    #[test]
    fn adjacent_edits_conflict() {
        assert_eq!(
            chunks(Some(BASE), "a\nB\nc\nd\ne\n", "a\nb\nC\nd\ne\n"),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (Conflict, 1..3, 1..3, 1..3),
                (Unchanged, 3..5, 3..5, 3..5),
            ]
        );
    }

    #[test]
    fn identical_edits() {
        let both = "a\nb\nX\nd\ne\n";
        assert_eq!(
            chunks(Some(BASE), both, both),
            [
                (Unchanged, 0..2, 0..2, 0..2),
                (BothSame, 2..3, 2..3, 2..3),
                (Unchanged, 3..5, 3..5, 3..5),
            ]
        );
    }

    #[test]
    fn overlapping_edits_conflict_over_their_union() {
        // LOCAL rewrites b-c, REMOTE rewrites c-d and is one line longer.
        assert_eq!(
            chunks(Some(BASE), "a\nX\nY\nd\ne\n", "a\nb\n1\n2\n3\ne\n"),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (Conflict, 1..4, 1..4, 1..5),
                (Unchanged, 4..5, 4..5, 5..6),
            ]
        );
    }

    #[test]
    fn several_edits_of_one_side_join_across_a_long_edit_of_the_other() {
        assert_eq!(
            chunks(Some(BASE), "A\nb\nC\nd\ne\n", "1\n2\n3\nd\ne\n"),
            [(Conflict, 0..3, 0..3, 0..3), (Unchanged, 3..5, 3..5, 3..5)]
        );
    }

    #[test]
    fn insertions_at_the_same_place_conflict() {
        assert_eq!(
            chunks(Some("a\nb\n"), "a\nL\nb\n", "a\nR\nR\nb\n"),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (Conflict, 1..1, 1..2, 1..3),
                (Unchanged, 1..2, 2..3, 3..4),
            ]
        );
    }

    #[test]
    fn edits_at_the_start_and_end() {
        assert_eq!(
            chunks(Some(BASE), "0\na\nb\nc\nd\ne\n", "a\nb\nc\nd\n"),
            [
                (LeftOnly, 0..0, 0..1, 0..0),
                (Unchanged, 0..4, 1..5, 0..4),
                (RightOnly, 4..5, 5..6, 4..4),
            ]
        );
    }

    #[test]
    fn empty_files() {
        assert_eq!(chunks(Some(""), "", ""), []);
        assert_eq!(chunks(None, "", ""), []);
        assert_eq!(chunks(Some("a\n"), "", ""), [(BothSame, 0..1, 0..0, 0..0)]);
        assert_eq!(
            chunks(Some("a\n"), "", "b\n"),
            [(Conflict, 0..1, 0..0, 0..1)]
        );
        assert_eq!(
            chunks(Some("a\n"), "a\n", ""),
            [(RightOnly, 0..1, 0..1, 0..0)]
        );
    }

    #[test]
    fn a_missing_final_newline_is_a_change() {
        assert_eq!(
            chunks(Some("a\nb\n"), "a\nb", "a\nb\n"),
            [(Unchanged, 0..1, 0..1, 0..1), (LeftOnly, 1..2, 1..2, 1..2)]
        );
        assert_eq!(
            chunks(Some("a\nb"), "a\nb", "a\nb"),
            [(Unchanged, 0..2, 0..2, 0..2)]
        );
    }

    #[test]
    fn crlf_lines_count_once_and_differ_from_lf() {
        let crlf = "a\r\nb\r\nc\r\n";
        assert_eq!(
            chunks(Some(crlf), "a\r\nB\r\nc\r\n", crlf),
            [
                (Unchanged, 0..1, 0..1, 0..1),
                (LeftOnly, 1..2, 1..2, 1..2),
                (Unchanged, 2..3, 2..3, 2..3),
            ]
        );
        assert_eq!(
            chunks(Some("a\nb\nc\n"), crlf, "a\nb\nc\n"),
            [(LeftOnly, 0..3, 0..3, 0..3)]
        );
    }

    #[test]
    fn without_a_base_differences_conflict_and_agreement_is_unchanged() {
        assert_eq!(
            chunks(None, "a\nL\nc\n", "a\nR\nR\nc\nd\n"),
            [
                (Unchanged, 0..0, 0..1, 0..1),
                (Conflict, 0..0, 1..2, 1..3),
                (Unchanged, 0..0, 2..3, 3..4),
                (Conflict, 0..0, 3..3, 4..5),
            ]
        );
    }

    #[test]
    fn changes_show_in_the_center_and_on_the_sides_that_made_them() {
        // LOCAL adds a line, REMOTE deletes one, both modify one, one conflicts.
        let model = MergeModel::new(
            Some("1\n2\n3\n4\n5\n6\n7\n8\n"),
            "1\n+\n2\n3\n4\nM\n6\nL\n8\n",
            "1\n2\n4\nM\n6\nR\n8\n",
        );
        let shown: Vec<_> = model
            .chunks()
            .iter()
            .filter(|chunk| chunk.kind != Unchanged)
            .map(|chunk| Pane::ALL.map(|pane| chunk.change_in(pane)))
            .collect();
        let (added, deleted) = (Some(Change::Added), Some(Change::Deleted));
        assert_eq!(
            shown,
            [
                [added, added, None],
                [None, deleted, deleted],
                [Some(Change::Modified); 3],
                [Some(Change::Conflict); 3],
            ]
        );
    }

    #[test]
    fn counts() {
        let model = MergeModel::new(
            Some("1\n2\n3\n4\n5\n6\n7\n"),
            "L\n2\nB\n4\nL\n6\n7\n",
            "1\n2\nB\n4\nR\n6\nR\n",
        );
        assert_eq!((model.change_count(), model.conflict_count()), (3, 1));
    }

    /// Many small texts over a tiny alphabet, which forces repeated lines,
    /// ambiguous hunks and every kind of overlap.
    #[test]
    fn generated_texts_keep_the_invariants() {
        let mut seed = 0x9e37_79b9_u32;
        let mut next = |below: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % below
        };
        for _ in 0..20_000 {
            let mut text = || {
                let count = next(9);
                let mut text: String = (0..count)
                    .map(|_| ["a\n", "b\n", "c\n", "\n", "a\r\n"][next(5) as usize])
                    .collect();
                if next(4) == 0 {
                    text.push('a');
                }
                text
            };
            let (base, local, remote) = (text(), text(), text());
            chunks(Some(&base), &local, &remote);
            chunks(None, &local, &remote);
        }
    }
}
