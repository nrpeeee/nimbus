//! A small in-memory map with a size limit that, when full, forgets what was used least recently, instead of
//! everything at once. (Emptying the whole map made a source list that was still on screen stop working: its
//! sources were gone from the map `play` looks them up in.)

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;

pub(crate) struct Lru<K, V> {
    entries: HashMap<K, Slot<V>>,
    capacity: usize,
    /// Moves on with every write, so a lower number means used longer ago.
    tick: u64,
}

struct Slot<V> {
    value: V,
    used: u64,
    expires: Option<Instant>,
}

impl<V> Slot<V> {
    fn live(&self, now: Instant) -> bool {
        self.expires.is_none_or(|t| now < t)
    }
}

impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { entries: HashMap::new(), capacity: capacity.max(1), tick: 0 }
    }

    /// The value, if it's there and hasn't expired. Reading doesn't count as a use; writing does.
    pub(crate) fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        self.entries.get(key).filter(|s| s.live(now)).map(|s| &s.value)
    }

    /// The value to change in place; counts as a use.
    pub(crate) fn get_mut<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        self.tick += 1;
        let tick = self.tick;
        self.entries.get_mut(key).filter(|s| s.live(now)).map(|s| {
            s.used = tick;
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
        self.tick += 1;
        self.entries.insert(key, Slot { value, used: self.tick, expires });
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
        let mut by_age: Vec<(u64, K)> = self.entries.iter().map(|(k, s)| (s.used, k.clone())).collect();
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
