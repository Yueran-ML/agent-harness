//! `project.get`: the whole project, written off the lock of the engine, once for each revision
//! that is asked for, and shared by every connection that asks for that revision while it is
//! being written or sent.
//!
//! The answer is the same, byte for byte, as when the project was written into it under the
//! lock: `{"jsonrpc":"2.0","id":…,"result":{"revision":…,"next_id":…,"project":…}}`, compact,
//! and a newline.

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use columbina_model::Project;
use serde_json::value::RawValue;

use crate::rpc::Line;

/// The project of one revision as the answer holds it, compact JSON; empty until it is written.
pub(super) type Writing = OnceLock<Box<RawValue>>;

/// The project that is being written for `project.get`, or was written and is still held by an
/// answer that is not yet made: a connection that asks for the same revision meanwhile waits
/// for it rather than writing it again. Once every answer is made, the writing is let go.
#[derive(Default)]
pub(super) struct Shared {
    latest: Mutex<Option<Latest>>,
}

/// The writing that was begun last.
struct Latest {
    revision: u64,
    project: Weak<Project>,
    writing: Weak<Writing>,
}

impl Shared {
    /// The writing of `project`, the project of `revision`: the one that was begun for it,
    /// where an answer still holds it, else a new one.
    pub(super) fn of(&self, revision: u64, project: &Arc<Project>) -> Arc<Writing> {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let begun = latest
            .as_ref()
            .filter(|latest| {
                latest.revision == revision
                    && Weak::ptr_eq(&latest.project, &Arc::downgrade(project))
            })
            .and_then(|latest| latest.writing.upgrade());
        if let Some(begun) = begun {
            return begun;
        }
        let writing = Arc::new(OnceLock::new());
        *latest = Some(Latest {
            revision,
            project: Arc::downgrade(project),
            writing: Arc::downgrade(&writing),
        });
        writing
    }
}

/// The project as the answer holds it: written here, unless it was written already, or is
/// being written by another thread, which is then waited for.
pub(super) fn written<'a>(writing: &'a Writing, project: &Project) -> &'a RawValue {
    writing.get_or_init(|| {
        serde_json::value::to_raw_value(project).expect("a project is written as JSON")
    })
}

/// The line that answers the request `id` (its JSON as it was sent) with the project of
/// `revision`, written: what `rpc::result_line` writes of the answer, made in one allocation.
pub(super) fn line(id: &str, revision: u64, next_id: u64, project: &RawValue) -> Line {
    let head = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"revision\":{revision},\"next_id\":{next_id},\"project\":"
    );
    head.bytes()
        .chain(project.get().bytes())
        .chain(b"}}\n".iter().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::*;
    use crate::rpc;

    /// The answer as it was written before, the project in it.
    #[derive(Serialize)]
    struct Got<'a> {
        revision: u64,
        next_id: u64,
        project: &'a Project,
    }

    #[test]
    fn the_line_of_a_written_project_is_the_answer_as_it_was_written_with_the_project_in_it() {
        let project = Project::sample();
        let writing = Writing::new();
        for id in ["1", "\"a \\\"quoted\\\" id\"", "null", "-7", "1.5e3"] {
            let raw = RawValue::from_string(id.to_owned()).unwrap();
            let before = rpc::result_line(
                &raw,
                &Got {
                    revision: 12,
                    next_id: project.next_id,
                    project: &project,
                },
            );
            let now = line(id, 12, project.next_id, written(&writing, &project));
            assert_eq!(now, before, "{id}");
        }
    }

    #[test]
    fn a_revision_is_written_once_while_an_answer_holds_it_and_let_go_after() {
        let shared = Shared::default();
        let project = Arc::new(Project::sample());
        let first = shared.of(3, &project);
        let second = shared.of(3, &project);
        assert!(Arc::ptr_eq(&first, &second));
        written(&first, &project);
        assert!(second.get().is_some());
        // Another revision, or another project of the same number, is written anew.
        assert!(!Arc::ptr_eq(&shared.of(4, &project), &first));
        let other = Arc::new(Project::sample());
        let third = shared.of(4, &other);
        assert!(third.get().is_none());
        // Once no answer holds it, it is let go, and written again if it is asked for.
        drop((first, second, third));
        assert!(shared.of(4, &other).get().is_none());
    }
}
