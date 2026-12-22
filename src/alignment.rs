//! Blank rows that keep corresponding chunks level across the three panes.

use crate::merge::{MergeModel, lines};

/// The panes, from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Local,
    Base,
    Remote,
}

impl Pane {
    pub const ALL: [Self; 3] = [Self::Local, Self::Base, Self::Remote];
}

/// Blank rows beside a line of one pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Padding {
    /// The zero-based editor line that the rows stand beside.
    pub line: usize,
    /// Whether they stand above that line rather than below it.
    pub above: bool,
    pub rows: usize,
    /// The chunk that they fill up, or `None` at the end of the file.
    pub chunk: Option<usize>,
}

/// The paddings of each pane, in the order of [`Pane::ALL`].
///
/// `texts` are the texts that the panes show, in the same order. Every chunk
/// then takes as many rows in each pane as in the pane where it is longest,
/// and all panes have equally many rows. Assumes that lines do not wrap.
pub fn align(model: &MergeModel, texts: [&str; 3]) -> [Vec<Padding>; 3] {
    // An editor shows one line more than the model after a final newline, and
    // for an empty text.
    let model_lines = texts.map(|text| lines(text).len());
    let editor_lines = texts.map(|text| text.matches('\n').count() + 1);
    let extra: [usize; 3] = std::array::from_fn(|i| editor_lines[i] - model_lines[i]);
    let most_extra = extra.into_iter().max().unwrap_or(0);

    let mut paddings = [const { Vec::new() }; 3];
    for (index, chunk) in model.chunks().iter().enumerate() {
        let ranges = Pane::ALL.map(|pane| chunk.range(pane));
        let rows = ranges.iter().map(|range| range.len()).max().unwrap_or(0);
        for i in 0..3 {
            let line = ranges[i].end;
            let above = line < editor_lines[i];
            paddings[i].push(Padding {
                line: if above { line } else { line - 1 },
                above,
                rows: rows - ranges[i].len(),
                chunk: Some(index),
            });
        }
    }
    for i in 0..3 {
        paddings[i].push(Padding {
            line: editor_lines[i] - 1,
            above: false,
            rows: most_extra - extra[i],
            chunk: None,
        });
        paddings[i].retain(|padding| padding.rows > 0);
    }
    paddings
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lay a pane out as the editor does: `Some(line)` or `None` for a blank row.
    fn rows(text: &str, paddings: &[Padding]) -> Vec<Option<usize>> {
        let count = text.matches('\n').count() + 1;
        let blank = |line, above| {
            let beside = paddings
                .iter()
                .filter(move |p| p.line == line && p.above == above);
            std::iter::repeat_n(None, beside.map(|p| p.rows).sum())
        };
        assert!(paddings.iter().all(|p| p.line < count), "{paddings:?}");
        (0..count)
            .flat_map(|line| {
                blank(line, true)
                    .chain([Some(line)])
                    .chain(blank(line, false))
            })
            .collect()
    }

    #[track_caller]
    fn check(base: Option<&str>, local: &str, remote: &str) {
        let model = MergeModel::new(base, local, remote);
        let texts = [local, base.unwrap_or(""), remote];
        let paddings = align(&model, texts);
        let rows: [_; 3] = std::array::from_fn(|i| rows(texts[i], &paddings[i]));
        let context = format!("{texts:?} {model:?} {paddings:?}");
        assert_eq!(rows[0].len(), rows[1].len(), "{context}");
        assert_eq!(rows[0].len(), rows[2].len(), "{context}");

        let mut top = 0;
        for chunk in model.chunks() {
            let ranges = Pane::ALL.map(|pane| chunk.range(pane));
            let height = ranges.iter().map(|r| r.len()).max().unwrap();
            for (rows, range) in rows.iter().zip(ranges) {
                // The chunk's lines come first in its rows, then blank ones.
                let expected = range.clone().map(Some).chain(std::iter::repeat(None));
                assert!(
                    rows[top..top + height]
                        .iter()
                        .copied()
                        .eq(expected.take(height)),
                    "{context}"
                );
            }
            top += height;
        }
    }

    #[test]
    fn chunks_start_level_in_every_pane() {
        let base = "a\nb\nc\nd\n";
        check(Some(base), base, base);
        check(Some(base), "a\nX\nY\nZ\nc\nd\n", "a\nb\nc\n");
        check(Some(base), "a\nd\n", "0\na\nb\nc\nd\n1\n");
        check(Some(base), "a\nb\nc\nd", "a\nb\nc\nd\ne");
        check(Some(base), "", "");
        check(Some(""), "", "a");
        check(None, "a\nL\nc", "a\nR\nR\nc\n");
        check(None, "", "");
        check(None, "a", "b");
    }

    #[test]
    fn generated_texts_align() {
        let mut seed = 0x2545_f491_u32;
        let mut next = |below: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % below
        };
        for _ in 0..20_000 {
            let mut text = || {
                let count = next(8);
                let mut text: String = (0..count)
                    .map(|_| ["a\n", "b\n", "c\r\n"][next(3) as usize])
                    .collect();
                if next(3) == 0 {
                    text.push('a');
                }
                text
            };
            let (base, local, remote) = (text(), text(), text());
            check(Some(&base), &local, &remote);
            check(None, &local, &remote);
        }
    }
}
