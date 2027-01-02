//! A map that cannot grow: every entry expires, and when it is full the oldest
//! entry makes room. All per-connection state lives in one of these, so no
//! traffic pattern can leak memory.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct BoundedMap<K, V> {
    entries: HashMap<K, (Instant, V)>,
    capacity: usize,
    ttl: Duration,
}

impl<K: Eq + Hash + Clone, V> BoundedMap<K, V> {
    pub fn new(capacity: usize, ttl: Duration) -> Self {
        Self { entries: HashMap::new(), capacity, ttl }
    }

    /// The age counts from here; [`Self::get_mut`] does not renew it.
    pub fn insert(&mut self, key: K, value: V, now: Instant) {
        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
            self.sweep(now);
            if self.entries.len() >= self.capacity {
                // A scan of ≤ 2048 entries, and only while the table is full.
                let oldest = self.entries.iter().min_by_key(|(_, (at, _))| *at).map(|(key, _)| key.clone());
                if let Some(oldest) = oldest {
                    self.entries.remove(&oldest);
                }
            }
        }
        self.entries.insert(key, (now, value));
    }

    pub fn get_mut(&mut self, key: &K, now: Instant) -> Option<&mut V> {
        let ttl = self.ttl;
        self.entries.get_mut(key).filter(|(at, _)| now.saturating_duration_since(*at) < ttl).map(|(_, value)| value)
    }

    pub fn contains(&self, key: &K, now: Instant) -> bool {
        self.entries.get(key).is_some_and(|(at, _)| now.saturating_duration_since(*at) < self.ttl)
    }

    pub fn remove(&mut self, key: &K, now: Instant) -> Option<V> {
        let (at, value) = self.entries.remove(key)?;
        (now.saturating_duration_since(at) < self.ttl).then_some(value)
    }

    pub fn sweep(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries.retain(|_, (at, _)| now.saturating_duration_since(*at) < ttl);
    }

    /// Takes out the entries `ready` accepts, given their key, start and value.
    pub fn extract(&mut self, ready: impl Fn(&K, Instant, &V) -> bool) -> Vec<K> {
        let keys: Vec<K> = self
            .entries
            .iter()
            .filter(|(key, (at, value))| ready(key, *at, value))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &keys {
            self.entries.remove(key);
        }
        keys
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_exceeds_its_capacity_and_drops_the_oldest_first() {
        let start = Instant::now();
        let mut map = BoundedMap::new(3, Duration::from_secs(30));
        for i in 0..100u64 {
            map.insert(i, i, start + Duration::from_millis(i));
            assert!(map.len() <= 3);
        }
        let now = start + Duration::from_millis(100);
        assert_eq!(map.get_mut(&99, now), Some(&mut 99));
        assert_eq!(map.get_mut(&96, now), None);
    }

    #[test]
    fn expired_entries_are_gone_even_before_a_sweep() {
        let start = Instant::now();
        let mut map = BoundedMap::new(8, Duration::from_secs(1));
        map.insert("a", 1, start);
        let late = start + Duration::from_secs(2);
        assert!(map.contains(&"a", start));
        assert!(!map.contains(&"a", late));
        assert_eq!(map.get_mut(&"a", late), None);
        map.sweep(late);
        assert!(map.is_empty());
    }
}
