//! A small in-memory map with a size limit that, when full, forgets what was used least recently, instead of
//! everything at once. (Emptying the whole map made a source list that was still on screen stop working: its
//! sources were gone from the map `play` looks them up in.)

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub(crate) struct Lru<K, V> {
    entries: HashMap<K, Slot<V>>,
    capacity: usize,
    /// Moves on with every read or write, so a lower number means used longer ago.
    tick: AtomicU64,
}

struct Slot<V> {
    value: V,
    /// Atomic so a read through `&self` can still note the use.
    used: AtomicU64,
    expires: Option<Instant>,
}

impl<V> Slot<V> {
    fn live(&self, now: Instant) -> bool {
        self.expires.is_none_or(|t| now < t)
    }
}

impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { entries: HashMap::new(), capacity: capacity.max(1), tick: AtomicU64::new(0) }
    }

    fn next_tick(&self) -> u64 {
        self.tick.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The value, if it's there and hasn't expired; counts as a use.
    pub(crate) fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        self.entries.get(key).filter(|s| s.live(now)).map(|s| {
            s.used.store(self.next_tick(), Ordering::Relaxed);
            &s.value
        })
    }

    /// The value to change in place; counts as a use, and an expired entry found here is dropped on the spot.
    pub(crate) fn get_mut<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        let tick = self.next_tick();
        if self.entries.get(key).is_some_and(|s| !s.live(now)) {
            self.entries.remove(key);
            return None;
        }
        self.entries.get_mut(key).map(|s| {
            s.used.store(tick, Ordering::Relaxed);
            &mut s.value
        })
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        self.put(key, value, None);
    }

    /// Insert a value that stops being returned at `expires`.
    pub(crate) fn insert_until(&mut self, key: K, value: V, expires: Instant) {
        self.put(key, value, Some(expires));
    }

    fn put(&mut self, key: K, value: V, expires: Option<Instant>) {
        if !self.entries.contains_key(&key) && self.entries.len() >= self.capacity {
            self.make_room();
        }
        let used = AtomicU64::new(self.next_tick());
        self.entries.insert(key, Slot { value, used, expires });
    }

    /// Everything that hasn't expired.
    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        let now = Instant::now();
        self.entries.values().filter(move |s| s.live(now)).map(|s| &s.value)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Drop what has expired; if that isn't enough, the least recently used tenth (at least one), so the work of
    /// making room is done now and then rather than on every insert.
    fn make_room(&mut self) {
        let now = Instant::now();
        self.entries.retain(|_, s| s.live(now));
        if self.entries.len() < self.capacity {
            return;
        }
        let drop_count = (self.capacity / 10).max(1);
        let mut by_age: Vec<(u64, K)> = self.entries.iter().map(|(k, s)| (s.used.load(Ordering::Relaxed), k.clone())).collect();
        by_age.select_nth_unstable_by_key(drop_count - 1, |(used, _)| *used);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.entries.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn when_full_it_forgets_the_least_recently_used_not_everything() {
        let mut c = Lru::new(10);
        for i in 0..10 {
            c.insert(i, i);
        }
        *c.get_mut(&0).unwrap() += 100; // in use again: now the newest
        c.insert(10, 10);
        assert_eq!(c.len(), 10, "one made room for one");
        assert!(c.get(&1).is_none(), "the oldest went");
        assert_eq!(c.get(&0), Some(&100), "the one just used stayed");
        assert!((2..=10).all(|i| c.get(&i).is_some()), "everything else stayed");
    }

    #[test]
    fn expired_entries_make_room_first_and_are_never_returned() {
        let mut c = Lru::new(3);
        let past = Instant::now() - Duration::from_secs(1);
        c.insert_until("old", 1, past);
        c.insert("a", 2);
        c.insert("b", 3);
        assert!(c.get(&"old").is_none(), "expired");
        assert!(c.get_mut(&"old").is_none());
        assert_eq!(c.values().count(), 2);
        c.insert("c", 4);
        assert_eq!((c.get(&"a"), c.get(&"b"), c.get(&"c")), (Some(&2), Some(&3), Some(&4)), "the expired one made the room");
        let soon = Instant::now() + Duration::from_secs(60);
        c.insert_until("d", 5, soon);
        assert_eq!(c.get(&"d"), Some(&5));
    }

    #[test]
    fn replacing_a_key_doesnt_evict_anything() {
        let mut c = Lru::new(2);
        c.insert(1, "a");
        c.insert(2, "b");
        c.insert(2, "B");
        assert_eq!((c.get(&1), c.get(&2)), (Some(&"a"), Some(&"B")));
    }

    #[test]
    fn a_big_cache_makes_room_in_batches() {
        let mut c = Lru::new(100);
        for i in 0..100 {
            c.insert(i, ());
        }
        c.insert(100, ());
        assert_eq!(c.len(), 91, "a tenth went at once");
        assert!((0..10).all(|i| c.get(&i).is_none()) && (10..=100).all(|i| c.get(&i).is_some()), "the oldest tenth");
    }
}
