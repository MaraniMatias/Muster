//! Coordinates of one complete, parsed patch. Only an active gesture or draft
//! needs the source map; the diff widget owns layout and text selection.
use gpui_kit::component::diff::{DiffLinePosition, DiffLineRange, DiffSide};
use muster_core::navigation::DiffOrigin;
use muster_core::review::{review_rows, ReviewSide, MAX_NOTE_CODE_BYTES};

use crate::app::TerminalWindow;

pub(crate) const CHANGED: &str =
    "The diff changed. Copy your draft or reopen the original comparison.";
pub(crate) const GAP: &str = "Choose loaded lines in the same hunk.";
pub(crate) const OTHER_SIDE: &str =
    "Choose one side. Click + on a removed line to use the old code.";
const TOO_LONG: &str = "A review note cannot anchor more than 8 KiB of code.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Span {
    pub side: ReviewSide,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn range(self, path: &str) -> DiffLineRange {
        super::review_note_range(path, self.side, self.start, self.end)
    }

    pub fn line(self, edge: Edge) -> usize {
        match edge {
            Edge::Start => self.start,
            Edge::End => self.end,
        }
    }
}

struct Row {
    hunk: usize,
    old: Option<usize>,
    new: Option<usize>,
    text: String,
}

impl Row {
    fn number(&self, side: ReviewSide) -> Option<usize> {
        match side {
            ReviewSide::Old => self.old,
            ReviewSide::New => self.new,
        }
    }
}

pub(crate) struct Source {
    pub checkout: String,
    pub path: String,
    revision: String,
    requested: DiffOrigin,
    origin: DiffOrigin,
    rows: Vec<Row>,
    // Sparse hunk coordinates: a source number isn't a displayed row index.
    by_side: [Vec<usize>; 2],
}

impl Source {
    fn patch<'a>(
        app: &'a TerminalWindow,
        path: &str,
    ) -> Option<(&'a str, &'a muster_core::navigation::FileDiff)> {
        let pane = &app.diff_pane;
        let owner @ (checkout, selected) = pane.open_diff.as_ref()?;
        let key = (checkout.clone(), path.to_owned());
        let diff = app.files_panel.git_diff.get(&key)?;
        if app.navigation.active_checkout.as_ref() != Some(checkout)
            || selected.as_ref().is_some_and(|p| p != path)
            || !pane
                .diff_view
                .as_ref()?
                .shows_patch(owner, path, &diff.revision)
            || diff.is_binary
            || diff.too_large
            || diff.patch.is_empty()
            || diff.symlink_target.is_some()
            || app.files_panel.git_diff_errors.contains_key(&key)
        {
            return None;
        }
        Some((checkout, diff))
    }

    pub fn load(app: &TerminalWindow, path: &str) -> Option<Self> {
        let (checkout, diff) = Self::patch(app, path)?;
        let (rows, by_side) = Self::parse(&diff.patch);
        Some(Self {
            checkout: checkout.to_owned(),
            path: path.into(),
            revision: diff.revision.clone(),
            requested: app.diff_pane.diff_origin.clone(),
            origin: app.effective_origin(checkout),
            rows,
            by_side,
        })
    }

    fn parse(patch: &str) -> (Vec<Row>, [Vec<usize>; 2]) {
        let mut rows = Vec::new();
        let mut old = Vec::new();
        let mut new = Vec::new();
        for row in review_rows(patch) {
            if row.old.is_some() {
                old.push(rows.len());
            }
            if row.new.is_some() {
                new.push(rows.len());
            }
            rows.push(Row {
                hunk: row.hunk,
                old: row.old,
                new: row.new,
                text: row.text.into(),
            });
        }
        (rows, [old, new])
    }

    pub fn current(&self, app: &TerminalWindow) -> bool {
        Self::patch(app, &self.path).is_some_and(|(checkout, diff)| {
            self.checkout == checkout
                && self.revision == diff.revision
                && self.requested == app.diff_pane.diff_origin
                && self.origin == app.effective_origin(checkout)
        })
    }

    fn index(&self, side: ReviewSide, line: usize) -> Result<usize, &'static str> {
        let positions = &self.by_side[usize::from(side == ReviewSide::New)];
        positions
            .binary_search_by_key(&Some(line), |&index| self.rows[index].number(side))
            .map(|i| positions[i])
            .map_err(|_| GAP)
    }

    pub fn locate(&self, pos: &DiffLinePosition) -> Result<usize, &'static str> {
        if pos.path().as_str() != self.path {
            return Err("A comment cannot span files.");
        }
        let side = match pos.side() {
            DiffSide::Original => ReviewSide::Old,
            DiffSide::Modified => ReviewSide::New,
        };
        self.index(side, pos.line())
    }

    /// Context is rendered at its new number even when the note is on the old side.
    pub fn position(&self, index: usize) -> Option<DiffLinePosition> {
        let row = self.rows.get(index)?;
        let (side, line) = if let Some(new) = row.new {
            (DiffSide::Modified, new)
        } else {
            (DiffSide::Original, row.old?)
        };
        Some(DiffLinePosition::new(self.path.clone(), side, line))
    }

    pub fn handle(&self, span: Span, edge: Edge) -> Option<DiffLinePosition> {
        self.position(self.index(span.side, span.line(edge)).ok()?)
    }

    /// Compare patch rows, not old and new line numbers. An exact midpoint
    /// moves the start; a click below a single line extends its end.
    pub fn edge_at(&self, span: Span, row: usize) -> Edge {
        match (
            self.index(span.side, span.start),
            self.index(span.side, span.end),
        ) {
            (Ok(start), Ok(end)) if row > end || row.abs_diff(end) < row.abs_diff(start) => {
                Edge::End
            }
            _ => Edge::Start,
        }
    }

    pub fn between(&self, a: usize, b: usize) -> Result<Span, &'static str> {
        let first = self.rows.get(a.min(b)).ok_or(GAP)?;
        let last = self.rows.get(a.max(b)).ok_or(GAP)?;
        let side = if first.new.is_none() || last.new.is_none() {
            ReviewSide::Old
        } else {
            ReviewSide::New
        };
        self.checked(Span {
            side,
            start: first.number(side).ok_or(OTHER_SIDE)?,
            end: last.number(side).ok_or(OTHER_SIDE)?,
        })
    }

    pub fn step(&self, span: Span, edge: Edge, delta: isize) -> Result<Span, &'static str> {
        let from = self.index(span.side, span.line(edge))?;
        self.resize(span, edge, from.checked_add_signed(delta).ok_or(GAP)?)
    }

    /// Only an explicit + on a deletion may retarget an existing draft.
    /// Handles, edge scrolling, shortcuts and step buttons stay on their side.
    pub fn click(&self, span: Span, target: usize) -> Result<Span, &'static str> {
        let edge = self.edge_at(span, target);
        let row = self.rows.get(target).ok_or(GAP)?;
        let fixed = self.index(span.side, span.end)?;
        if row.hunk != self.rows[fixed].hunk {
            return Err(GAP);
        }
        // Explicitly moving the start onto a deletion picks the removed block
        // above the addition. Never infer old numbers from the new numbering.
        if edge == Edge::Start
            && span.side == ReviewSide::New
            && row.new.is_none()
            && target < fixed
        {
            let end = self.rows[target..=fixed]
                .iter()
                .take_while(|r| r.new.is_none())
                .last()
                .and_then(|r| r.old)
                .ok_or(OTHER_SIDE)?;
            return self.checked(Span {
                side: ReviewSide::Old,
                start: row.old.ok_or(GAP)?,
                end,
            });
        }
        self.resize(span, edge, target)
    }

    pub fn resize(&self, span: Span, edge: Edge, target: usize) -> Result<Span, &'static str> {
        let row = self.rows.get(target).ok_or(GAP)?;
        let from = self.index(span.side, span.line(edge))?;
        if row.hunk != self.rows[from].hunk {
            return Err(GAP);
        }
        let line = row.number(span.side).ok_or(OTHER_SIDE)?;
        let next = match edge {
            Edge::Start => Span {
                start: line,
                ..span
            },
            Edge::End => Span { end: line, ..span },
        };
        self.checked(next)
    }

    fn checked(&self, span: Span) -> Result<Span, &'static str> {
        self.slice(span).map(|_| span)
    }

    fn slice(&self, span: Span) -> Result<&[Row], &'static str> {
        if span.start == 0 || span.end == 0 {
            return Err(GAP);
        }
        if span.start > span.end {
            return Err("The start cannot be after the end.");
        }
        let a = self.index(span.side, span.start)?;
        let b = self.index(span.side, span.end)?;
        let rows = self.rows.get(a..=b).ok_or(GAP)?;
        if self.rows[a].hunk != self.rows[b].hunk {
            return Err(GAP);
        }
        let mut bytes = b - a;
        for (i, row) in rows.iter().enumerate() {
            if row.number(span.side).ok_or(OTHER_SIDE)? != span.start + i {
                return Err(GAP);
            }
            bytes += row.text.len();
            if bytes > MAX_NOTE_CODE_BYTES {
                return Err(TOO_LONG);
            }
        }
        Ok(rows)
    }

    pub fn matches(&self, span: Span, code: &str) -> bool {
        self.slice(span).is_ok_and(|rows| {
            rows.iter()
                .map(|row| row.text.as_str())
                .eq(code.split('\n'))
        })
    }

    pub fn code(&self, span: Span) -> Result<String, &'static str> {
        Ok(self
            .slice(span)?
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(patch: &str) -> Source {
        let (rows, by_side) = Source::parse(patch);
        Source {
            checkout: "checkout".into(),
            path: "x".into(),
            revision: "rev".into(),
            requested: DiffOrigin::WorkingTree,
            origin: DiffOrigin::WorkingTree,
            rows,
            by_side,
        }
    }

    #[test]
    fn removed_lines_and_context_use_their_actual_side_and_number() {
        let source = source("@@ -1,5 +1,4 @@\n one\n two\n-three\n-four\n+THREE\n same");
        let new = source.between(4, 4).unwrap();
        assert_eq!(source.resize(new, Edge::Start, 2), Err(OTHER_SIDE));
        let old = source.click(new, 2).unwrap();
        assert_eq!(
            old,
            Span {
                side: ReviewSide::Old,
                start: 3,
                end: 4
            }
        );
        assert_eq!(source.code(old).unwrap(), "three\nfour");
        assert_eq!(source.between(3, 0).unwrap().side, ReviewSide::Old);
        assert_eq!(source.between(2, 4), Err(OTHER_SIDE));
        assert_eq!(source.between(0, 5), Err(OTHER_SIDE));
        assert_eq!(
            source.locate(&DiffLinePosition::new("other", DiffSide::Modified, 3)),
            Err("A comment cannot span files.")
        );
        let context = Span {
            side: ReviewSide::Old,
            start: 5,
            end: 5,
        };
        assert_eq!(source.handle(context, Edge::Start).unwrap().line(), 4);
        assert_eq!(source.code(context).unwrap(), "same");
    }

    #[test]
    fn interior_targets_choose_the_nearer_end_in_patch_order() {
        let source =
            source("@@ -1,6 +1,5 @@\n-old one\n-old two\n+new one\n two\n three\n four\n five");
        let span = source.between(2, 6).unwrap();
        for (index, edge) in [
            (1, Edge::Start),
            (2, Edge::Start),
            (3, Edge::Start),
            (4, Edge::Start),
            (5, Edge::End),
            (6, Edge::End),
        ] {
            assert_eq!(source.edge_at(span, index), edge);
        }
        let single = source.between(4, 4).unwrap();
        assert_eq!(source.click(single, 6), Ok(source.between(4, 6).unwrap()));
        assert_eq!(source.click(single, 3), Ok(source.between(3, 4).unwrap()));
        let old = Span {
            side: ReviewSide::Old,
            start: 3,
            end: 5,
        };
        assert_eq!(source.edge_at(old, 5), Edge::End);
        assert_eq!(source.step(old, Edge::End, 1).unwrap().end, 6);
        assert_eq!(source.step(old, Edge::Start, -1), Err(OTHER_SIDE));
        assert_eq!(source.step(span, Edge::Start, -1), Err(OTHER_SIDE));
        assert!(source.resize(old, Edge::Start, 6).is_err());
        assert_eq!(source.resize(old, Edge::End, 3).unwrap().end, 3);
    }

    #[test]
    fn a_range_never_reaches_over_the_gap_into_the_next_hunk() {
        let separate = source("@@ -3 +4 @@\n-old 3\n+new 4\n@@ -5 +7 @@\n-old 5\n+new 7");
        assert_eq!(separate.between(0, 2), Err(GAP));
        assert_eq!(separate.between(3, 1), Err(GAP));
        let adjacent = source("@@ -1 +1 @@\n one\n@@ -2 +2 @@\n two");
        assert_eq!(adjacent.between(0, 1), Err(GAP));
        assert_eq!(
            adjacent.step(adjacent.between(0, 0).unwrap(), Edge::End, 1),
            Err(GAP)
        );
        assert_eq!(
            adjacent.step(adjacent.between(1, 1).unwrap(), Edge::Start, -1),
            Err(GAP)
        );
    }

    #[test]
    fn reverse_and_resize_respect_utf8_byte_limits_and_missing_lines() {
        let patch = format!("@@ -0,0 +1,3 @@\n+a\n+{}\n+b", "β".repeat(4095));
        let source = source(&patch);
        let span = source.between(1, 0).unwrap();
        assert_eq!(source.code(span).unwrap().len(), MAX_NOTE_CODE_BYTES);
        assert_eq!(source.step(span, Edge::End, 1), Err(TOO_LONG));
        assert_eq!(source.step(span, Edge::Start, -1), Err(GAP));
        assert_eq!(
            source.step(span, Edge::Start, 1).unwrap(),
            source.between(1, 1).unwrap()
        );
    }
}
