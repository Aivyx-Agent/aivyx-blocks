//! The strips in order around now.

use crate::strip::{Id, Kind, State, Strip};

/// Rows kept unfolded below the line.
const KEEP: usize = 8;

#[derive(Debug, Clone)]
struct Entry {
    strip: Strip,
    /// When it left the upper side: higher is more recent.
    crossed: u64,
}

/// All strips, and which one is open.
#[derive(Debug, Clone, Default)]
pub struct Line {
    entries: Vec<Entry>,
    crossings: u64,
    /// The operator's choice. Without one, the oldest held strip is open.
    chosen: Option<Id>,
    unfolded: Option<Id>,
}

/// Finished strips shown as one row.
#[derive(Debug, Clone, PartialEq)]
pub struct Fold<'a> {
    /// The oldest strip's id. It stays the same while the fold grows.
    pub id: Id,
    /// Newest first.
    pub strips: Vec<&'a Strip>,
}

impl Fold<'_> {
    pub fn title(&self) -> String {
        let phase = self.strips[0].phase.as_deref();
        let same = self.strips.iter().all(|s| s.phase.as_deref() == phase);
        match phase {
            Some(p) if same => p.to_string(),
            _ if self.strips.iter().all(|s| s.kind == Kind::Read) => {
                format!("{} files read", self.strips.len())
            }
            _ => format!("{} earlier steps", self.strips.len()),
        }
    }
}

/// One row below the line.
#[derive(Debug, Clone, PartialEq)]
pub enum Row<'a> {
    Strip(&'a Strip),
    Fold(Fold<'a>),
}

impl Row<'_> {
    pub fn id(&self) -> Id {
        match self {
            Row::Strip(s) => s.id,
            Row::Fold(f) => f.id,
        }
    }
}

impl Line {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a strip, or replaces the one with the same id in its place. A
    /// strip whose state moves it across the line becomes the newest there.
    pub fn put(&mut self, strip: Strip) {
        let i = self.entries.iter().position(|e| e.strip.id == strip.id);
        // An answered strip closes, so the next one waiting can open.
        if self.signable().is_some_and(|s| s.id == strip.id) && strip.state != State::Held {
            self.chosen = None;
        }
        let was_above = i.is_none_or(|i| self.entries[i].strip.state.above());
        let crosses = was_above && !strip.state.above();
        if crosses {
            self.crossings += 1;
        }
        match i {
            Some(i) => {
                if crosses {
                    self.entries[i].crossed = self.crossings;
                }
                self.entries[i].strip = strip;
            }
            None => self.entries.push(Entry {
                strip,
                crossed: self.crossings,
            }),
        }
    }

    pub fn get(&self, id: Id) -> Option<&Strip> {
        self.entries.iter().map(|e| &e.strip).find(|s| s.id == id)
    }

    /// Changes one strip. Does nothing when the id is unknown.
    pub fn update(&mut self, id: Id, change: impl FnOnce(&mut Strip)) {
        if let Some(mut strip) = self.get(id).cloned() {
            change(&mut strip);
            strip.id = id;
            self.put(strip);
        }
    }

    /// Removes a strip that will not happen, such as a cancelled plan.
    pub fn remove(&mut self, id: Id) {
        self.entries.retain(|e| e.strip.id != id);
    }

    /// Planned strips in drawing order: the next one is last, nearest now.
    pub fn planned(&self) -> Vec<&Strip> {
        self.above(State::Planned)
    }

    /// Held strips in drawing order: the oldest is last, resting on the line.
    pub fn held(&self) -> Vec<&Strip> {
        self.above(State::Held)
    }

    fn above(&self, state: State) -> Vec<&Strip> {
        self.entries
            .iter()
            .rev()
            .map(|e| &e.strip)
            .filter(|s| s.state == state)
            .collect()
    }

    /// The open strip: the operator's choice, or else the oldest held one.
    pub fn open(&self) -> Option<&Strip> {
        self.chosen
            .and_then(|id| self.get(id))
            .or_else(|| self.held().last().copied())
    }

    /// The strip a yes or a no would answer: the open one, if it is held.
    ///
    /// Answering one opens the next. Whenever this id changes, ignore keys
    /// for a moment, or a double press answers a strip nobody has read.
    pub fn signable(&self) -> Option<&Strip> {
        self.open().filter(|s| s.state == State::Held)
    }

    /// Opens a strip, or shows the strips in a fold.
    pub fn choose(&mut self, id: Id) {
        let fold = self
            .below()
            .iter()
            .any(|r| matches!(r, Row::Fold(f) if f.id == id));
        if fold {
            self.unfolded = Some(id);
            self.chosen = None;
        } else if self.get(id).is_some() {
            self.chosen = Some(id);
        }
    }

    /// Closes the chosen strip and any fold that was opened.
    pub fn close(&mut self) {
        self.chosen = None;
        self.unfolded = None;
    }

    /// Opens the next held strip after the open one, oldest first, and
    /// starts again after the newest.
    pub fn next_held(&mut self) {
        let held: Vec<Id> = self.held().iter().rev().map(|s| s.id).collect();
        let now = self
            .signable()
            .and_then(|s| held.iter().position(|id| *id == s.id));
        self.chosen = match now {
            Some(i) => held.get((i + 1) % held.len()).copied(),
            None => held.first().copied(),
        };
    }

    /// Every row from top to bottom, for moving up and down.
    pub fn ids(&self) -> Vec<Id> {
        let above = self.planned().into_iter().chain(self.held()).map(|s| s.id);
        above.chain(self.below().iter().map(Row::id)).collect()
    }

    /// The rows below the line, newest first, with finished work folded.
    ///
    /// - Reads next to each other fold once something newer has started.
    /// - Beyond eight rows, every phase before the current one folds, and
    ///   then whatever is still past the eighth row.
    /// - A signed, failed, sent back or running strip never folds, and
    ///   neither does the open one.
    pub fn below(&self) -> Vec<Row<'_>> {
        let mut entries: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| !e.strip.state.above())
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.crossed));
        let strips: Vec<&Strip> = entries.into_iter().map(|e| &e.strip).collect();

        let foldable = |s: &Strip| s.state == State::Done && !s.signed && self.chosen != Some(s.id);
        let reads = |a: &Strip, b: &Strip| {
            a.kind == Kind::Read && b.kind == Kind::Read && a.phase == b.phase
        };
        let newest_read = strips
            .iter()
            .take_while(|s| foldable(s) && s.kind == Kind::Read)
            .count();
        let mut rows: Vec<Row> = strips[..newest_read]
            .iter()
            .copied()
            .map(Row::Strip)
            .collect();
        rows.extend(fold(
            strips[newest_read..].iter().map(|s| vec![*s]).collect(),
            foldable,
            reads,
        ));

        let by_phase = |a: &Strip, b: &Strip| a.phase == b.phase;
        if rows.len() > KEEP {
            let current = strips[0].phase.clone();
            rows = fold(groups(rows), foldable, |a, b| {
                a.phase.is_some() && a.phase != current && by_phase(a, b)
            });
        }
        if rows.len() > KEEP {
            let old = rows.split_off(KEEP);
            rows.extend(fold(groups(old), foldable, by_phase));
        }

        rows.into_iter()
            .flat_map(|r| match r {
                Row::Fold(f) if self.unfolded == Some(f.id) => {
                    f.strips.into_iter().map(Row::Strip).collect()
                }
                r => vec![r],
            })
            .collect()
    }
}

fn groups(rows: Vec<Row<'_>>) -> Vec<Vec<&Strip>> {
    rows.into_iter()
        .map(|r| match r {
            Row::Strip(s) => vec![s],
            Row::Fold(f) => f.strips,
        })
        .collect()
}

/// Joins neighbouring groups while both sides may fold and `joins` agrees.
fn fold<'a>(
    groups: Vec<Vec<&'a Strip>>,
    foldable: impl Fn(&Strip) -> bool,
    joins: impl Fn(&Strip, &Strip) -> bool,
) -> Vec<Row<'a>> {
    let mut out: Vec<Vec<&Strip>> = Vec::new();
    for g in groups {
        match out.last_mut() {
            Some(last)
                if foldable(last[last.len() - 1])
                    && foldable(g[0])
                    && joins(last[last.len() - 1], g[0]) =>
            {
                last.extend(g);
            }
            _ => out.push(g),
        }
    }
    out.into_iter()
        .map(|g| match g[..] {
            [one] => Row::Strip(one),
            _ => Row::Fold(Fold {
                id: g[g.len() - 1].id,
                strips: g,
            }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: Id, state: State, kind: Kind) -> Strip {
        Strip::new(id, state, kind, format!("job {id}"))
    }

    fn ids(v: &[&Strip]) -> Vec<Id> {
        v.iter().map(|s| s.id).collect()
    }

    fn below(l: &Line) -> Vec<Id> {
        l.below().iter().map(Row::id).collect()
    }

    #[test]
    fn order_around_the_line() {
        let mut l = Line::new();
        for id in 1..=4 {
            l.put(s(id, State::Planned, Kind::Edit));
        }
        assert_eq!(ids(&l.planned()), [4, 3, 2, 1]);
        l.update(1, |s| s.state = State::Running);
        l.update(2, |s| s.state = State::Held);
        l.update(3, |s| s.state = State::Held);
        assert_eq!((ids(&l.planned()), ids(&l.held())), (vec![4], vec![3, 2]));
        l.update(3, |s| s.state = State::Running);
        l.update(1, |s| s.state = State::Done);
        assert_eq!(below(&l), [3, 1], "finishing does not move a strip");
        assert_eq!(l.ids(), [4, 2, 3, 1]);
    }

    #[test]
    fn the_oldest_held_strip_opens_and_tab_goes_round() {
        let mut l = Line::new();
        assert!(l.open().is_none());
        for id in 1..=3 {
            l.put(s(id, State::Held, Kind::Edit));
        }
        assert_eq!(l.signable().unwrap().id, 1);
        for want in [2, 3, 1] {
            l.next_held();
            assert_eq!(l.signable().unwrap().id, want);
        }
        l.update(1, |s| s.state = State::Running);
        assert_eq!(l.signable().unwrap().id, 2, "answering one opens the next");
    }

    #[test]
    fn a_new_held_strip_does_not_take_over_an_open_one() {
        let mut l = Line::new();
        l.put(s(1, State::Done, Kind::Edit));
        l.choose(1);
        l.put(s(2, State::Held, Kind::Run));
        assert_eq!(l.open().unwrap().id, 1);
        assert!(l.signable().is_none());
        l.next_held();
        assert_eq!(l.signable().unwrap().id, 2);
    }

    #[test]
    fn reads_fold_once_something_newer_starts() {
        let mut l = Line::new();
        for id in 1..=3 {
            l.put(s(id, State::Done, Kind::Read));
        }
        assert_eq!(below(&l), [3, 2, 1]);
        l.put(s(4, State::Running, Kind::Edit));
        assert_eq!(below(&l), [4, 1]);
        let rows = l.below();
        let Row::Fold(f) = &rows[1] else {
            panic!("not folded")
        };
        assert_eq!(
            (f.title().as_str(), ids(&f.strips)),
            ("3 files read", vec![3, 2, 1])
        );
        l.choose(1);
        assert_eq!(below(&l), [4, 3, 2, 1]);
        l.close();
        assert_eq!(below(&l), [4, 1]);
    }

    #[test]
    fn long_jobs_fold_by_phase_but_keep_what_matters() {
        let mut l = Line::new();
        for id in 1..=150 {
            let mut x = s(
                id,
                State::Done,
                if id % 3 == 0 { Kind::Run } else { Kind::Edit },
            );
            x.phase = Some(if id <= 60 {
                "Set up".into()
            } else {
                "Build".into()
            });
            x.signed = id == 20;
            if id == 100 {
                x.state = State::Failed;
            }
            l.put(x);
        }
        l.put(s(151, State::Held, Kind::Run));
        let rows = l.below();
        let shown: Vec<String> = rows[KEEP..]
            .iter()
            .map(|r| match r {
                Row::Strip(s) => format!("strip {}", s.id),
                Row::Fold(f) => format!("{} x{}", f.title(), f.strips.len()),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "Build x42",
                "strip 100",
                "Build x39",
                "Set up x40",
                "strip 20",
                "Set up x19"
            ]
        );
        let total: usize = rows
            .iter()
            .map(|r| {
                if let Row::Fold(f) = r {
                    f.strips.len()
                } else {
                    1
                }
            })
            .sum();
        assert_eq!(total, 150, "nothing is lost");
        assert_eq!(l.signable().unwrap().id, 151);
    }

    #[test]
    fn a_finished_phase_folds_whole() {
        let mut l = Line::new();
        for id in 1..=12 {
            let mut x = s(
                id,
                State::Done,
                if id % 2 == 0 { Kind::Run } else { Kind::Edit },
            );
            x.phase = Some(if id <= 9 {
                "Read the project".into()
            } else {
                "Import".into()
            });
            l.put(x);
        }
        let rows = l.below();
        let Some(Row::Fold(f)) = rows.last() else {
            panic!("not folded")
        };
        assert_eq!(
            (f.title().as_str(), f.strips.len()),
            ("Read the project", 9)
        );
        assert_eq!(below(&l), [12, 11, 10, 1]);
    }

    #[test]
    fn unknown_ids_change_nothing() {
        let mut l = Line::new();
        l.put(s(1, State::Done, Kind::Edit));
        l.update(9, |s| s.state = State::Held);
        l.choose(9);
        l.remove(9);
        assert_eq!(l.ids(), [1]);
        assert!(l.open().is_none());
        l.next_held();
        assert!(l.open().is_none());
    }
}
