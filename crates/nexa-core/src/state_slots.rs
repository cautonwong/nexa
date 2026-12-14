//! Type-safe extensible state slots preventing `struct App` God-object bloat.
//!
//! Features register their own state structs dynamically via [`StateSlots`] rather than
//! adding fields to a monolithic root app struct.

use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Dynamic, type-safe state container keyed by [`TypeId`].
#[derive(Default)]
pub struct StateSlots {
    slots: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl std::fmt::Debug for StateSlots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateSlots")
            .field("count", &self.slots.len())
            .finish()
    }
}

impl StateSlots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a typed state slot, returning the previous value if present.
    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T) -> Option<T> {
        self.slots
            .insert(TypeId::of::<T>(), Box::new(value))
            .and_then(|old| old.downcast::<T>().ok())
            .map(|boxed| *boxed)
    }

    /// Borrows a typed state slot immutably.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.slots
            .get(&TypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
    }

    /// Borrows a typed state slot mutably.
    pub fn get_mut<T: Send + Sync + 'static>(&mut self) -> Option<&mut T> {
        self.slots
            .get_mut(&TypeId::of::<T>())
            .and_then(|v| v.downcast_mut::<T>())
    }

    /// Returns a mutable reference to the slot, initializing it via `init` if absent.
    pub fn get_or_insert_with<T: Send + Sync + 'static>(
        &mut self,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        let entry = self
            .slots
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(init()));
        // TypeId::of::<T>() uniquely guarantees the stored value is T.
        match entry.downcast_mut::<T>() {
            Some(val) => val,
            None => unreachable!("TypeId map invariant violated"),
        }
    }

    /// Removes and returns a typed state slot.
    pub fn remove<T: Send + Sync + 'static>(&mut self) -> Option<T> {
        self.slots
            .remove(&TypeId::of::<T>())
            .and_then(|old| old.downcast::<T>().ok())
            .map(|boxed| *boxed)
    }

    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.slots.contains_key(&TypeId::of::<T>())
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct FindBarState {
        query: String,
        active: bool,
    }

    #[derive(Debug, PartialEq, Eq)]
    struct SnoozeCounter(u32);

    #[test]
    fn state_slots_insert_mutate_and_remove_by_type() {
        let mut slots = StateSlots::new();
        assert!(slots.is_empty());

        slots.insert(FindBarState {
            query: "invoice".into(),
            active: true,
        });
        assert_eq!(slots.len(), 1);
        assert!(slots.contains::<FindBarState>());
        assert!(!slots.contains::<SnoozeCounter>());

        let counter = slots.get_or_insert_with(|| SnoozeCounter(0));
        counter.0 += 3;
        assert_eq!(slots.get::<SnoozeCounter>(), Some(&SnoozeCounter(3)));

        if let Some(fb) = slots.get_mut::<FindBarState>() {
            fb.active = false;
        }
        assert_eq!(
            slots.get::<FindBarState>().map(|f| (f.query.as_str(), f.active)),
            Some(("invoice", false))
        );

        let removed = slots.remove::<SnoozeCounter>();
        assert_eq!(removed, Some(SnoozeCounter(3)));
        assert_eq!(slots.len(), 1);
    }
}
