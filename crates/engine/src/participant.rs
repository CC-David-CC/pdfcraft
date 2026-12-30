//! One PDF graph with actor-aware history. Reordering an edit must also repair
//! the intermediate snapshots. Otherwise the next undo can resurrect it.
use crate::history::{Editor, Keys, Scope};
use crate::{DocId, Document, EditError, Label, Session};
use pdfcraft_cos::{Document as Graph, ObjRef, Object};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Participant {
    #[default]
    Human,
    Agent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryMode {
    #[default]
    Separate,
    Shared,
}

thread_local! {
    static ACTOR: Cell<Participant> = const { Cell::new(Participant::Human) };
}

impl Participant {
    pub fn current() -> Self {
        ACTOR.get()
    }

    /// Synchronous scope for a single command. Never hold it across a
    /// frame or an await. Delayed edits carry their author from begin_edit.
    pub fn run<T>(self, f: impl FnOnce() -> T) -> T {
        struct Restore(Participant);
        impl Drop for Restore {
            fn drop(&mut self) {
                ACTOR.set(self.0);
            }
        }
        let _restore = Restore(ACTOR.replace(self));
        f()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Human => "Human",
            Self::Agent => "Agent",
        }
    }
}

impl HistoryMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Separate => "Separate",
            Self::Shared => "Shared",
        }
    }
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    pub step: crate::HistoryStep,
    pub lineage: std::sync::Arc<Vec<u64>>,
    pub label: Label,
    pub cos: Graph,
    pub keys: Keys,
    pub scope: Scope,
    pub author: Participant,
    pub owner: Participant,
    id: u64,
    /// A redo can survive an intervening edit by the other participant.
    pub basis: Option<Box<Basis>>,
}

#[derive(Clone)]
pub(crate) struct Basis {
    pub cos: Graph,
    pub keys: Keys,
    lineage: std::sync::Arc<Vec<u64>>,
    applied: Vec<u64>,
}

fn conflict() -> EditError {
    EditError::Invalid("These edits overlap or depend on each other. Review the PDF before changing history.".into())
}

// Check only newly written objects. A copied stream or annotation must
// never acquire a reference to an object absent after the rebase. Follow
// direct children iteratively, stopping at each indirect reference.
fn valid_references(obj: &Object, graph: &Graph) -> bool {
    let mut stack = vec![obj];
    while let Some(value) = stack.pop() {
        match value {
            Object::Ref(r) if !graph.accepted_generations(r.num).contains(&r.generation) => return false,
            Object::Array(values) => stack.extend(values),
            _ => {
                if let Some(dict) = value.as_dict() {
                    stack.extend(dict.iter().map(|(_, v)| v));
                }
            }
        }
    }
    true
}

// Keep an allocation's original number only when both older graphs have
// an unused slot. This handles independent insertions on different pages
// without transplanting streams into an unrelated or renumbered file.
fn project(base: &Graph, change: &Graph, onto: &Graph) -> Option<Graph> {
    if !Arc::ptr_eq(base.bytes(), change.bytes())
        || (!Arc::ptr_eq(base.bytes(), onto.bytes()) && !onto.bytes().starts_with(base.bytes().as_slice()))
        || base.trailer() != change.trailer()
        || base.version() != change.version()
        || base.full_save_required() != change.full_save_required()
    {
        return None;
    }
    let original = base.modified_objects().into_iter().collect::<BTreeSet<_>>();
    let other = onto.modified_objects().into_iter().collect::<BTreeSet<_>>();
    let mut numbers = original.clone();
    numbers.extend(change.modified_objects());
    let mut next = onto.clone();
    let mut updates = Vec::new();
    for number in numbers {
        let replacement = change.try_get(number).ok()?;
        if base.xref_entry(number).is_none() && !original.contains(&number) {
            if onto.xref_entry(number).is_some() || other.contains(&number) || change.generation(number) != 0 {
                return None;
            }
            next.set(ObjRef::new(number, 0), (*replacement).clone());
        } else {
            let old = base.try_get(number).ok()?;
            if old == replacement {
                continue;
            }
            let reference = ObjRef::new(number, base.generation(number));
            if ![base, change, onto].iter().all(|graph| graph.accepted_generations(number).contains(&reference.generation))
                || old != onto.try_get(number).ok()?
            {
                return None;
            }
            next.set_existing(reference, (*replacement).clone()).ok()?;
        }
        updates.push(replacement);
    }
    updates.iter().all(|obj| valid_references(obj, &next)).then_some(next)
}

fn merge(base: &Graph, target: &Graph, actual: &Graph) -> Result<Graph, EditError> {
    if [base, target, actual].iter().any(|g| g.encryption_changed() || g.permissions().is_some()) {
        return Err(conflict());
    }
    let pages = |graph| pdfcraft_organize::pages(graph).map_err(|_| conflict());
    let original = pages(base)?;
    if original != pages(target)? || original != pages(actual)? {
        return Err(conflict());
    }
    project(base, target, actual).or_else(|| project(base, actual, target)).ok_or_else(conflict)
}

impl Editor {
    pub(crate) fn record(&mut self, label: Label, cos: Graph, keys: Keys, scope: Scope, author: Participant) {
        Self::push_bounded(&mut self.undo, Snapshot { step: crate::HistoryStep::next(), lineage: self.redaction_lineage.clone(), label, cos, keys, scope, author, owner: author, id: next_id(), basis: None });
        self.redo.retain(|s| self.mode == HistoryMode::Separate && s.owner != author);
    }

    // An edit can keep the other participant's redo queue alive even
    // while this queue is full. Bound both directions on every transition.
    fn push_bounded(queue: &mut Vec<Snapshot>, step: Snapshot) {
        queue.push(step);
        if queue.len() > crate::history::MAX_UNDO {
            queue.remove(0);
        }
    }

    fn applied(&self) -> Vec<u64> {
        self.undo.iter().map(|s| s.id).collect()
    }

    fn index(&self, redo: bool, actor: Participant, targeted: bool) -> Option<usize> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.iter().rposition(|s| if targeted { s.author == Participant::Human } else { self.mode == HistoryMode::Shared || s.owner == actor })
    }

    /// Prepare both queues on a private copy. Only a successful document
    /// refresh commits the new queues and the corresponding graph together.
    pub(crate) fn step(&mut self, redo: bool, targeted: bool) -> Result<(Label, Scope), EditError> {
        let actor = if targeted { Participant::Human } else { Participant::current() };
        let index = self.index(redo, actor, targeted).ok_or(if redo { EditError::NothingToRedo } else { EditError::NothingToUndo })?;
        let mut step = if redo { self.redo.remove(index) } else { self.undo.remove(index) };
        let mut scope = step.scope;
        if Participant::current() == Participant::Agent
            && step.author == Participant::Human
            && (self.keys != step.keys || self.cos.encryption_changed() != step.cos.encryption_changed())
        {
            return Err(conflict());
        }
        // Never rebase through an applied redaction. An ordinary chronological
        // undo or redo restores the lineage together with the document.
        if let Some(basis) = step.basis.take() {
            if basis.applied != self.applied() {
                if basis.lineage != self.redaction_lineage || step.lineage != self.redaction_lineage || basis.keys != self.keys || basis.keys != step.keys {
                    return Err(conflict());
                }
                step.cos = merge(&basis.cos, &step.cos, &self.cos)?;
                scope = Scope::Full;
            }
        } else if let Some(first) = self.undo.get(index) {
            let base = first.cos.clone();
            if step.lineage != self.redaction_lineage || first.keys != step.keys || self.keys != step.keys {
                return Err(conflict());
            }
            let target = merge(&base, &step.cos, &self.cos)?;
            for (pos, later) in self.undo[index..].iter_mut().enumerate() {
                if later.keys != step.keys {
                    return Err(conflict());
                }
                later.cos = if pos == 0 { step.cos.clone() } else { merge(&base, &step.cos, &later.cos)? };
            }
            step.cos = target;
            scope = Scope::Full;
        }
        std::mem::swap(&mut self.redaction_lineage, &mut step.lineage);
        std::mem::swap(&mut self.cos, &mut step.cos);
        std::mem::swap(&mut self.keys, &mut step.keys);
        let label = step.label.clone();
        if redo {
            step.owner = step.author;
            Self::push_bounded(&mut self.undo, step);
        } else {
            step.owner = actor;
            step.basis = Some(Box::new(Basis { lineage: self.redaction_lineage.clone(), cos: self.cos.clone(), keys: self.keys.clone(), applied: self.applied() }));
            Self::push_bounded(&mut self.redo, step);
        }
        Ok((label, scope))
    }
}

impl Document {
    pub fn history_mode(&self) -> HistoryMode {
        self.editor.as_ref().map_or(HistoryMode::Separate, |e| e.mode)
    }

    /// Mode switches change who an undo can affect without changing PDF bytes.
    pub fn history_epoch(&self) -> u64 {
        self.editor.as_ref().map_or(0, |editor| editor.mode_epoch)
    }

    pub fn next_history_edit(&self, redo: bool, actor: Participant) -> Option<(Participant, &Label)> {
        let editor = self.editor.as_ref()?;
        let index = editor.index(redo, actor, false)?;
        let step = if redo { editor.redo.get(index)? } else { editor.undo.get(index)? };
        Some((step.author, &step.label))
    }

    pub fn latest_human_edit(&self) -> Option<(String, &Label)> {
        let editor = self.editor.as_ref()?;
        let step = editor.undo.iter().rev().find(|s| s.author == Participant::Human)?;
        Some((format!("{}-{}-{}-{}", self.id.0, self.generation, editor.mode_epoch, step.id), &step.label))
    }
}

impl Session {
    /// Native window IDs cannot alias an automation server’s own headless documents.
    pub fn reserve_window_ids(&mut self) {
        if self.next_id == 0 && self.docs.is_empty() {
            use std::hash::BuildHasher;
            let series = std::collections::hash_map::RandomState::new().hash_one(0_u64);
            self.next_id = (1 << 51) | (series & ((1 << 51) - 1));
        }
    }

    pub fn set_history_mode(&mut self, id: DocId, mode: HistoryMode) -> Result<(), EditError> {
        if Participant::current() != Participant::Human {
            return Err(EditError::Invalid("Only the person editing the PDF can change history mode.".into()));
        }
        let editor = self.doc_mut(id)?.editor.as_mut().ok_or(EditError::NoDocument)?;
        if editor.mode != mode {
            editor.mode = mode;
            editor.mode_epoch = next_id();
        }
        Ok(())
    }

    pub fn undo_human_edit(&mut self, id: DocId, edit_id: &str) -> Result<Label, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        if doc.latest_human_edit().is_none_or(|(token, _)| token != edit_id) {
            return Err(EditError::Invalid("The human edit is no longer current. Inspect the document again.".into()));
        }
        self.history_step(id, false, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Edit;
    use Participant::Agent;

    fn example() -> (Session, DocId) {
        let mut s = Session::new();
        let data = s.create_blank(350.0, 400.0, 3).unwrap();
        let id = s.open("test.pdf", None, data, None).unwrap();
        (s, id)
    }
    fn turn(s: &mut Session, id: DocId, page: usize) {
        s.apply(id, Edit::RotatePages { pages: vec![page], degrees: 90 }).unwrap();
    }
    fn angles(s: &Session, id: DocId) -> Vec<i64> {
        pdfcraft_organize::page_rotations(&s.get(id).unwrap().editor.as_ref().unwrap().cos).unwrap()
    }
    #[test]
    fn separate_history_rebases_intermediate_snapshots_and_redo() {
        let (mut s, id) = example();
        turn(&mut s, id, 0);
        Agent.run(|| {
            turn(&mut s, id, 1);
            turn(&mut s, id, 2);
        });
        s.undo(id).unwrap();
        assert_eq!(angles(&s, id), [0, 90, 90]);
        Agent.run(|| s.undo(id)).unwrap();
        assert_eq!(angles(&s, id), [0, 90, 0]);
        s.redo(id).unwrap();
        assert_eq!(angles(&s, id), [90, 90, 0]);
        Agent.run(|| s.redo(id)).unwrap();
        assert_eq!(angles(&s, id), [90, 90, 90]);
        Agent.run(|| {
            s.undo(id).unwrap();
            s.undo(id).unwrap();
        });
        assert_eq!(angles(&s, id), [90, 0, 0]);
        s.undo(id).unwrap();
        assert_eq!(angles(&s, id), [0, 0, 0]);
        assert!(!s.get(id).unwrap().dirty);
    }
    #[test]
    fn overlap_never_overwrites_a_later_turn_or_consumes_either_queue() {
        let (mut s, id) = example();
        turn(&mut s, id, 0);
        let token = s.get(id).unwrap().latest_human_edit().unwrap().0;
        Agent.run(|| turn(&mut s, id, 0));
        let generation = s.get(id).unwrap().edit_generation();
        assert!(s.undo(id).is_err());
        assert!(Agent.run(|| s.undo_human_edit(id, &token)).is_err());
        assert_eq!(s.get(id).unwrap().edit_generation(), generation);
        assert_eq!(angles(&s, id), [180, 0, 0]);
        Agent.run(|| s.undo(id)).unwrap();
        s.undo(id).unwrap();
        assert!(!s.get(id).unwrap().dirty);
    }
    #[test]
    fn targeted_undo_requires_a_fresh_inspection_and_keeps_human_redo() {
        let (mut s, id) = example();
        turn(&mut s, id, 0);
        let stale = s.get(id).unwrap().latest_human_edit().unwrap().0;
        Agent.run(|| turn(&mut s, id, 1));
        assert!(Agent.run(|| s.undo_human_edit(id, &stale)).is_err());
        let fresh = s.get(id).unwrap().latest_human_edit().unwrap().0;
        Agent.run(|| s.undo_human_edit(id, &fresh)).unwrap();
        assert_eq!(angles(&s, id), [0, 90, 0]);
        assert!(Agent.run(|| s.undo_human_edit(id, &fresh)).is_err());
        assert!(Agent.run(|| s.redo(id)).is_err());
        Agent.run(|| turn(&mut s, id, 2));
        s.redo(id).unwrap();
        assert_eq!(angles(&s, id), [90, 90, 90]);
        assert!(Agent.run(|| s.undo_human_edit(id, &fresh)).is_err());
    }
    #[test]
    fn history_mode_changes_invalidate_observed_edits_without_dirtying_the_document() {
        let (mut s, id) = example();
        s.set_history_mode(id, HistoryMode::Shared).unwrap();
        assert!(!s.get(id).unwrap().dirty);
        turn(&mut s, id, 0);
        let token = s.get(id).unwrap().latest_human_edit().unwrap().0;
        s.set_history_mode(id, HistoryMode::Separate).unwrap();
        s.set_history_mode(id, HistoryMode::Shared).unwrap();
        assert!(Agent.run(|| s.undo_human_edit(id, &token)).is_err());
        assert_eq!(angles(&s, id), [90, 0, 0]);
        s.undo(id).unwrap();
        assert!(!s.get(id).unwrap().dirty);
    }

    #[test]
    fn a_new_edit_invalidates_only_its_own_redo_in_separate_mode() {
        let (mut s, id) = example();
        turn(&mut s, id, 0);
        Agent.run(|| turn(&mut s, id, 1));
        s.undo(id).unwrap();
        Agent.run(|| s.undo(id)).unwrap();
        turn(&mut s, id, 2);
        assert!(s.redo(id).is_err());
        Agent.run(|| s.redo(id)).unwrap();
        assert_eq!(angles(&s, id), [0, 90, 90]);
        s.undo(id).unwrap();
        Agent.run(|| s.undo(id)).unwrap();
        s.set_history_mode(id, HistoryMode::Shared).unwrap();
        turn(&mut s, id, 0);
        assert!(s.redo(id).is_err());
        assert!(Agent.run(|| s.redo(id)).is_err());
        assert_eq!(angles(&s, id), [90, 0, 0]);
    }

    #[test]
    fn switching_preserves_order_and_assigns_redo_to_the_undoer() {
        let (mut s, id) = example();
        turn(&mut s, id, 0);
        Agent.run(|| turn(&mut s, id, 1));
        assert!(Agent.run(|| s.set_history_mode(id, HistoryMode::Shared)).is_err());
        s.set_history_mode(id, HistoryMode::Shared).unwrap();
        s.undo(id).unwrap();
        assert_eq!(angles(&s, id), [90, 0, 0]);
        s.set_history_mode(id, HistoryMode::Separate).unwrap();
        assert!(Agent.run(|| s.redo(id)).is_err());
        s.redo(id).unwrap();
        s.undo(id).unwrap();
        assert_eq!(angles(&s, id), [0, 90, 0]);
    }
}

#[cfg(test)]
mod allocation_tests {
    use super::*;
    use crate::{AddedText, Edit};
    use Participant::Agent;
    fn add(s: &mut Session, id: DocId, page: usize, word: &str) {
        s.apply(id, Edit::AddText { page, text: AddedText { rect: [20., 250., 180., 280.], text: word.to_owned(), ..Default::default() } }).unwrap();
    }
    fn contents(s: &Session, id: DocId) -> Vec<usize> {
        s.get(id).unwrap().added().iter().map(|a| a.page).collect()
    }
    #[test]
    fn inserting_text_on_two_pages_does_not_cross_the_history_boundary() {
        let mut s = Session::new();
        let data = s.create_blank(350., 400., 3).unwrap();
        let id = s.open("notes.pdf", None, data, None).unwrap();
        add(&mut s, id, 0, "Red");
        Agent.run(|| add(&mut s, id, 1, "Blue"));
        assert_eq!(contents(&s, id), [0, 1]);
        s.undo(id).unwrap();
        assert_eq!(contents(&s, id), [1]);
        let copy = s.save_bytes(id).unwrap();
        let second = s.open("copy.pdf", None, copy, None).unwrap();
        assert_eq!(contents(&s, second), [1]);
        Agent.run(|| s.undo(id)).unwrap();
        assert!(contents(&s, id).is_empty());
        s.redo(id).unwrap();
        assert_eq!(contents(&s, id), [0]);
        Agent.run(|| s.redo(id)).unwrap();
        assert_eq!(contents(&s, id), [0, 1]);
        s.undo(id).unwrap();
        assert_eq!(contents(&s, id), [1]);
    }
}
