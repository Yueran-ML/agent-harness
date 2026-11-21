//! A project as whoever draws it or plays it is given it: shared already, by the pointer that
//! the engine publishes each revision behind, or a project of the caller's own.
//!
//! What draws a frame off screen or loads a timeline keeps the project while it works, behind a
//! pointer. Given the pointer that the history shares (`History::snapshot`), it keeps that one
//! and copies nothing, however large the project is; given a project by reference, as a caller
//! that made a project of its own gives it, it copies that project once, as it always did.

use std::sync::Arc;

use columbina_model::Project;

/// A project that can be kept behind a shared pointer.
pub trait Snapshot {
    /// The project, to be read where it is.
    fn project(&self) -> &Project;

    /// The project behind a pointer that can be kept: the pointer that it is shared by
    /// already, or else a copy of it behind a pointer of its own.
    fn shared(&self) -> Arc<Project>;
}

impl Snapshot for Project {
    fn project(&self) -> &Project {
        self
    }

    fn shared(&self) -> Arc<Project> {
        Arc::new(self.clone())
    }
}

impl Snapshot for Arc<Project> {
    fn project(&self) -> &Project {
        self
    }

    fn shared(&self) -> Arc<Project> {
        Arc::clone(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What something that keeps a project keeps of `held`.
    fn kept(held: &impl Snapshot) -> Arc<Project> {
        held.shared()
    }

    #[test]
    fn a_project_that_is_shared_is_kept_by_its_pointer_and_one_that_is_not_is_copied_once() {
        let shared = Arc::new(Project::sample());
        let taken = kept(&shared);
        assert!(Arc::ptr_eq(&taken, &shared));
        assert_eq!(Arc::strong_count(&shared), 2);
        assert!(std::ptr::eq(shared.project(), Arc::as_ptr(&shared)));

        let own = Project::sample();
        let copied = kept(&own);
        assert_eq!(*copied, own);
        assert!(!std::ptr::eq(Arc::as_ptr(&copied), &raw const own));
        assert_eq!(Arc::strong_count(&copied), 1);
        assert!(std::ptr::eq(own.project(), &raw const own));
    }
}
