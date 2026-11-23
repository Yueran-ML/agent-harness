//! What the benchmarks count of the model: how often a whole project is copied, how many
//! things a search of [`crate::resolve`] looks at, and how a whole project is read from the
//! bytes of its file: through a `serde_json::Value` of all of it, or straight.
//!
//! The counting is behind the feature `count`, which only tests turn on: without it the hooks
//! are empty functions, a project is copied by the derived `Clone` as it always was, and
//! nothing here is public. With it, each count is kept twice: for the thread that the thing
//! happened on, so that tests that run side by side on threads of their own do not see one
//! another ([`here`]), and for all threads together ([`everywhere`]), for what is copied on a
//! thread that the test did not start.
//!
//! Counts do not depend on how busy the machine is, which is why the benchmarks of large
//! projects rest on them rather than on times.

#[cfg(feature = "count")]
pub use counting::{everywhere, here, reset_here, Counted};

#[cfg(feature = "count")]
pub(crate) use counting::{copied, looked, parsed, valued};

/// A search of [`crate::resolve`] looked at one more thing. Nothing, without the feature
/// `count`.
#[cfg(not(feature = "count"))]
#[inline]
pub(crate) fn looked() {}

/// A whole project was read from a `serde_json::Value` of all of it. Nothing, without the
/// feature `count`.
#[cfg(not(feature = "count"))]
#[inline]
pub(crate) fn valued() {}

/// A whole project was read straight from the bytes of its file. Nothing, without the feature
/// `count`.
#[cfg(not(feature = "count"))]
#[inline]
pub(crate) fn parsed() {}

#[cfg(feature = "count")]
mod counting {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// What was counted.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Counted {
        /// How many times a whole project was copied: each `clone` of a
        /// [`crate::project::Project`]. Its timelines, media and photos are shared between
        /// copies (see [`crate::shared`]), so such a copy copies the lists of pointers to them
        /// and nothing of them: what a change then copies of them is counted apart, by
        /// `samples::large::Unshared`.
        pub copies: u64,
        /// How many things the searches of [`crate::resolve`] looked at: each clip, media or
        /// subtitle that a search over a list compared with what it sought.
        pub looks: u64,
        /// How many times a whole project was read from a `serde_json::Value` of all of it:
        /// each call of [`crate::project::Project::from_value_upgrading`].
        pub valued: u64,
        /// How many times a whole project was read straight from the bytes of its file: each
        /// that [`crate::project::Project::from_slice_with`] read.
        pub parsed: u64,
    }

    impl Counted {
        /// What was counted since `earlier`, which is an earlier count of the same kind.
        #[must_use]
        pub fn since(self, earlier: Counted) -> Counted {
            Counted {
                copies: self.copies - earlier.copies,
                looks: self.looks - earlier.looks,
                valued: self.valued - earlier.valued,
                parsed: self.parsed - earlier.parsed,
            }
        }
    }

    thread_local! {
        static COPIES: Cell<u64> = const { Cell::new(0) };
        static LOOKS: Cell<u64> = const { Cell::new(0) };
        static VALUED: Cell<u64> = const { Cell::new(0) };
        static PARSED: Cell<u64> = const { Cell::new(0) };
    }

    static ALL_COPIES: AtomicU64 = AtomicU64::new(0);
    static ALL_LOOKS: AtomicU64 = AtomicU64::new(0);
    static ALL_VALUED: AtomicU64 = AtomicU64::new(0);
    static ALL_PARSED: AtomicU64 = AtomicU64::new(0);

    /// A whole project was copied.
    pub(crate) fn copied() {
        COPIES.with(|copies| copies.set(copies.get() + 1));
        ALL_COPIES.fetch_add(1, Ordering::Relaxed);
    }

    /// A search looked at one more thing.
    pub(crate) fn looked() {
        LOOKS.with(|looks| looks.set(looks.get() + 1));
        ALL_LOOKS.fetch_add(1, Ordering::Relaxed);
    }

    /// A whole project was read from a `serde_json::Value` of all of it.
    pub(crate) fn valued() {
        VALUED.with(|valued| valued.set(valued.get() + 1));
        ALL_VALUED.fetch_add(1, Ordering::Relaxed);
    }

    /// A whole project was read straight from the bytes of its file.
    pub(crate) fn parsed() {
        PARSED.with(|parsed| parsed.set(parsed.get() + 1));
        ALL_PARSED.fetch_add(1, Ordering::Relaxed);
    }

    /// What this thread has counted, since it began or since [`reset_here`].
    #[must_use]
    pub fn here() -> Counted {
        Counted {
            copies: COPIES.with(Cell::get),
            looks: LOOKS.with(Cell::get),
            valued: VALUED.with(Cell::get),
            parsed: PARSED.with(Cell::get),
        }
    }

    /// What every thread of the program has counted since it began. Tests that run side by
    /// side all add to it: only a test that is alone in its program reads it for itself.
    #[must_use]
    pub fn everywhere() -> Counted {
        Counted {
            copies: ALL_COPIES.load(Ordering::Relaxed),
            looks: ALL_LOOKS.load(Ordering::Relaxed),
            valued: ALL_VALUED.load(Ordering::Relaxed),
            parsed: ALL_PARSED.load(Ordering::Relaxed),
        }
    }

    /// Begin the counts of this thread again at nought.
    pub fn reset_here() {
        COPIES.with(|copies| copies.set(0));
        LOOKS.with(|looks| looks.set(0));
        VALUED.with(|valued| valued.set(0));
        PARSED.with(|parsed| parsed.set(0));
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::project::Project;

        #[test]
        fn each_copy_of_a_project_is_counted_on_the_thread_that_made_it() {
            let project = Project::sample();
            let before = here();
            let copy = project.clone();
            let again = copy.clone();
            assert_eq!(again, project);
            assert_eq!(here().since(before).copies, 2);
            let elsewhere = std::thread::spawn(move || {
                let before = here();
                let _copy = again.clone();
                here().since(before).copies
            });
            assert_eq!(elsewhere.join().unwrap(), 1);
            assert_eq!(here().since(before).copies, 2);
        }
    }
}
