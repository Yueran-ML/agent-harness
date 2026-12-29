//! Transactions on a project, and the one line of undo that every client of the engine shares.
//!
//! The engine is the only writer of a project. Its clients, the desktop and the agent, send it
//! transactions, each a list of operations that is applied whole or not at all. Each
//! transaction that is applied makes a new revision of the project, and so does each undo and
//! each redo. The steps that can be undone are kept in the order in which they were done,
//! whoever made them: an undo takes back the latest of them, whether the desktop or the agent
//! made it.
//!
//! # Gestures
//!
//! A control dragged on the Color page changes the project many times a second, and each change
//! is to be seen at once, by every client, and yet the whole drag is one step to undo, as it is in
//! `DaVinci Resolve`. So a transaction may be sent as part of a **gesture**, named by a key
//! ([`History::change_in_gesture`]). The first transaction of a gesture is a step as any other;
//! each next one of the same gesture is applied, makes its revision as any other, and is put into
//! that step: its operations after the step's, its inverses after the step's inverses, so that an
//! undo takes back the whole gesture, last first, to the project before it, and a redo does it
//! again. A gesture ends when it says so (its last transaction, or [`History::end_gesture`]), and
//! whenever anything else is done to the history: another transaction (of anyone, of another
//! gesture or of none), an undo or a redo. A transaction of an ended gesture's key begins a new
//! gesture. A gesture that ends with the project as it was before it (a drag let go where it began,
//! or put back by Escape) leaves no step at all; `next_id` is not taken back.
//!
//! A change of the engine that is no step ([`History::apply_unrecorded`]) does not end a
//! gesture: it adds or takes away nothing that the gesture's step names.
//!
//! # Snapshots
//!
//! The project of a history is held behind a pointer that is shared ([`History::snapshot`]):
//! whoever saves it, draws it or reads it takes the pointer, never a copy of the project, and
//! goes on seeing the project of that revision whatever is done after. A transaction, an undo
//! or a redo is applied to one copy of the project, its **candidate**, made once, however many
//! are given the outcome after: where it is applied whole, the candidate is published as the
//! project of the next revision; where it is refused, the candidate is let go, and the project
//! is the very one that it was, at the same pointer. A gesture keeps the project before it by
//! its pointer too. The steps themselves keep operations and their inverses, not projects: an
//! undo does not take `next_id` back, and keeps what the engine changed meanwhile by changes
//! that are no step, so the project that it makes is one that never was before.
//!
//! # How much is kept
//!
//! At most [`HISTORY_MOST`] steps are kept to be undone, and no more of them than hold
//! [`HISTORY_MOST_BYTES`] by an estimate ([`step_bytes`]), whichever is reached first: the
//! oldest are let go, but never the latest.

use std::collections::VecDeque;
use std::io;
use std::ops::Range;
use std::sync::Arc;

use serde::{Serialize, Serializer};

use crate::edit::{run_change, Change, ChangeError, Edit, EditError, Expansion};
use crate::ops::{apply_done, Op, OpError};
use crate::project::Project;

/// How many steps are kept to be undone. When one more is done, the oldest is let go.
pub const HISTORY_MOST: usize = 1000;

/// How many bytes the steps that are kept to be undone may hold, by the estimate of
/// [`step_bytes`]: 1 GiB. When they hold more, the oldest are let go, down to the latest, which
/// is kept however much it holds.
pub const HISTORY_MOST_BYTES: usize = 1 << 30;

/// A project, its revision, and the steps that can be undone and redone.
#[derive(Clone, Debug)]
pub struct History {
    /// The project as it is now, shared with whoever took it ([`History::snapshot`]). It is
    /// never changed where it is: each revision is another project, behind another pointer.
    project: Arc<Project>,
    revision: u64,
    /// The steps that can be undone, the latest last.
    undo: VecDeque<Kept>,
    /// The steps that can be redone, the one that was undone last at the end.
    redo: Vec<Kept>,
    /// How many steps are kept to be undone.
    most: usize,
    /// How many bytes the steps that are kept to be undone may hold ([`step_bytes`]).
    most_bytes: usize,
    /// The gesture that is going on, whose step is the latest of `undo`.
    gesture: Option<Gesture>,
    /// The revision that the last change that was not the engine's own (a step, an undo, a
    /// redo) made: since it, only changes of the engine that are no step were made.
    recorded: u64,
}

/// A gesture that is going on: its key, the revision before its first transaction, and the
/// project then, to tell whether it ends where it began: the very project that was published
/// then, by its pointer, unless the engine changed it since by a change that is no step.
#[derive(Clone, Debug)]
struct Gesture {
    key: String,
    base: u64,
    before: Arc<Project>,
}

/// A step as the history keeps it, with the estimate of what it holds.
#[derive(Clone, Debug)]
struct Kept {
    step: Step,
    /// [`step_bytes`] of its operations and of their inverses.
    bytes: usize,
}

/// A transaction that was done: what was done, with the ids that the engine gave, and what
/// takes it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The operations as they were done, in order: each carries every id that the engine gave
    /// and the place that each thing was put at, so that doing them again makes the same things
    /// with the same ids.
    pub done: Vec<Op>,
    /// The inverses of `done`, in the same order. They are applied last first to take the
    /// step back.
    pub inverse: Vec<Op>,
    /// Who made the transaction.
    pub by: String,
}

/// What a transaction, an undo or a redo did: all that a client needs to bring its copy of the
/// project up to the new revision, and to tell whose change it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// The revision of the project that it made.
    pub revision: u64,
    /// The operations that were applied, in the order in which they were applied, each as it
    /// was done: a client that applies them to its copy of the revision before gets this one,
    /// with the same ids.
    pub done: Vec<Op>,
    /// Who asked for it.
    pub by: String,
    /// Who made the transaction: for a new one, who asked for it; for an undo or a redo, who
    /// made the transaction that it takes back or does again.
    pub made_by: String,
    /// The `next_id` of the project after it. A copy of the project that is given it before
    /// `done` is applied takes the ids in `done` as ids that the engine made, and does not
    /// refuse them as ids that it may make later.
    pub next_id: u64,
}

/// Why a transaction, an undo or a redo was refused. The project and its revision are then
/// exactly as they were.
///
/// It is written in JSON as [`OpError`] is, with the message of the whole error in `message`:
/// `{"reason": "empty", "message": "the transaction has no operations"}`, or, for an operation
/// that was refused, the place of the operation in `index` beside the reason and the fields of
/// [`OpError`]: `{"index": 2, "reason": "overlap", "with": "c1", "message": "operation 2 of the
/// transaction was refused: the clip covers frames that clip c1 covers"}`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TransactionError {
    /// The transaction has no operations. Nothing is done, and no revision is made: a
    /// transaction that changes nothing is taken for a mistake of the client.
    #[error("the transaction has no operations")]
    Empty,
    /// An operation was refused, and those before it were taken back.
    ///
    /// `index` is the place of the operation in the list that was applied: for a transaction,
    /// the list that the client sent; for an undo, the inverses of the step, last first; for a
    /// redo, the operations of the step as they were done. An undo or a redo is refused only
    /// through a bug of the engine, since it applies what was applied to the same project
    /// before.
    #[error("operation {index} of the transaction was refused: {error}")]
    Refused {
        /// The place of the operation in the list.
        index: usize,
        /// Why it was refused.
        error: OpError,
    },
    /// An edit was refused, and what was done before it was taken back. It is written as
    /// `Refused` is, with the error of the edit (see [`EditError`]).
    #[error("operation {index} of the transaction was refused: {error}")]
    Edit {
        /// The place of the edit in the list.
        index: usize,
        /// Why it was refused.
        error: EditError,
    },
}

/// What a transaction of operations and edits did.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// What was done, as for a transaction of operations: the operations that the edits were
    /// worked out into are among those in `done`, in their place.
    pub applied: Applied,
    /// The places in the transaction of the edits that went less far than they were asked to,
    /// as far as they could.
    pub clamped: Vec<usize>,
    /// For each change of the transaction, in order, the places in `applied.done` of the
    /// operations that it was worked out into: one for an operation.
    pub parts: Vec<Range<usize>>,
    /// Whether it was put into the step of the gesture that it goes on, rather than made a step
    /// of its own.
    pub merged: bool,
}

/// Resolve transaction-local references before each change and observe its actual outputs.
/// Output checks run before the transaction is committed and can refuse it atomically.
pub trait ChangeMapper {
    /// Replace references using the changes already applied in this transaction.
    fn map(&mut self, change: Change, done: &[Op]) -> Change;

    /// Learn the change's outputs or refuse an output binding it could not fulfill.
    ///
    /// # Errors
    /// A requested output is absent. The entire transaction is rolled back.
    fn applied(&mut self, _expansion: &Expansion) -> Result<(), OpError> {
        Ok(())
    }
}

impl<F: FnMut(Change, &[Op]) -> Change> ChangeMapper for F {
    fn map(&mut self, change: Change, done: &[Op]) -> Change {
        self(change, done)
    }
}

impl Serialize for TransactionError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = match self {
            Self::Empty => serde_json::json!({ "reason": "empty" }),
            Self::Refused { index, error } => {
                let mut value = serde_json::to_value(error).map_err(serde::ser::Error::custom)?;
                if let Some(object) = value.as_object_mut() {
                    object.insert("index".into(), (*index).into());
                }
                value
            }
            Self::Edit { index, error } => {
                let mut value = serde_json::to_value(error).map_err(serde::ser::Error::custom)?;
                if let Some(object) = value.as_object_mut() {
                    object.insert("index".into(), (*index).into());
                }
                value
            }
        };
        if let Some(object) = value.as_object_mut() {
            object.insert("message".into(), self.to_string().into());
        }
        value.serialize(serializer)
    }
}

impl History {
    /// A history of `project` at revision 0, with nothing to undo or redo, that keeps
    /// [`HISTORY_MOST`] steps to undo.
    #[must_use]
    pub fn new(project: Project) -> Self {
        Self::with_most(project, HISTORY_MOST)
    }

    /// A history of `project` at revision 0, with nothing to undo or redo, that keeps `most`
    /// steps to undo. For tests, which let steps go without making a thousand of them.
    #[doc(hidden)]
    #[must_use]
    pub fn with_most(project: Project, most: usize) -> Self {
        Self::with_limits(project, most, HISTORY_MOST_BYTES)
    }

    /// A history of `project` at revision 0, with nothing to undo or redo, that keeps `most`
    /// steps to undo, and no more of them than hold `most_bytes` by the estimate of
    /// [`step_bytes`]. For tests, which let steps go without making a gigabyte of them.
    #[doc(hidden)]
    #[must_use]
    pub fn with_limits(project: Project, most: usize, most_bytes: usize) -> Self {
        Self {
            project: Arc::new(project),
            revision: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
            most,
            most_bytes,
            gesture: None,
            recorded: 0,
        }
    }

    /// The project as it is now.
    #[must_use]
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The project as it is now, shared: a pointer to it, not a copy of it. Whoever holds it
    /// goes on seeing the project of this revision, whatever is done to the history after; the
    /// project is let go once the history and everyone who took it have let it go.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Project> {
        Arc::clone(&self.project)
    }

    /// How many bytes the steps that are kept to be undone hold, by the estimate of
    /// [`step_bytes`].
    #[must_use]
    pub fn undo_bytes(&self) -> usize {
        self.undo
            .iter()
            .map(|kept| kept.bytes)
            .fold(0, usize::saturating_add)
    }

    /// The one copy of the project that a transaction, an undo or a redo is applied to: it is
    /// published where the whole of it is applied, and let go where it is refused. This is the
    /// only copy that a change makes; where the parts of a project come to be shared between
    /// its copies, it is here that a change comes to cost what it changes.
    fn candidate(&self) -> Project {
        Project::clone(&self.project)
    }

    /// The revision of the project: 0 at first, and one more after each transaction, undo and
    /// redo that is applied.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether there is a step to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The operations of every step that can be undone or redone, each as it was done and its
    /// inverse: all that an undo or a redo may put back into the project, which what the project
    /// names in its side files keeps.
    pub fn steps(&self) -> impl Iterator<Item = &Op> {
        self.undo
            .iter()
            .chain(&self.redo)
            .flat_map(|kept| kept.step.done.iter().chain(&kept.step.inverse))
    }

    /// Apply a transaction that `by` sent: its operations in order, all of them or none.
    ///
    /// A transaction that is applied makes a new revision and a step that can be undone, and
    /// the steps that could be redone are let go.
    ///
    /// # Errors
    /// The transaction is empty, or one of its operations is refused. Then the project is
    /// exactly as it was, `next_id` too, and so is the revision.
    pub fn apply(&mut self, ops: Vec<Op>, by: &str) -> Result<Applied, TransactionError> {
        self.apply_mapped(ops, by, |op, _| op)
    }

    /// Apply a transaction as [`History::apply`] does, with each operation passed through `map`
    /// just before it is applied. `map` is given the operation and those of the transaction that
    /// were applied before it, each as it was done, with the ids that the engine gave: so an
    /// operation can be made to name a thing that an earlier operation of the same transaction
    /// added, whose id was not known when the transaction was sent.
    ///
    /// The transaction is still applied whole or not at all, and what is undone and redone is
    /// the operations as `map` made them and as they were done.
    ///
    /// # Errors
    /// As [`History::apply`]: an operation as `map` made it is refused, and `index` is its place
    /// in `ops`.
    pub fn apply_mapped(
        &mut self,
        ops: Vec<Op>,
        by: &str,
        map: impl FnMut(Op, &[Op]) -> Op,
    ) -> Result<Applied, TransactionError> {
        if ops.is_empty() {
            return Err(TransactionError::Empty);
        }
        let ending = self.gesture.take();
        let nothing = ending
            .as_ref()
            .is_some_and(|gesture| left_nothing(gesture, &self.project));
        let mut candidate = self.candidate();
        let (done, inverse) = match run(&mut candidate, ops, map) {
            Ok(ran) => ran,
            Err(error) => {
                self.gesture = ending;
                return Err(error);
            }
        };
        self.project = Arc::new(candidate);
        if nothing {
            self.undo.pop_back();
        }
        self.revision += 1;
        self.recorded = self.revision;
        self.push(Step {
            done: done.clone(),
            inverse,
            by: by.into(),
        });
        Ok(self.applied(done, by, by))
    }

    /// Apply a transaction of edits that `by` sent, as [`History::change`] does.
    ///
    /// # Errors
    /// As [`History::change`].
    pub fn edit(&mut self, edits: Vec<Edit>, by: &str) -> Result<Changed, TransactionError> {
        let changes = edits.into_iter().map(Change::Edit).collect();
        self.change(changes, by, |change, _| change)
    }

    /// Apply a transaction of operations and edits that `by` sent, in order, all of them or
    /// none, each passed through `map` first as [`History::apply_mapped`] passes operations.
    ///
    /// Each edit is worked out into operations at the moment that it is applied, against the
    /// project that the changes before it left. The step that is kept to be undone holds the
    /// operations only, as they were done: the transaction is undone and redone as one of
    /// operations is.
    ///
    /// # Errors
    /// The transaction is empty or does nothing, as a transaction of edits each of which finds
    /// nothing to do may; or one of its changes is refused, with its place in `changes`. Then
    /// the project is exactly as it was, `next_id` too, and so is the revision.
    pub fn change(
        &mut self,
        changes: Vec<Change>,
        by: &str,
        mut map: impl FnMut(Change, &[Op]) -> Change,
    ) -> Result<Changed, TransactionError> {
        self.change_with(changes, by, &mut map)
    }

    /// Apply changes as [`Self::change`], also checking their outputs before committing.
    ///
    /// # Errors
    /// As [`Self::change`], or a mapper refuses a change's outputs. All project and history
    /// state is preserved on refusal, including the id counter and redo steps.
    pub fn change_with(
        &mut self,
        changes: Vec<Change>,
        by: &str,
        mapper: &mut impl ChangeMapper,
    ) -> Result<Changed, TransactionError> {
        self.run_changes(changes, by, mapper, None)
    }

    /// Apply a transaction as [`History::change_with`] does, as part of the gesture `key` (see
    /// the module's docs): the first of a gesture is a step of its own, as any transaction is;
    /// one of the gesture that is going on is put into its step. Where `end` is set, the gesture
    /// ends with it.
    ///
    /// # Errors
    /// As [`History::change_with`]. A transaction that is refused changes nothing but this: a
    /// gesture `key` that is going on ends where `end` is set.
    pub fn change_in_gesture(
        &mut self,
        changes: Vec<Change>,
        by: &str,
        mapper: &mut impl ChangeMapper,
        key: &str,
        end: bool,
    ) -> Result<Changed, TransactionError> {
        let result = self.run_changes(changes, by, mapper, Some(key));
        if end
            && self
                .gesture
                .as_ref()
                .is_some_and(|gesture| gesture.key == key)
        {
            self.end_gesture();
        }
        result
    }

    /// The key of the gesture that is going on, and the revision before its first transaction.
    #[must_use]
    pub fn gesture(&self) -> Option<(&str, u64)> {
        self.gesture
            .as_ref()
            .map(|gesture| (gesture.key.as_str(), gesture.base))
    }

    /// Whether a transaction prepared by the project at `revision` is taken: one prepared at
    /// the revision that the project is at, or at one since which only the engine changed it by
    /// changes that are no step ([`History::apply_unrecorded`]: a proxy, the streams of media),
    /// which no transaction depends on; or, for a transaction of the gesture `gesture` that is
    /// going on, at any revision since the one before the gesture began, since only the gesture
    /// has changed the project since.
    #[must_use]
    pub fn takes_revision(&self, revision: u64, gesture: Option<&str>) -> bool {
        (self.recorded..=self.revision).contains(&revision)
            || self.gesture.as_ref().is_some_and(|open| {
                gesture == Some(open.key.as_str())
                    && (open.base..=self.revision).contains(&revision)
            })
    }

    /// End the gesture that is going on, if one is. Gives none where none was, and else whether
    /// it left a step: none where it ended with the project as it was before it.
    pub fn end_gesture(&mut self) -> Option<bool> {
        let gesture = self.gesture.take()?;
        let nothing = left_nothing(&gesture, &self.project);
        if nothing {
            self.undo.pop_back();
        }
        Some(!nothing)
    }

    /// Keep a step to undo, letting go of what could be redone and of the oldest steps beyond
    /// what is kept.
    fn push(&mut self, step: Step) {
        self.redo.clear();
        let bytes = step_bytes(&step.done, &step.inverse);
        self.undo.push_back(Kept { step, bytes });
        self.let_go();
    }

    /// Let go of the oldest steps beyond the most that are kept, and then of the oldest while
    /// those kept hold more bytes than they may: but never of the latest, which is the step
    /// that was just made or the one that a gesture is adding to, and is kept however much it
    /// holds.
    fn let_go(&mut self) {
        while self.undo.len() > self.most {
            self.undo.pop_front();
        }
        let mut held = self.undo_bytes();
        while held > self.most_bytes && self.undo.len() > 1 {
            if let Some(gone) = self.undo.pop_front() {
                held = held.saturating_sub(gone.bytes);
            }
        }
    }

    /// Apply a transaction of changes, as a step of its own, or as part of the gesture `key`.
    fn run_changes(
        &mut self,
        changes: Vec<Change>,
        by: &str,
        mapper: &mut impl ChangeMapper,
        key: Option<&str>,
    ) -> Result<Changed, TransactionError> {
        if changes.is_empty() {
            return Err(TransactionError::Empty);
        }
        let goes_on = key.is_some()
            && !self.undo.is_empty()
            && self
                .gesture
                .as_ref()
                .is_some_and(|gesture| Some(gesture.key.as_str()) == key);
        // What is refused below lets the candidate go, and with it all that was done to it.
        let mut candidate = self.candidate();
        let mut done: Vec<Op> = vec![];
        let mut inverse = vec![];
        let mut clamped = vec![];
        let mut parts = vec![];
        for (index, change) in changes.into_iter().enumerate() {
            let change = mapper.map(change, &done);
            match run_change(&mut candidate, change) {
                Ok(expansion) => {
                    if let Err(error) = mapper.applied(&expansion) {
                        return Err(TransactionError::Refused { index, error });
                    }
                    parts.push(done.len()..done.len() + expansion.done.len());
                    if expansion.clamped {
                        clamped.push(index);
                    }
                    done.extend(expansion.done);
                    inverse.extend(expansion.inverse);
                }
                Err(error) => {
                    return Err(match error {
                        ChangeError::Op(error) => TransactionError::Refused { index, error },
                        ChangeError::Edit(error) => TransactionError::Edit { index, error },
                    });
                }
            }
        }
        if done.is_empty() {
            return Err(TransactionError::Empty);
        }
        // Published: the project before it is kept by whoever took it, and by the gesture
        // that this begins.
        let before = std::mem::replace(&mut self.project, Arc::new(candidate));
        self.revision += 1;
        self.recorded = self.revision;
        if goes_on {
            let more = step_bytes(&done, &inverse);
            let kept = self
                .undo
                .back_mut()
                .expect("a gesture that goes on has its step");
            if let ([before], [after]) = (kept.step.done.as_mut_slice(), done.as_slice()) {
                if same_node_patch(before, after) {
                    before.clone_from(after);
                    kept.bytes = step_bytes(&kept.step.done, &kept.step.inverse);
                } else {
                    kept.bytes = kept.bytes.saturating_add(more);
                    kept.step.done.extend(done.iter().cloned());
                    kept.step.inverse.extend(inverse);
                }
            } else {
                kept.bytes = kept.bytes.saturating_add(more);
                kept.step.done.extend(done.iter().cloned());
                kept.step.inverse.extend(inverse);
            }
            self.let_go();
        } else {
            if let Some(ending) = self.gesture.take() {
                if left_nothing(&ending, &before) {
                    self.undo.pop_back();
                }
            }
            self.push(Step {
                done: done.clone(),
                inverse,
                by: by.into(),
            });
            if let Some(key) = key {
                self.gesture = Some(Gesture {
                    key: key.into(),
                    base: self.revision - 1,
                    before,
                });
            }
        }
        Ok(Changed {
            applied: self.applied(done, by, by),
            clamped,
            parts,
            merged: goes_on,
        })
    }

    /// Apply a transaction that is no step of the history, as the engine does when it sets the
    /// proxy that it made: it makes a new revision, as every change does, but nothing to undo,
    /// and the steps that could be redone are kept. So a change that no one asked for is never
    /// the step that an undo takes back, and never lets go of what a client could redo.
    ///
    /// Only an operation that no step of the history can be refused for may be applied so: one
    /// that adds or takes away no thing and changes nothing that an operation checks, as
    /// [`Op::SetProxy`]. The steps are then never refused for it. They are not quite as they
    /// would be without it, though: a step that adds media back, or sets a proxy, carries the
    /// media or the proxy as it was when the step was done, so that undoing the removal of media
    /// (or a client's `set_proxy`) brings back the proxy that it had then, which may be older
    /// than one the engine set since. The engine then finds the proxy stale or missing at its
    /// next start, or when it is read, and makes it again.
    ///
    /// # Errors
    /// As [`History::apply`].
    pub fn apply_unrecorded(
        &mut self,
        ops: Vec<Op>,
        by: &str,
    ) -> Result<Applied, TransactionError> {
        if ops.is_empty() {
            return Err(TransactionError::Empty);
        }
        let mut candidate = self.candidate();
        let (done, _) = run(&mut candidate, ops, |op, _| op)?;
        self.project = Arc::new(candidate);
        self.revision += 1;
        // A gesture that ends where it began leaves no step: the project before it is taken to
        // have had this change too, which no step of the gesture names.
        // Where it cannot be (it names what the gesture added), the project before is left as
        // it was, and the gesture leaves a step however it ends.
        if let Some(gesture) = &mut self.gesture {
            let mut before = Project::clone(&gesture.before);
            if run(&mut before, done.clone(), |op, _| op).is_ok() {
                gesture.before = Arc::new(before);
            }
        }
        Ok(self.applied(done, by, by))
    }

    /// Take back the latest step, whoever made it, at the asking of `by`. Gives none if there
    /// is nothing to undo.
    ///
    /// `next_id` is not taken back, so the ids that the step made are never made again.
    ///
    /// # Errors
    /// Only through a bug of the engine, since the inverses are applied to the project that
    /// the step left; then the project and the revision are as they were, and the step can
    /// still be undone.
    pub fn undo(&mut self, by: &str) -> Option<Result<Applied, TransactionError>> {
        self.end_gesture();
        let kept = self.undo.pop_back()?;
        let ops = kept.step.inverse.iter().rev().cloned().collect();
        let mut candidate = self.candidate();
        match run(&mut candidate, ops, |op, _| op) {
            Ok((done, _)) => {
                self.project = Arc::new(candidate);
                self.revision += 1;
                self.recorded = self.revision;
                let applied = self.applied(done, by, &kept.step.by);
                self.redo.push(kept);
                Some(Ok(applied))
            }
            Err(error) => {
                self.undo.push_back(kept);
                Some(Err(error))
            }
        }
    }

    /// Do again the step that was undone last, at the asking of `by`, with the same ids as the
    /// first time. Gives none if there is nothing to redo.
    ///
    /// # Errors
    /// Only through a bug of the engine, since the operations are applied as they were done to
    /// the project that they were done to, but for `next_id`; then the project and the revision
    /// are as they were, and the step can still be redone.
    pub fn redo(&mut self, by: &str) -> Option<Result<Applied, TransactionError>> {
        self.end_gesture();
        let kept = self.redo.pop()?;
        let mut candidate = self.candidate();
        match run(&mut candidate, kept.step.done.clone(), |op, _| op) {
            Ok((done, _)) => {
                self.project = Arc::new(candidate);
                self.revision += 1;
                self.recorded = self.revision;
                let applied = self.applied(done, by, &kept.step.by);
                self.undo.push_back(kept);
                Some(Ok(applied))
            }
            Err(error) => {
                self.redo.push(kept);
                Some(Err(error))
            }
        }
    }

    /// What was done at the revision that the project is at now.
    fn applied(&self, done: Vec<Op>, by: &str, made_by: &str) -> Applied {
        Applied {
            revision: self.revision,
            done,
            by: by.into(),
            made_by: made_by.into(),
            next_id: self.project.next_id,
        }
    }
}

fn same_node_patch(left: &Op, right: &Op) -> bool {
    // SetNode merges object fields recursively. Only a patch replacing every
    // previous leaf can discard its predecessor and retain the first inverse.
    fn same_fields(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        match (a, b) {
            (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(key, v)| b.get(key).is_some_and(|w| same_fields(v, w)))
            }
            (serde_json::Value::Object(_), _) | (_, serde_json::Value::Object(_)) => false,
            _ => true,
        }
    }
    match (left, right) {
        (
            Op::SetNode {
                grade: before,
                id: first,
                params: Some(p),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
            },
            Op::SetNode {
                grade: after,
                id: second,
                params: Some(q),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
            },
        ) => before == after && first == second && same_fields(p, q),
        _ => false,
    }
}

/// Whether a gesture ends with the project as it was before it, `now` being the project as the
/// gesture ends: but for `next_id`, which does not go back.
fn left_nothing(gesture: &Gesture, now: &Arc<Project>) -> bool {
    Arc::ptr_eq(&gesture.before, now) || same_but_next_id(&gesture.before, now)
}

/// Whether two projects are the same but for `next_id`. Every field of a project is named
/// here, so that one that is added to it is not left out of what is compared.
fn same_but_next_id(one: &Project, other: &Project) -> bool {
    let Project {
        schema,
        next_id: _,
        bins,
        media,
        timelines,
        groups,
        color,
        photos,
        albums,
        raw,
        cache,
        ai,
    } = one;
    // What a gesture changes is looked at first: its timelines. Each list compares its things
    // by pointer first (see `crate::shared`), so what the gesture did not touch is not looked
    // into: a timeline, track or clip that it left alone is the same in memory as before. A
    // track is compared whole, the style of its subtitles and its category among the rest.
    *timelines == other.timelines
        && *schema == other.schema
        && *color == other.color
        && *groups == other.groups
        && *photos == other.photos
        && *albums == other.albums
        && *raw == other.raw
        && *cache == other.cache
        && *ai == other.ai
        && *bins == other.bins
        && *media == other.media
}

/// An estimate of the bytes that a step holds that nothing else holds: for each of its
/// operations and of their inverses, the size of an operation itself, and the length that it
/// is written at in JSON, which stands for what it holds beside itself (the clip that it puts
/// back, a timeline, a grade).
///
/// A step keeps operations, not projects, so this is all that it keeps. It is counted as a
/// change is told to clients, by writing it, and so costs what the change does, never what the
/// project does; and it is the sum of what each operation costs, so a step that a gesture adds
/// to costs what it did and what was added.
#[must_use]
pub fn step_bytes(done: &[Op], inverse: &[Op]) -> usize {
    ops_bytes(done).saturating_add(ops_bytes(inverse))
}

/// [`step_bytes`] of operations alone.
fn ops_bytes(ops: &[Op]) -> usize {
    ops.iter().map(op_bytes).fold(0, usize::saturating_add)
}

/// [`step_bytes`] of one operation.
fn op_bytes(op: &Op) -> usize {
    let mut written = Written(0);
    // An operation is written whole, as it is to tell clients of it. Were one not, what was
    // written of it before it failed is what is counted.
    let _ = serde_json::to_writer(&mut written, op);
    std::mem::size_of::<Op>().saturating_add(written.0)
}

/// What counts the bytes that are written to it, and keeps none of them.
struct Written(usize);

impl io::Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Apply `ops` to a project in order, each as `map` makes it from itself and those done before
/// it, and give back each as it was done and the inverse of each, in the same order. If one is
/// refused, the project is left as those before it made it: it is the candidate of whoever
/// calls ([`History::candidate`]), who lets it go, and the project that was published stays.
///
/// So `next_id` goes back too, which is the one place where it does, and it is safe: the ids
/// that the operations before the refused one made were in no revision of the project, so no
/// client holds them as the ids of things. A refusal may name one of them, as the clip that a
/// later clip of the same transaction overlaps, but that clip was never in the project that
/// anyone was sent.
fn run(
    project: &mut Project,
    ops: Vec<Op>,
    mut map: impl FnMut(Op, &[Op]) -> Op,
) -> Result<(Vec<Op>, Vec<Op>), TransactionError> {
    let mut done = Vec::with_capacity(ops.len());
    let mut inverse = Vec::with_capacity(ops.len());
    for (index, op) in ops.into_iter().enumerate() {
        let op = map(op, &done);
        match apply_done(project, op) {
            Ok((did, undoes)) => {
                done.push(did);
                inverse.push(undoes);
            }
            Err(error) => return Err(TransactionError::Refused { index, error }),
        }
    }
    Ok((done, inverse))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::apply;
    use crate::project::{Clip, Timeline, Track, TrackKind};
    use crate::samples::large::Unshared;
    use crate::shared::Shared;
    use crate::time::{Rate, Time};

    // The sample: timeline t1 at 25/1, with c1 on V1 and c2 on A1, each on frames [0, 100) and
    // cut from m1, which lasts 250 frames; next_id is 3.

    /// A clip with no id, cut from m1 from its start, at `start` for `length` frames.
    fn clip(start: i64, length: i64) -> Clip {
        let source_in = Time {
            ticks: 0,
            scale: 15360,
        };
        Clip::of_media("", "m1", source_in, start, length)
    }

    /// Put a clip with no id on `track` of t1.
    fn insert(track: &str, start: i64, length: i64) -> Op {
        Op::InsertClip {
            timeline: "t1".into(),
            track: track.into(),
            clip: clip(start, length),
        }
    }

    /// Move clip `id` of t1 to `start` on `track`.
    fn move_to(id: &str, track: &str, start: i64) -> Op {
        Op::MoveClip {
            timeline: "t1".into(),
            id: id.into(),
            track: track.into(),
            start,
        }
    }

    /// A timeline with no ids, with a track of picture with two clips on it.
    fn timeline() -> Op {
        Op::AddTimeline {
            timeline: Timeline {
                tracks: crate::shared::shared(vec![
                    Track::new("", TrackKind::Video).with_clips(vec![clip(50, 10), clip(0, 10)])
                ]),
                ..Timeline::new("", "Second", Rate { num: 25, den: 1 })
            },
            index: None,
        }
    }

    /// `project` with the `next_id` of `other`, to compare them across an undo.
    fn with_next_id_of(project: &Project, other: &Project) -> Project {
        Project {
            next_id: other.next_id,
            ..project.clone()
        }
    }

    #[test]
    fn a_transaction_whose_third_operation_is_refused_changes_nothing() {
        let mut history = History::new(Project::sample());
        let before = history.project().clone();
        let ops = vec![
            // Makes c3, and next_id 4.
            insert("V1", 100, 50),
            // Makes t4 with V1, c5 and c6, and next_id 7.
            timeline(),
            // Overlaps c1.
            insert("V1", 20, 10),
        ];
        let error = history.apply(ops, "agent").unwrap_err();
        assert_eq!(
            error,
            TransactionError::Refused {
                index: 2,
                error: OpError::Overlap { with: "c1".into() },
            }
        );
        assert_eq!(
            error.to_string(),
            "operation 2 of the transaction was refused: the clip covers frames that clip c1 covers"
        );
        assert_eq!(history.project(), &before);
        assert_eq!(history.project().next_id, 3);
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
        // The ids that the refused transaction made are made again by the next one.
        let applied = history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
        let Op::InsertClip { clip, .. } = &applied.done[0] else {
            panic!("{applied:?}");
        };
        assert_eq!(clip.id, "c3");
    }

    #[test]
    fn an_empty_transaction_is_refused_and_makes_no_revision() {
        let mut history = History::new(Project::sample());
        assert_eq!(
            history.apply(vec![], "desktop"),
            Err(TransactionError::Empty)
        );
        assert_eq!(history.project(), &Project::sample());
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
    }

    #[test]
    fn an_error_is_written_with_its_index_reason_message_and_fields() {
        let empty = serde_json::to_value(TransactionError::Empty).unwrap();
        assert_eq!(
            empty,
            serde_json::json!({
                "reason": "empty",
                "message": "the transaction has no operations",
            })
        );
        let refused = TransactionError::Refused {
            index: 2,
            error: OpError::Overlap { with: "c1".into() },
        };
        assert_eq!(
            serde_json::to_value(refused).unwrap(),
            serde_json::json!({
                "index": 2,
                "reason": "overlap",
                "with": "c1",
                "message": "operation 2 of the transaction was refused: the clip covers frames \
                            that clip c1 covers",
            })
        );
    }

    #[test]
    fn a_transaction_gives_back_what_it_did_with_the_ids_that_the_engine_gave() {
        let mut history = History::new(Project::sample());
        let applied = history
            .apply(vec![insert("V1", 100, 50), timeline()], "agent")
            .unwrap();
        assert_eq!(applied.revision, 1);
        assert_eq!(applied.by, "agent");
        assert_eq!(applied.made_by, "agent");
        let Op::InsertClip { clip, .. } = &applied.done[0] else {
            panic!("{applied:?}");
        };
        assert_eq!(clip.id, "c3");
        let Op::AddTimeline { timeline, index } = &applied.done[1] else {
            panic!("{applied:?}");
        };
        assert_eq!(*index, Some(1));
        assert_eq!(timeline.id, "t4");
        assert_eq!(timeline.tracks[0].id, "V1");
        let ids: Vec<&str> = timeline.tracks[0]
            .clips
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        // Given in the order of the list, and then put in the order of their start.
        assert_eq!(ids, ["c6", "c5"]);

        // A client that is given next_id and applies what was done to its copy gets the same
        // project. Without next_id, c3 would be refused as an id that the engine may make later.
        assert_eq!(applied.next_id, 7);
        let mut refused = Project::sample();
        assert_eq!(
            apply(&mut refused, applied.done[0].clone()),
            Err(OpError::Reserved { id: "c3".into() })
        );
        let mut copy = Project::sample();
        copy.next_id = applied.next_id;
        for op in applied.done {
            apply(&mut copy, op).unwrap();
        }
        assert_eq!(&copy, history.project());
    }

    #[test]
    fn undo_and_then_redo_give_back_the_same_projects_with_the_same_ids() {
        let mut history = History::new(Project::sample());
        let before = history.project().clone();
        let first = history
            .apply(
                vec![insert("V1", 100, 50), timeline(), move_to("c1", "V1", 160)],
                "desktop",
            )
            .unwrap();
        let after = history.project().clone();
        assert_eq!(after.next_id, 7);

        let undone = history.undo("desktop").unwrap().unwrap();
        assert_eq!(undone.revision, 2);
        assert_eq!(history.project(), &with_next_id_of(&before, &after));
        // What the undo did is the inverses, last first.
        assert_eq!(
            undone.done,
            [
                move_to("c1", "V1", 0),
                Op::RemoveTimeline { id: "t4".into() },
                Op::RemoveClip {
                    timeline: "t1".into(),
                    id: "c3".into(),
                },
            ]
        );
        assert!(history.can_redo());

        let redone = history.redo("agent").unwrap().unwrap();
        assert_eq!(redone.revision, 3);
        assert_eq!(redone.done, first.done);
        assert_eq!(redone.by, "agent");
        assert_eq!(redone.made_by, "desktop");
        assert_eq!(history.project(), &after);
        assert!(!history.can_redo());

        // And once more, to be sure that a step that was redone is undone as the first time.
        history.undo("agent").unwrap().unwrap();
        assert_eq!(history.project(), &with_next_id_of(&before, &after));
        history.redo("agent").unwrap().unwrap();
        assert_eq!(history.project(), &after);
        assert_eq!(history.revision(), 5);
    }

    /// What a test's `map` is given: the operation, and the operations done before it.
    type Seen = (Op, Vec<Op>);

    #[test]
    fn a_mapped_operation_can_name_what_an_earlier_one_of_its_transaction_added() {
        let mut history = History::new(Project::sample());
        let mut seen: Vec<Seen> = Vec::new();
        // The second operation moves "the clip that the first one added", whose id the client
        // could not know.
        let ops = vec![insert("V1", 100, 50), move_to("?", "V1", 300)];
        let applied = history
            .apply_mapped(ops, "agent", |op, done| {
                seen.push((op.clone(), done.to_vec()));
                match op {
                    Op::MoveClip {
                        timeline,
                        track,
                        start,
                        ..
                    } => {
                        let Op::InsertClip { clip, .. } = &done[0] else {
                            panic!("{done:?}");
                        };
                        Op::MoveClip {
                            timeline,
                            id: clip.id.clone(),
                            track,
                            start,
                        }
                    }
                    op => op,
                }
            })
            .unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], (insert("V1", 100, 50), vec![]));
        assert_eq!(seen[1].1, applied.done[..1]);
        assert_eq!(applied.done[1], move_to("c3", "V1", 300));
        assert_eq!(history.project().timelines[0].tracks[0].clips[1].start, 300);

        // What is undone and redone is the operations as they were mapped.
        let undone = history.undo("agent").unwrap().unwrap();
        assert_eq!(undone.done[0], move_to("c3", "V1", 100));
        let redone = history.redo("agent").unwrap().unwrap();
        assert_eq!(redone.done, applied.done);
    }

    #[test]
    fn a_mapped_transaction_that_is_refused_changes_nothing() {
        let mut history = History::new(Project::sample());
        let before = history.project().clone();
        let mut calls = 0;
        // The mapping makes the second operation overlap c1, so it is refused after the first
        // was applied.
        let error = history
            .apply_mapped(
                vec![insert("V1", 100, 50), insert("V1", 300, 10)],
                "agent",
                |op, done| {
                    calls += 1;
                    if done.is_empty() {
                        op
                    } else {
                        insert("V1", 20, 10)
                    }
                },
            )
            .unwrap_err();
        assert_eq!(calls, 2);
        assert_eq!(
            error,
            TransactionError::Refused {
                index: 1,
                error: OpError::Overlap { with: "c1".into() },
            }
        );
        assert_eq!(history.project(), &before);
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_new_transaction_after_an_undo_lets_go_of_what_could_be_redone() {
        let mut history = History::new(Project::sample());
        history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
        history.undo("agent").unwrap().unwrap();
        assert!(history.can_redo());
        history
            .apply(vec![insert("A1", 100, 50)], "desktop")
            .unwrap();
        assert!(!history.can_redo());
        assert_eq!(history.redo("agent"), None);
        assert_eq!(history.revision(), 3);
        // The clip on A1 is c4, not the c3 that was undone.
        let clips = &history.project().timelines[0].tracks[1].clips;
        assert_eq!(clips[1].id, "c4");
    }

    #[test]
    fn the_oldest_step_is_let_go_beyond_the_most_that_are_kept() {
        let mut history = History::with_most(Project::sample(), 2);
        history.apply(vec![insert("V1", 100, 10)], "agent").unwrap();
        let first = history.project().clone();
        history.apply(vec![insert("V1", 110, 10)], "agent").unwrap();
        history.apply(vec![insert("V1", 120, 10)], "agent").unwrap();
        history.undo("agent").unwrap().unwrap();
        history.undo("agent").unwrap().unwrap();
        assert!(!history.can_undo());
        assert_eq!(history.undo("agent"), None);
        assert_eq!(
            history.project(),
            &with_next_id_of(&first, history.project())
        );
        assert_eq!(history.revision(), 5);
    }

    #[test]
    fn as_many_as_the_most_steps_are_kept() {
        let mut history = History::new(Project::sample());
        for at in 0..=HISTORY_MOST {
            let start = 100 + i64::try_from(at).unwrap();
            history
                .apply(vec![insert("A1", start, 1)], "agent")
                .unwrap();
        }
        let mut undone = 0;
        while let Some(result) = history.undo("agent") {
            result.unwrap();
            undone += 1;
        }
        assert_eq!(undone, HISTORY_MOST);
        // The first step was let go, so its clip is still there.
        assert_eq!(history.project().timelines[0].tracks[1].clips.len(), 2);
    }

    #[test]
    fn a_change_keeps_as_many_as_the_most_steps_and_lets_the_oldest_go() {
        let mut history = History::with_most(Project::sample(), 2);
        for start in [100, 110, 120] {
            let change = Change::Op(insert("V1", start, 10));
            history
                .change(vec![change], "agent", |change, _| change)
                .unwrap();
        }
        history.undo("agent").unwrap().unwrap();
        history.undo("agent").unwrap().unwrap();
        assert_eq!(history.undo("agent"), None);
        // The first step was let go, so its clip is still there.
        assert_eq!(history.project().timelines[0].tracks[0].clips.len(), 2);
    }

    #[test]
    fn a_change_that_sets_media_to_something_new_is_a_step_and_one_that_sets_it_as_it_is_none() {
        let mut history = History::new(Project::sample());
        let rename = |name: &str| {
            Change::Op(Op::SetMedia {
                id: "m1".into(),
                still: None,
                width: None,
                height: None,
                rotation: None,
                mirror: None,
                name: Some(name.into()),
                bin: None,
                mark_in: None,
                mark_out: None,
            })
        };
        let named = history.project().media[0].name.clone();
        history
            .change(vec![rename("Beach")], "agent", |change, _| change)
            .unwrap();
        assert_eq!(history.project().media[0].name, "Beach");
        assert_eq!(
            history.change(vec![rename("Beach")], "agent", |change, _| change),
            Err(TransactionError::Empty)
        );
        history.undo("agent").unwrap().unwrap();
        assert_eq!(history.project().media[0].name, named);
    }

    #[test]
    fn undo_all_the_way_back_and_then_nothing() {
        let mut history = History::new(Project::sample());
        assert_eq!(history.undo("agent"), None);
        history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
        history.apply(vec![timeline()], "desktop").unwrap();
        assert!(history.undo("agent").is_some());
        assert!(history.undo("agent").is_some());
        assert_eq!(history.undo("agent"), None);
        assert_eq!(history.revision(), 4);
        assert_eq!(
            history.project(),
            &with_next_id_of(&Project::sample(), history.project())
        );
        // Nothing to undo makes no revision.
        assert_eq!(history.undo("desktop"), None);
        assert_eq!(history.revision(), 4);
    }

    #[test]
    fn the_steps_of_the_agent_and_of_the_desktop_are_undone_latest_first() {
        let mut history = History::new(Project::sample());
        history.apply(vec![insert("V1", 100, 10)], "agent").unwrap();
        let after_agent = history.project().clone();
        history
            .apply(vec![insert("A1", 100, 10)], "desktop")
            .unwrap();
        let after_desktop = history.project().clone();
        history
            .apply(vec![move_to("c1", "V1", 200)], "agent")
            .unwrap();

        // The desktop's undo takes back the agent's latest change, not its own.
        let undone = history.undo("desktop").unwrap().unwrap();
        assert_eq!(
            (undone.by.as_str(), undone.made_by.as_str()),
            ("desktop", "agent")
        );
        assert_eq!(history.project(), &after_desktop);
        // The agent's undo takes back the desktop's change.
        let undone = history.undo("agent").unwrap().unwrap();
        assert_eq!(
            (undone.by.as_str(), undone.made_by.as_str()),
            ("agent", "desktop")
        );
        assert_eq!(
            history.project(),
            &with_next_id_of(&after_agent, &after_desktop)
        );
        // Redo does them again in the order in which they were made.
        let redone = history.redo("agent").unwrap().unwrap();
        assert_eq!(redone.made_by, "desktop");
        let redone = history.redo("agent").unwrap().unwrap();
        assert_eq!(redone.made_by, "agent");
        assert_eq!(history.revision(), 7);
    }

    #[test]
    fn a_change_of_the_engine_is_no_step_and_lets_go_of_nothing_to_redo() {
        let mut history = History::new(Project::sample());
        history.apply(vec![insert("V1", 100, 10)], "agent").unwrap();
        history
            .apply(vec![move_to("c1", "V1", 200)], "desktop")
            .unwrap();
        history.undo("desktop").unwrap().unwrap();
        let proxy = crate::project::Proxy {
            path: "/cache/m1.mov".into(),
            width: 960,
            height: 540,
            codec: "hevc".into(),
            digest_of_source: "0".repeat(64),
        };
        let set = Op::SetProxy {
            media: "m1".into(),
            proxy: Some(proxy.clone()),
        };
        let applied = history
            .apply_unrecorded(vec![set.clone()], "engine")
            .unwrap();
        assert_eq!(applied.revision, 4);
        assert_eq!(applied.done, [set]);
        assert_eq!(
            (applied.by.as_str(), applied.made_by.as_str()),
            ("engine", "engine")
        );
        // The move can still be redone, and the undo takes back the agent's clip, not the proxy.
        assert!(history.can_redo());
        history.redo("desktop").unwrap().unwrap();
        assert_eq!(history.project().timelines[0].tracks[0].clips[1].start, 200);
        history.undo("desktop").unwrap().unwrap();
        history.undo("desktop").unwrap().unwrap();
        assert!(!history.can_undo());
        assert_eq!(history.project().media[0].proxy, Some(proxy));
        assert_eq!(
            history.apply_unrecorded(vec![], "engine"),
            Err(TransactionError::Empty)
        );
    }

    #[test]
    fn the_streams_that_the_engine_reads_are_no_step_and_setting_them_again_is_none() {
        let mut history = History::new(Project::sample());
        history.apply(vec![insert("V1", 100, 10)], "agent").unwrap();
        let read = Op::SetMediaStreams {
            id: "m1".into(),
            layout: Some("stereo".into()),
            streams: Some(vec![crate::project::AudioStream {
                index: 0,
                channels: 2,
                layout: Some("stereo".into()),
            }]),
        };
        let applied = history
            .apply_unrecorded(vec![read.clone()], "engine")
            .unwrap();
        assert_eq!(applied.done, std::slice::from_ref(&read));
        assert_eq!(applied.made_by, "engine");
        // The undo takes back the agent's clip, and the streams stay read.
        history.undo("desktop").unwrap().unwrap();
        assert!(!history.can_undo());
        let audio = history.project().media[0].facts.audio.clone().unwrap();
        assert_eq!(audio.layout.as_deref(), Some("stereo"));
        assert_eq!(audio.streams.map(|s| s.len()), Some(1));
        // Set to what they are by a client, they change nothing and make no step.
        assert_eq!(
            history.change(vec![Change::Op(read)], "agent", |change, _| change),
            Err(TransactionError::Empty)
        );
    }

    /// The streams of m1, as the engine reads them of an older project.
    fn streams_read() -> Op {
        Op::SetMediaStreams {
            id: "m1".into(),
            layout: Some("stereo".into()),
            streams: Some(vec![]),
        }
    }

    #[test]
    fn a_transaction_prepared_before_changes_of_the_engine_alone_is_taken() {
        let mut history = History::new(Project::sample());
        history.apply(vec![insert("V1", 100, 10)], "agent").unwrap();
        let prepared = history.revision();
        history
            .apply_unrecorded(vec![streams_read()], "engine")
            .unwrap();
        // Only the engine changed the project since: what was prepared is taken.
        assert!(history.takes_revision(prepared, None));
        assert!(history.takes_revision(prepared + 1, None));
        // Not one prepared before a step of a client.
        assert!(!history.takes_revision(prepared - 1, None));
        history
            .apply(vec![move_to("c1", "V1", 300)], "desktop")
            .unwrap();
        assert!(!history.takes_revision(prepared, None));
        assert!(history.takes_revision(history.revision(), None));
    }

    mod gestures {
        use super::super::*;
        use super::{insert, move_to, streams_read, with_next_id_of};

        #[test]
        fn a_gesture_put_back_leaves_no_step_though_the_engine_changed_the_project_meanwhile() {
            let mut history = History::new(Project::sample());
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            let start = start_of_c1(&history);
            drag(&mut history, "1:g1", 200, false).unwrap();
            history
                .apply_unrecorded(vec![streams_read()], "engine")
                .unwrap();
            // Put back where it began (Escape): no step, though the streams were read.
            drag(&mut history, "1:g1", start, true).unwrap();
            let undone = history.undo("desktop").unwrap().unwrap();
            assert!(undone
                .done
                .iter()
                .all(|op| !matches!(op, Op::MoveClip { .. })));
            assert!(!history.can_undo());
        }

        /// Move c1 on V1 to `start`, as part of the gesture `key`.
        fn drag(
            history: &mut History,
            key: &str,
            start: i64,
            end: bool,
        ) -> Result<Changed, TransactionError> {
            history.change_in_gesture(
                vec![Change::Op(move_to("c1", "V1", start))],
                "desktop",
                &mut |change, _: &[Op]| change,
                key,
                end,
            )
        }

        fn start_of_c1(history: &History) -> i64 {
            let clips = &history.project().timelines[0].tracks[0].clips;
            clips.iter().find(|clip| clip.id == "c1").unwrap().start
        }

        #[test]
        fn thirty_changes_of_a_gesture_are_one_step_that_an_undo_takes_back_whole() {
            let mut history = History::new(Project::sample());
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            let before = history.project().clone();
            for (at, start) in (200..230).enumerate() {
                let changed = drag(&mut history, "1:g1", start, false).unwrap();
                // Each is seen at once: a revision of its own, the project as it says.
                assert_eq!(changed.applied.revision, 2 + at as u64);
                assert_eq!(changed.merged, at > 0);
                assert_eq!(start_of_c1(&history), start);
            }
            assert_eq!(history.gesture(), Some(("1:g1", 1)));
            assert_eq!(history.end_gesture(), Some(true));
            let after = history.project().clone();
            let undone = history.undo("agent").unwrap().unwrap();
            assert_eq!(undone.revision, 32);
            assert_eq!(undone.made_by, "desktop");
            // The inverses, last first, back to the project before the gesture.
            assert_eq!(undone.done.len(), 30);
            assert_eq!(history.project(), &with_next_id_of(&before, &after));
            let redone = history.redo("agent").unwrap().unwrap();
            assert_eq!(redone.done.len(), 30);
            assert_eq!(history.project(), &after);
            // One more undo takes the gesture back, and the next the agent's clip.
            history.undo("agent").unwrap().unwrap();
            history.undo("agent").unwrap().unwrap();
            assert!(!history.can_undo());
        }

        #[test]
        fn anything_else_done_ends_a_gesture() {
            let mut history = History::new(Project::sample());
            drag(&mut history, "1:g1", 200, false).unwrap();
            drag(&mut history, "1:g1", 210, false).unwrap();
            // Another client's transaction in between.
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            assert_eq!(history.gesture(), None);
            // The same key again begins another gesture, and another step.
            let changed = drag(&mut history, "1:g1", 220, false).unwrap();
            assert!(!changed.merged);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(start_of_c1(&history), 210);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(history.project().timelines[0].tracks[1].clips.len(), 1);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(start_of_c1(&history), 0);

            // An undo ends one too, and so do a redo and another gesture.
            let mut history = History::new(Project::sample());
            drag(&mut history, "1:g1", 200, false).unwrap();
            history.undo("desktop").unwrap().unwrap();
            assert!(!drag(&mut history, "1:g1", 300, false).unwrap().merged);
            assert!(!drag(&mut history, "1:g2", 310, false).unwrap().merged);
            assert_eq!(history.gesture(), Some(("1:g2", 3)));
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(start_of_c1(&history), 300);
            history.redo("desktop").unwrap().unwrap();
            assert_eq!(history.gesture(), None);
        }

        #[test]
        fn a_gesture_that_ends_where_it_began_leaves_no_step() {
            let mut history = History::new(Project::sample());
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            history.undo("agent").unwrap().unwrap();
            assert!(history.can_redo());
            drag(&mut history, "1:g1", 200, false).unwrap();
            let last = drag(&mut history, "1:g1", 0, true).unwrap();
            // Seen as any change, but no step to undo, and what could be redone is let go.
            assert_eq!(last.applied.revision, 4);
            assert_eq!(history.gesture(), None);
            assert!(!history.can_undo());
            assert!(!history.can_redo());
            // One ended by another transaction leaves none either.
            drag(&mut history, "1:g2", 50, false).unwrap();
            drag(&mut history, "1:g2", 0, false).unwrap();
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            history.undo("agent").unwrap().unwrap();
            assert!(!history.can_undo());
            assert_eq!(history.end_gesture(), None);
        }

        #[test]
        fn a_gesture_takes_a_revision_since_it_began_and_others_take_only_the_latest() {
            let mut history = History::new(Project::sample());
            history.apply(vec![insert("A1", 100, 10)], "agent").unwrap();
            for start in [200, 210, 220] {
                drag(&mut history, "1:g1", start, false).unwrap();
            }
            assert_eq!(history.revision(), 4);
            for revision in 1..=4 {
                assert!(history.takes_revision(revision, Some("1:g1")));
            }
            assert!(!history.takes_revision(0, Some("1:g1")));
            assert!(!history.takes_revision(5, Some("1:g1")));
            assert!(!history.takes_revision(3, Some("1:g2")));
            assert!(!history.takes_revision(3, None));
            assert!(history.takes_revision(4, None));
            history.end_gesture();
            assert!(!history.takes_revision(3, Some("1:g1")));
        }

        #[test]
        fn a_refused_transaction_of_a_gesture_changes_nothing_and_it_goes_on() {
            let mut history = History::new(Project::sample());
            drag(&mut history, "1:g1", 200, false).unwrap();
            let before = history.project().clone();
            let refused = history.change_in_gesture(
                vec![Change::Op(move_to("c9", "V1", 300))],
                "desktop",
                &mut |change, _: &[Op]| change,
                "1:g1",
                false,
            );
            assert!(refused.is_err());
            assert_eq!(history.project(), &before);
            assert_eq!(history.revision(), 1);
            assert!(drag(&mut history, "1:g1", 210, false).unwrap().merged);
            // A refused transaction of another gesture does not end this one.
            assert!(history
                .change_in_gesture(vec![], "agent", &mut |c, _: &[Op]| c, "2:g", false)
                .is_err());
            assert!(drag(&mut history, "1:g1", 220, true).unwrap().merged);
            assert_eq!(history.gesture(), None);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(start_of_c1(&history), 0);
            assert!(!history.can_undo());
        }

        #[test]
        fn a_change_of_the_engine_does_not_end_a_gesture() {
            let mut history = History::new(Project::sample());
            drag(&mut history, "1:g1", 200, false).unwrap();
            let proxy = Op::SetProxy {
                media: "m1".into(),
                proxy: None,
            };
            history.apply_unrecorded(vec![proxy], "engine").unwrap();
            assert!(drag(&mut history, "1:g1", 210, false).unwrap().merged);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(start_of_c1(&history), 0);
        }
    }

    mod snapshots {
        use super::super::*;
        use super::{insert, move_to, with_next_id_of};

        /// Move c1 on V1 to `start`, as part of the gesture `1:g1`.
        fn drag(history: &mut History, start: i64) -> Result<Changed, TransactionError> {
            history.change_in_gesture(
                vec![Change::Op(move_to("c1", "V1", start))],
                "desktop",
                &mut |change, _: &[Op]| change,
                "1:g1",
                false,
            )
        }

        #[test]
        fn a_snapshot_goes_on_seeing_its_revision_through_an_edit_an_undo_and_a_redo() {
            let mut history = History::new(Project::sample());
            let first = history.snapshot();
            history
                .apply(vec![insert("V1", 100, 50)], "desktop")
                .unwrap();
            let second = history.snapshot();
            history.undo("desktop").unwrap().unwrap();
            let third = history.snapshot();
            history.redo("desktop").unwrap().unwrap();
            let fourth = history.snapshot();
            // Each revision is a project of its own, behind a pointer of its own.
            assert!(!Arc::ptr_eq(&first, &second));
            assert!(!Arc::ptr_eq(&second, &third));
            assert!(!Arc::ptr_eq(&third, &fourth));
            assert!(!Arc::ptr_eq(&first, &third));
            assert!(!Arc::ptr_eq(&second, &fourth));
            // And none was changed where it was: whoever took one still sees its revision.
            assert_eq!(*first, Project::sample());
            assert_eq!(second.timelines[0].tracks[0].clips.len(), 2);
            assert_eq!(*third, with_next_id_of(&first, &second));
            assert_eq!(fourth, second);
            // What is taken now is what the history holds, and it holds nothing else of it.
            assert!(Arc::ptr_eq(&fourth, &history.snapshot()));
            assert_eq!(history.project(), &*fourth);
            assert_eq!(Arc::strong_count(&fourth), 2);
            // The revisions before are held by this test alone: no step keeps a project.
            assert_eq!(Arc::strong_count(&first), 1);
            assert_eq!(Arc::strong_count(&second), 1);
            assert_eq!(Arc::strong_count(&third), 1);
        }

        #[test]
        fn what_is_refused_leaves_the_very_project_that_was_published() {
            let mut history = History::new(Project::sample());
            let held = history.snapshot();
            // The second operation overlaps c1, after the first was applied to the candidate.
            let ops = vec![insert("V1", 100, 50), insert("V1", 20, 10)];
            assert!(history.apply(ops.clone(), "agent").is_err());
            assert!(Arc::ptr_eq(&held, &history.snapshot()));
            // The same as changes, and as changes of a gesture.
            let changes: Vec<Change> = ops.into_iter().map(Change::Op).collect();
            assert!(history
                .change(changes.clone(), "agent", |change, _| change)
                .is_err());
            assert!(Arc::ptr_eq(&held, &history.snapshot()));
            assert!(history
                .change_in_gesture(changes, "agent", &mut |c, _: &[Op]| c, "2:g", true)
                .is_err());
            assert!(Arc::ptr_eq(&held, &history.snapshot()));
            // One that is empty, and a change of the engine that names a clip that is not there.
            assert_eq!(history.apply(vec![], "agent"), Err(TransactionError::Empty));
            assert!(history
                .apply_unrecorded(vec![move_to("c9", "V1", 300)], "engine")
                .is_err());
            assert!(Arc::ptr_eq(&held, &history.snapshot()));
            // Nothing to undo or to redo makes no project either.
            assert_eq!(history.undo("agent"), None);
            assert_eq!(history.redo("agent"), None);
            assert!(Arc::ptr_eq(&held, &history.snapshot()));
            assert_eq!(*held, Project::sample());
            assert_eq!(history.revision(), 0);
            // The history and this test hold it: every candidate was let go.
            assert_eq!(Arc::strong_count(&held), 2);
        }

        #[test]
        fn a_gesture_keeps_the_project_before_it_by_its_pointer_and_lets_it_go_as_it_ends() {
            let mut history = History::new(Project::sample());
            let before = history.snapshot();
            assert_eq!(Arc::strong_count(&before), 2);
            drag(&mut history, 200).unwrap();
            // The very project that was published before the gesture, not a copy of it; the
            // history itself has gone on to the next.
            let kept = &history.gesture.as_ref().unwrap().before;
            assert!(Arc::ptr_eq(kept, &before));
            assert_eq!(Arc::strong_count(&before), 2);
            drag(&mut history, 210).unwrap();
            let kept = &history.gesture.as_ref().unwrap().before;
            assert!(Arc::ptr_eq(kept, &before));
            assert_eq!(Arc::strong_count(&before), 2);
            // As the gesture ends, only this test holds it: the step keeps operations.
            assert_eq!(history.end_gesture(), Some(true));
            assert_eq!(Arc::strong_count(&before), 1);
            assert_eq!(Arc::strong_count(&history.snapshot()), 2);
        }

        #[test]
        fn a_gesture_let_go_where_it_began_leaves_no_step_though_it_made_ids_meanwhile() {
            // The project before the gesture is compared but for `next_id`, and is not changed
            // to be compared: whoever holds it sees it as it was.
            let mut history = History::new(Project::sample());
            let before = history.snapshot();
            let add = Change::Op(insert("V1", 100, 50));
            let changed = history
                .change_in_gesture(vec![add], "desktop", &mut |c, _: &[Op]| c, "1:g1", false)
                .unwrap();
            let Op::InsertClip { clip, .. } = &changed.applied.done[0] else {
                panic!("{changed:?}");
            };
            let remove = Change::Op(Op::RemoveClip {
                timeline: "t1".into(),
                id: clip.id.clone(),
            });
            history
                .change_in_gesture(vec![remove], "desktop", &mut |c, _: &[Op]| c, "1:g1", true)
                .unwrap();
            assert!(!history.can_undo());
            assert_eq!(history.project().next_id, 4);
            assert_eq!(before.next_id, 3);
            assert_eq!(*before, Project::sample());
        }
    }

    mod bytes {
        use super::super::*;
        use super::{insert, move_to, timeline};

        /// Move c1 on V1 to `start`, as part of the gesture `1:g1`.
        fn drag(history: &mut History, start: i64) -> Result<Changed, TransactionError> {
            history.change_in_gesture(
                vec![Change::Op(move_to("c1", "V1", start))],
                "desktop",
                &mut |change, _: &[Op]| change,
                "1:g1",
                false,
            )
        }

        /// How many steps can be undone, undoing them all.
        fn undone(history: &mut History) -> usize {
            let mut undone = 0;
            while let Some(result) = history.undo("agent") {
                result.unwrap();
                undone += 1;
            }
            undone
        }

        #[test]
        fn a_step_is_counted_by_what_its_operations_and_their_inverses_are_written_at() {
            let small = insert("A1", 100, 1);
            let large = timeline();
            let remove = Op::RemoveClip {
                timeline: "t1".into(),
                id: "c3".into(),
            };
            // An operation: itself, and what it is written at.
            let itself = std::mem::size_of::<Op>();
            let written = serde_json::to_vec(&small).unwrap().len();
            assert_eq!(
                step_bytes(std::slice::from_ref(&small), &[]),
                itself + written
            );
            // An inverse is counted as an operation is, and no operation is nothing.
            assert_eq!(
                step_bytes(&[], std::slice::from_ref(&small)),
                itself + written
            );
            assert_eq!(step_bytes(&[], &[]), 0);
            // What holds more is counted for more.
            let of_small = step_bytes(std::slice::from_ref(&small), &[]);
            let of_large = step_bytes(std::slice::from_ref(&large), &[]);
            assert!(of_large > of_small, "{of_large} {of_small}");
            // A step is the sum of its operations and of its inverses: what a gesture adds to
            // its step is counted as it would be were the step counted whole.
            let of_remove = step_bytes(&[], std::slice::from_ref(&remove));
            let whole = step_bytes(&[small.clone(), large.clone()], &[remove.clone(), small]);
            assert_eq!(whole, 2 * of_small + of_large + of_remove);
            // And it is counted the same each time.
            assert_eq!(
                step_bytes(std::slice::from_ref(&large), std::slice::from_ref(&remove)),
                of_large + of_remove
            );
        }

        #[test]
        fn the_history_counts_each_step_that_it_keeps_to_undo() {
            let mut history = History::new(Project::sample());
            assert_eq!(history.undo_bytes(), 0);
            history.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            let one = history.undo_bytes();
            let kept = &history.undo.back().unwrap().step;
            assert_eq!(one, step_bytes(&kept.done, &kept.inverse));
            history.apply(vec![insert("A1", 101, 1)], "agent").unwrap();
            assert_eq!(history.undo_bytes(), 2 * one);
            // A step that was undone is kept to be redone, not to be undone.
            history.undo("agent").unwrap().unwrap();
            assert_eq!(history.undo_bytes(), one);
            history.redo("agent").unwrap().unwrap();
            assert_eq!(history.undo_bytes(), 2 * one);
            // What a gesture adds to its step is counted with it.
            drag(&mut history, 200).unwrap();
            let with_one = history.undo_bytes();
            drag(&mut history, 210).unwrap();
            let kept = &history.undo.back().unwrap().step;
            assert_eq!(kept.done.len(), 2);
            assert_eq!(
                history.undo_bytes(),
                2 * one + step_bytes(&kept.done, &kept.inverse)
            );
            assert!(history.undo_bytes() > with_one);
        }

        #[test]
        fn the_oldest_steps_are_let_go_beyond_the_bytes_that_are_kept() {
            // What one step of this kind holds.
            let mut one = History::new(Project::sample());
            one.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            let each = one.undo_bytes();
            assert!(each > 0);
            // Room for three such steps and half of one more, with any number of steps.
            let room = 3 * each + each / 2;
            let mut history = History::with_limits(Project::sample(), HISTORY_MOST, room);
            for at in 0..5 {
                history
                    .apply(vec![insert("A1", 100 + at, 1)], "agent")
                    .unwrap();
                assert!(history.undo_bytes() <= room);
            }
            assert_eq!(undone(&mut history), 3);
            // The two oldest steps were let go, so their clips are still there.
            assert_eq!(history.project().timelines[0].tracks[1].clips.len(), 3);
        }

        #[test]
        fn whichever_of_the_steps_and_the_bytes_is_reached_first_lets_steps_go() {
            let mut one = History::new(Project::sample());
            one.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            let each = one.undo_bytes();
            // Room for ten steps by their bytes, and for two by their number; and the other
            // way about.
            for (most, room, kept) in [(2, 10 * each, 2), (10, 2 * each + each / 2, 2)] {
                let mut history = History::with_limits(Project::sample(), most, room);
                for at in 0..5 {
                    history
                        .apply(vec![insert("A1", 100 + at, 1)], "agent")
                        .unwrap();
                }
                assert_eq!(undone(&mut history), kept, "{most} {room}");
            }
            // And the history that an engine makes keeps a thousand steps and a gibibyte.
            let history = History::new(Project::sample());
            assert_eq!((history.most, history.most_bytes), (1000, 1 << 30));
        }

        #[test]
        fn the_latest_step_is_kept_though_it_alone_holds_more_than_is_kept() {
            let mut history = History::with_limits(Project::sample(), HISTORY_MOST, 1);
            history.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            assert!(history.can_undo());
            assert!(history.undo_bytes() > 1);
            history.apply(vec![insert("A1", 101, 1)], "agent").unwrap();
            // The step before it was let go: one undo, and the first clip is still there.
            history.undo("agent").unwrap().unwrap();
            assert!(!history.can_undo());
            assert_eq!(history.project().timelines[0].tracks[1].clips.len(), 2);
            assert!(history.can_redo());
        }

        #[test]
        fn a_gesture_that_grows_lets_go_of_the_steps_before_it_and_never_of_its_own() {
            // Room for a step and the first change of a gesture after it, and no more.
            let mut measured = History::new(Project::sample());
            measured.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            drag(&mut measured, 200).unwrap();
            let room = measured.undo_bytes();
            let mut history = History::with_limits(Project::sample(), HISTORY_MOST, room);
            history.apply(vec![insert("A1", 100, 1)], "agent").unwrap();
            drag(&mut history, 200).unwrap();
            assert_eq!(history.undo.len(), 2);
            // The gesture goes on, and its step grows: the step before it is let go.
            assert!(drag(&mut history, 210).unwrap().merged);
            assert_eq!(history.undo.len(), 1);
            assert!(drag(&mut history, 220).unwrap().merged);
            assert_eq!(history.end_gesture(), Some(true));
            // The whole gesture is undone, and then there is nothing more to undo: the clip of
            // the step that was let go is still there.
            history.undo("agent").unwrap().unwrap();
            assert!(!history.can_undo());
            let tracks = &history.project().timelines[0].tracks;
            assert_eq!(tracks[0].clips[0].start, 0);
            assert_eq!(tracks[1].clips.len(), 2);
        }
    }

    mod edits {
        use super::super::*;
        use super::with_next_id_of;
        use crate::edit::fixture::{self, cues, lock};
        use crate::edit::{Change, CueItem, Edit, EditError};
        use crate::project::TrackKind;

        fn add_cue(start: i64) -> Edit {
            Edit::AddCue {
                timeline: "t1".into(),
                track: "S1".into(),
                start,
                length: 10,
                text: "again".into(),
            }
        }

        #[test]
        fn a_transaction_of_edits_is_one_step_that_is_undone_and_redone() {
            let start = fixture::project();
            let mut history = History::new(start.clone());
            let item = CueItem {
                start: 0,
                length: 5,
                text: "one".into(),
                words: Vec::new(),
            };
            let edits = vec![
                Edit::CuesFrom {
                    timeline: "t1".into(),
                    track: "S1".into(),
                    items: vec![item],
                },
                Edit::RemoveTrack {
                    timeline: "t1".into(),
                    track: "A2".into(),
                },
            ];
            let changed = history.edit(edits, "agent").unwrap();
            let after = history.project().clone();
            assert_eq!(cues(&after, "S1"), [("q10".into(), 0, 5)]);
            // Two subtitles taken away and one put on, then the track taken away.
            assert_eq!(changed.parts, [0..3, 3..4]);
            assert_eq!(changed.applied.done.len(), 4);
            assert_eq!(history.revision(), 1);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(history.project(), &with_next_id_of(&start, &after));
            assert!(!history.can_undo());
            history.redo("desktop").unwrap().unwrap();
            assert_eq!(history.project(), &after);
        }

        #[test]
        fn a_later_edit_names_what_an_earlier_one_made() {
            let mut history = History::new(fixture::project());
            let set = Edit::SetCue {
                timeline: "t1".into(),
                id: "q10".into(),
                start: Some(60),
                length: None,
                text: None,
                words: None,
            };
            history.edit(vec![add_cue(50), set], "agent").unwrap();
            assert_eq!(cues(history.project(), "S1")[1], ("q10".into(), 60, 10));
        }

        #[test]
        fn operations_and_edits_are_applied_in_one_transaction() {
            let mut history = History::new(fixture::project());
            let track = Edit::AddTrack {
                timeline: "t1".into(),
                kind: TrackKind::Subtitle,
                index: None,
                name: None,
                language: None,
            };
            let both = vec![Change::Edit(track), Change::Op(lock("S2"))];
            let changed = history
                .change(both, "desktop", |change, done| {
                    assert!(done.len() <= 1);
                    change
                })
                .unwrap();
            assert_eq!(changed.parts, [0..1, 1..2]);
            assert!(matches!(changed.applied.done[1], Op::SetTrack { .. }));
        }

        #[test]
        fn a_refused_edit_takes_back_the_whole_transaction_and_names_its_place() {
            let start = fixture::project();
            let mut history = History::new(start.clone());
            let changes = vec![
                Change::Edit(add_cue(50)),
                Change::Op(lock("S1")),
                Change::Edit(add_cue(70)),
            ];
            let error = history
                .change(changes, "agent", |change, _| change)
                .unwrap_err();
            assert_eq!(
                error,
                TransactionError::Edit {
                    index: 2,
                    error: EditError::Locked { track: "S1".into() },
                }
            );
            let written = serde_json::to_value(&error).unwrap();
            assert_eq!(written["index"], 2);
            assert_eq!(written["reason"], "locked");
            assert_eq!(
                written["message"],
                "operation 2 of the transaction was refused: track S1 is locked"
            );
            assert_eq!(history.project(), &start);
            assert_eq!(history.revision(), 0);
            assert_eq!(history.edit(vec![], "agent"), Err(TransactionError::Empty));
        }
    }

    /// The sample with a second timeline, and so a second of everything that a trim of `c1`
    /// does not touch.
    fn with_another_timeline() -> History {
        let mut history = History::new(Project::sample());
        history.apply(vec![timeline()], "agent").unwrap();
        history
    }

    /// Trim `c1` of t1 to its first 50 frames.
    fn trim_c1() -> Op {
        Op::TrimClip {
            timeline: "t1".into(),
            id: "c1".into(),
            source_in: None,
            start: 0,
            length: 50,
        }
    }

    #[test]
    fn a_trim_shares_with_the_project_before_it_all_but_its_timeline_track_and_clip() {
        let mut history = with_another_timeline();
        let before = history.snapshot();
        history.apply(vec![trim_c1()], "agent").unwrap();
        let after = history.project();
        let path = Unshared {
            timelines: 1,
            tracks: 1,
            clips: 1,
            media: 0,
            photos: 0,
        };
        assert_eq!(Unshared::of(&before, after), path);
        assert!(Shared::ptr_eq(&before.timelines[1], &after.timelines[1]));
        let (was, now) = (&before.timelines[0], &after.timelines[0]);
        assert!(Shared::ptr_eq(&was.tracks[1], &now.tracks[1]));
        assert!(Shared::ptr_eq(&before.media[0], &after.media[0]));
        assert_eq!(now.tracks[0].clips[0].length, 50);
        assert_eq!(was.tracks[0].clips[0].length, 100);
    }

    #[test]
    fn an_undo_shares_with_the_project_before_it_all_but_what_it_puts_back() {
        let mut history = with_another_timeline();
        let first = history.snapshot();
        history.apply(vec![trim_c1()], "agent").unwrap();
        let trimmed = history.snapshot();
        history.undo("agent").unwrap().unwrap();
        let path = Unshared {
            timelines: 1,
            tracks: 1,
            clips: 1,
            media: 0,
            photos: 0,
        };
        assert_eq!(Unshared::of(&trimmed, history.project()), path);
        assert_eq!(history.project(), &*first);
    }

    #[test]
    fn a_change_that_is_refused_leaves_the_project_as_it_was_in_memory() {
        let mut history = with_another_timeline();
        let before = history.snapshot();
        // Overlaps c1 on V1.
        let error = history.apply(vec![trim_c1(), insert("V1", 20, 10)], "agent");
        assert!(error.is_err());
        assert_eq!(
            Unshared::of(&before, history.project()),
            Unshared::default()
        );
    }

    mod ripples {
        use super::super::*;
        use super::with_next_id_of;
        use crate::edit::fixture::{self, clips, lock, with};
        use crate::edit::{Change, Edge, Edit, EditError};

        fn ripple_delete(clip: &str) -> Edit {
            Edit::RippleDelete {
                timeline: "t1".into(),
                clips: vec![clip.into()],
                linked: true,
                grouped: false,
            }
        }

        fn trim(clip: &str, delta: i64) -> Edit {
            Edit::Trim {
                timeline: "t1".into(),
                clip: clip.into(),
                edge: Edge::Out,
                delta,
                ripple: false,
                linked: false,
            }
        }

        #[test]
        fn a_transaction_of_edits_is_one_step_of_operations_that_is_undone_and_redone() {
            let start = with(fixture::project(), vec![lock("V2"), lock("S1")]);
            let mut history = History::new(start.clone());
            let changed = history
                .edit(vec![ripple_delete("c1"), ripple_delete("c3")], "agent")
                .unwrap();
            let after = history.project().clone();
            assert_eq!(clips(&after, "V1"), []);
            // Two removals and two moves for the first edit, two removals for the second.
            assert_eq!(changed.parts, [0..4, 4..6]);
            assert_eq!(changed.applied.done.len(), 6);
            assert_eq!(changed.clamped, Vec::<usize>::new());
            assert_eq!(history.revision(), 1);
            history.undo("desktop").unwrap().unwrap();
            assert_eq!(history.project(), &with_next_id_of(&start, &after));
            assert!(!history.can_undo());
            history.redo("desktop").unwrap().unwrap();
            assert_eq!(history.project(), &after);
        }

        #[test]
        fn a_later_edit_is_worked_out_against_what_the_earlier_ones_left() {
            let mut history = History::new(fixture::project());
            // The first trim takes c3 to 170; the second goes from there to the end of m1.
            let changed = history
                .edit(vec![trim("c3", 20), trim("c3", 50)], "agent")
                .unwrap();
            assert_eq!(
                clips(history.project(), "V1")[1],
                ("c3".into(), 100, 100, 150)
            );
            assert_eq!(changed.clamped, [1]);
        }

        #[test]
        fn operations_and_edits_are_applied_in_one_transaction() {
            let mut history = History::new(fixture::project());
            let locks = [lock("V2"), lock("S1")].map(Change::Op);
            let delete = Change::Edit(ripple_delete("c3"));
            // c3 would be blocked by c5 on V2 and q7 on S1, but they are locked first.
            let all = [locks.to_vec(), vec![delete]].concat();
            let changed = history.change(all, "desktop", |change, _| change).unwrap();
            assert_eq!(changed.parts[..2], [0..1, 1..2]);
            assert!(matches!(changed.applied.done[0], Op::SetTrack { .. }));
        }

        #[test]
        fn a_refused_edit_takes_back_the_whole_transaction_and_names_its_place() {
            let start = fixture::project();
            let mut history = History::new(start.clone());
            let error = history
                .edit(vec![trim("c3", 20), ripple_delete("c3")], "agent")
                .unwrap_err();
            assert_eq!(
                error,
                TransactionError::Edit {
                    index: 1,
                    error: EditError::RippleBlocked {
                        track: "V2".into(),
                        clip: "c5".into(),
                    },
                }
            );
            let written = serde_json::to_value(&error).unwrap();
            assert_eq!(written["index"], 1);
            assert_eq!(written["reason"], "ripple_blocked");
            assert_eq!(
                written["message"],
                "operation 1 of the transaction was refused: c5 on track V2 is in the way of the \
                 ripple"
            );
            assert_eq!(history.project(), &start);
            assert_eq!(history.revision(), 0);
            assert_eq!(history.edit(vec![], "agent"), Err(TransactionError::Empty));
        }
    }
}
