//! Two-phase saves for asynchronous storage. A prepared write is not a saved document.

use std::sync::Arc;

use crate::{DocId, EditError, Session, history::Keys};

/// Opaque native state captured before an asynchronous write. It contains passwords when
/// needed to reopen an encrypted PDF: never serialize it or expose it through inspection.
/// Dropping it after a failed/cancelled write does not change the document.
#[derive(Clone)]
pub struct PreparedSave {
    document: DocId,
    incarnation: Arc<()>,
    generation: u64,
    saved_epoch: u64,
    bytes: Arc<Vec<u8>>,
    previous: Arc<Vec<u8>>,
    state: Option<(pdfcraft_cos::ReadState, Keys)>,
}

impl PreparedSave {
    pub fn document(&self) -> DocId {
        self.document
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The exact bytes that must be durably stored before acknowledgement.
    pub fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }
}

impl Session {
    /// Serialize and validate without marking anything saved. Permit at most one outstanding
    /// write per resource in the host; the saved-base check also rejects stale acknowledgements.
    pub fn prepare_save(&self, id: DocId) -> Result<PreparedSave, EditError> {
        let bytes = self.save_bytes(id)?;
        self.check_save(id, &bytes)?;
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        Ok(PreparedSave {
            document: id,
            incarnation: doc.incarnation.clone(),
            generation: doc.generation,
            saved_epoch: doc.save_epoch,
            bytes,
            previous: doc.saved_bytes(),
            state: doc.editor.as_ref().map(|e| (e.cos.read_state(), e.keys.clone())),
        })
    }

    /// Adopt a confirmed write, preserving subsequent editing and undo/redo. The path must
    /// come from the authorized storage result, never merely from the initial suggestion.
    /// Returns whether the current document is now clean. A stale/foreign token changes nothing.
    pub fn acknowledge_save(&mut self, prepared: PreparedSave, path: Option<String>) -> Result<bool, EditError> {
        let id = prepared.document;
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        if !Arc::ptr_eq(&prepared.incarnation, &doc.incarnation)
            || prepared.saved_epoch != doc.save_epoch
            || !Arc::ptr_eq(&prepared.previous, &doc.saved_bytes())
        {
            return Err(EditError::Invalid("the save belongs to another document or an obsolete saved base".into()));
        }
        if prepared.generation == doc.generation {
            self.mark_saved(id, prepared.bytes, path)?;
            return Ok(true);
        }
        let doc = self.doc_mut(id)?;
        let Some(editor) = doc.editor.as_ref() else {
            return Err(EditError::Invalid("the document's editing state changed while saving".into()));
        };
        let Some((state, keys)) = &prepared.state else {
            return Err(EditError::Invalid("the save did not capture an editable document".into()));
        };
        let saved = pdfcraft_cos::Document::open_with_password(prepared.bytes.clone(), keys.reopen.as_deref())
            .map_err(|e| EditError::Reopen(e.to_string()))?;
        // Work on a clone so a failed rebase cannot partially replace the live editor/history.
        let mut next = editor.clone();
        let incremental = prepared.bytes.starts_with(prepared.previous.as_slice());
        let rebase = |cos: &mut pdfcraft_cos::Document, current_keys: &Keys| -> Result<(), EditError> {
            if current_keys == keys && state.matches(cos) {
                let typed = pdfcraft_forms::password_values(cos);
                *cos = saved.clone();
                pdfcraft_forms::restore_password_values(cos, &typed).map_err(|e| EditError::Reopen(e.to_string()))?;
                if !typed.is_empty() && doc.info.xfa.is_some() {
                    let _ = super::xfa_sync_datasets(cos, doc.xfa_template.as_deref(), &mut None);
                }
            } else if !incremental {
                // A full rewrite may renumber objects. Never overlay an older graph onto its
                // new numbering; the next save must rewrite that graph deliberately as well.
                cos.require_full_save();
            }
            Ok(())
        };
        let renumbered = !incremental && !prepared.bytes.starts_with(next.cos.bytes().as_slice()) && &next.keys == keys && state.matches(&next.cos);
        rebase(&mut next.cos, &next.keys)?;
        for step in next.undo.iter_mut().chain(next.redo.iter_mut()) {
            rebase(&mut step.cos, &step.keys)?;
            if let Some(basis) = step.basis.as_mut() {
                rebase(&mut basis.cos, &basis.keys)?;
            }
        }
        next.saved = prepared.bytes;
        next.saved_keys = keys.clone();
        next.unsaved_file = false;
        next.as_opened = None;
        if renumbered {
            crate::js::replace_runtime(&mut doc.js_runtime);
        }
        doc.editor = Some(next);
        doc.save_epoch = doc.save_epoch.wrapping_add(1);
        if let Some(path) = path {
            doc.name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
            doc.path = Some(path);
        }
        Self::sync_dirty(doc);
        doc.generation += 1;
        // Rebased current content (e.g. an undo back to the prepared state) has the same
        // appearance. Refresh its working bytes so future recovery uses the confirmed base.
        if !doc.dirty {
            let refreshed = if renumbered { Self::refresh_renumbered(doc) } else { Self::refresh(doc) };
            refreshed.inspect_err(|_| Self::show_released(doc))?;
        }
        Ok(!doc.dirty)
    }

    /// Capture click-away edits in a disposable native session, without ending text editing or
    /// changing the live undo history. Opening scripts must not run a second time merely to
    /// checkpoint; password field values are removed by the existing autosave implementation.
    pub fn recovery_snapshot_with_edits(&self, id: DocId, edits: &[crate::Edit]) -> Result<crate::RecoverySnapshot, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        let password = doc.editor.as_ref().and_then(|e| e.keys.reopen.as_deref()).or(doc.password.as_deref());
        let mut scratch = Self {
            clock: self.clock,
            utc_offset: self.utc_offset,
            trust: self.trust.clone(),
            captions: self.captions.clone(),
            js_off: true,
            ..Self::default()
        };
        let copy = scratch.open(doc.name.clone(), doc.path.clone(), doc.bytes.clone(), password).map_err(|e| EditError::Reopen(e.to_string()))?;
        for edit in edits {
            scratch.apply(copy, edit.clone())?;
        }
        scratch.mark_recovered(copy, doc.path.clone());
        let mut snapshot = scratch.recovery_snapshot(copy).ok_or_else(|| EditError::Write("the recovery file could not be captured".into()))?;
        snapshot.doc = id;
        Ok(snapshot)
    }
}
