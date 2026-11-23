//! A thing of a project that copies of the project share until one of them changes it: the
//! timelines, tracks, clips, media and photos of a [`crate::project::Project`].
//!
//! A [`Shared`] holds its thing behind an [`Arc`]. It is read as the thing itself (by `Deref`),
//! copied by copying the pointer, and changed by `DerefMut`, which first copies the thing if
//! another copy of the project still holds it ([`Arc::make_mut`]). So a change to one clip
//! copies that clip, the list of pointers of its track, its track and the list of pointers of
//! its timeline, and nothing else of the project: the other timelines, tracks, clips, media and
//! photos stay the same in memory in the old project and the new.
//!
//! It is written and read exactly as the thing it holds, so a project is written byte for byte
//! as it was before things were shared. Two are equal if they hold the same thing in memory,
//! which is seen without looking at it, or else equal things.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A thing that copies of a project share until one of them changes it (see the module).
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    /// The thing, to be shared from now on.
    #[must_use]
    pub fn new(thing: T) -> Self {
        Self(Arc::new(thing))
    }

    /// Whether the two hold the same thing in memory, as a copy of a project holds what it was
    /// copied from until either changes it.
    #[must_use]
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        Arc::ptr_eq(&this.0, &other.0)
    }

    /// Where in memory its thing is: the same for two that hold the same thing.
    #[must_use]
    pub fn as_ptr(this: &Self) -> *const T {
        Arc::as_ptr(&this.0)
    }

    /// The pointer that it holds, to be kept beside it.
    #[must_use]
    pub fn arc(this: &Self) -> &Arc<T> {
        &this.0
    }
}

impl<T: Clone> Shared<T> {
    /// The thing itself: taken out if nothing else holds it, or else a copy of it.
    #[must_use]
    pub fn into_inner(this: Self) -> T {
        Arc::unwrap_or_clone(this.0)
    }

    /// The thing to change, copied first if another copy of the project still holds it. The
    /// same as `&mut *shared`.
    pub fn make_mut(this: &mut Self) -> &mut T {
        Arc::make_mut(&mut this.0)
    }
}

/// Each of the things, to be shared from now on.
#[must_use]
pub fn shared<T, I: IntoIterator<Item = T>>(things: I) -> Vec<Shared<T>> {
    things.into_iter().map(Shared::new).collect()
}

/// Each of the things, out of the pointers: taken out where nothing else holds one, or else
/// copied.
#[must_use]
pub fn unshared<T: Clone, I: IntoIterator<Item = Shared<T>>>(things: I) -> Vec<T> {
    things.into_iter().map(Shared::into_inner).collect()
}

impl<T> Clone for Shared<T> {
    /// Another pointer to the same thing: nothing of the thing is copied.
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    /// The thing to change, copied first if another copy of the project still holds it.
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> From<T> for Shared<T> {
    fn from(thing: T) -> Self {
        Self::new(thing)
    }
}

impl<T> AsRef<T> for Shared<T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

impl<T> Borrow<T> for Shared<T> {
    fn borrow(&self) -> &T {
        &self.0
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    /// The same thing in memory, or else equal things.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<T: Eq> Eq for Shared<T> {}

impl<T: Hash> Hash for Shared<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (*self.0).hash(state);
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    /// As the thing itself.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        (*self.0).fmt(formatter)
    }
}

impl<T: Serialize> Serialize for Shared<T> {
    /// As the thing itself.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (*self.0).serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    /// As the thing itself.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_holds_the_same_thing_until_it_is_changed() {
        let first = Shared::new(vec![1, 2, 3]);
        let mut second = first.clone();
        assert!(Shared::ptr_eq(&first, &second));
        second.push(4);
        assert!(!Shared::ptr_eq(&first, &second));
        assert_eq!(*first, [1, 2, 3]);
        assert_eq!(*second, [1, 2, 3, 4]);
    }

    #[test]
    fn a_thing_held_once_is_changed_in_place() {
        let mut only = Shared::new(vec![1]);
        let before = Arc::as_ptr(Shared::arc(&only));
        only.push(2);
        assert_eq!(Arc::as_ptr(Shared::arc(&only)), before);
    }

    #[test]
    fn equal_things_in_two_places_are_equal() {
        assert_eq!(
            Shared::new(String::from("a")),
            Shared::new(String::from("a"))
        );
        assert_ne!(
            Shared::new(String::from("a")),
            Shared::new(String::from("b"))
        );
    }

    #[test]
    fn it_is_written_and_read_as_the_thing_itself() {
        let things = shared([String::from("a"), String::from("b")]);
        let written = serde_json::to_string(&things).unwrap();
        assert_eq!(written, r#"["a","b"]"#);
        let read: Vec<Shared<String>> = serde_json::from_str(&written).unwrap();
        assert_eq!(read, things);
        assert_eq!(format!("{:?}", things[0]), r#""a""#);
    }
}
