use crate::model::Design;
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone)]
pub struct SharedDocument {
    design: Arc<Mutex<Design>>,
    revision: Arc<AtomicU64>,
    /// The editor window showing this document, if there is one.
    editor: Arc<OnceLock<eframe::egui::Context>>,
}

impl SharedDocument {
    pub fn new(design: Design) -> Self {
        Self {
            design: Arc::new(Mutex::new(design)),
            revision: Arc::new(AtomicU64::new(0)),
            editor: Arc::default(),
        }
    }

    /// Repaint this editor whenever another party changes the document.
    pub fn attach_editor(&self, context: &eframe::egui::Context) {
        let _ = self.editor.set(context.clone());
    }

    pub(crate) fn wake_editor(&self) {
        if let Some(context) = self.editor.get() {
            context.request_repaint();
        }
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, Design>, String> {
        self.design
            .lock()
            .map_err(|_| "Design state lock is poisoned".to_owned())
    }

    pub fn snapshot(&self) -> Result<(Design, u64), String> {
        // Read the revision under the same lock, or it could belong to a newer design.
        let design = self.lock()?;
        Ok((design.clone(), self.revision()))
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Apply an edit atomically. A failed edit leaves the document untouched, and the revision
    /// changes under the same lock so a concurrent GUI publish cannot discard the edit.
    pub fn update<T, E>(
        &self,
        edit: impl FnOnce(&mut Design) -> Result<T, E>,
    ) -> Result<Result<T, E>, String> {
        let mut design = self.lock()?;
        let mut draft = design.clone();
        let result = edit(&mut draft);
        if result.is_ok() && draft != *design {
            *design = draft;
            self.mark_changed();
            drop(design);
            self.wake_editor();
        }
        Ok(result)
    }

    fn mark_changed(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn replace_if_revision(&self, expected_revision: u64, design: &Design) -> Result<u64, u64> {
        let Ok(mut shared_design) = self.design.lock() else {
            return Err(self.revision.load(Ordering::Acquire));
        };
        let current_revision = self.revision.load(Ordering::Acquire);
        if current_revision != expected_revision {
            return Err(current_revision);
        }
        if *shared_design == *design {
            return Ok(current_revision);
        }
        *shared_design = design.clone();
        Ok(self.mark_changed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_gui_revision_cannot_overwrite_a_newer_document() {
        let document = SharedDocument::new(Design::default());
        let (mut stale_design, revision) = document.snapshot().unwrap();
        document.lock().unwrap().add_text("MCP".to_owned());
        document.mark_changed();

        stale_design.background.red = 0;
        assert_eq!(
            document.replace_if_revision(revision, &stale_design),
            Err(1)
        );
        assert_eq!(document.snapshot().unwrap().0.elements.len(), 3);
    }
}
