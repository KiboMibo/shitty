//! A tiny LRU keyed by sixel content hash. Identical pixels hash
//! identically across frames and scrolls, so a texture is uploaded once
//! and reused until evicted.

use std::collections::HashMap;

pub struct SixelCache<T> {
    capacity: usize,
    tick: u64,
    entries: HashMap<u64, (T, u64)>,
}

impl<T> SixelCache<T> {
    pub fn new(capacity: usize) -> Self {
        SixelCache {
            capacity,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    /// Refresh on hit; insert (evicting the least-recently-used) on miss.
    pub fn get_or_insert(&mut self, id: u64, make: impl FnOnce() -> T) -> &T {
        self.tick += 1;
        let tick = self.tick;
        if self.entries.contains_key(&id) {
            self.entries.get_mut(&id).unwrap().1 = tick;
        } else {
            self.entries.insert(id, (make(), tick));
            if self.entries.len() > self.capacity {
                if let Some((&evict, _)) = self.entries.iter().min_by_key(|(_, (_, t))| *t) {
                    self.entries.remove(&evict);
                }
            }
        }
        &self.entries[&id].0
    }

    /// Lookup that refreshes recency (used by the LRU tests).
    pub fn get(&mut self, id: u64) -> Option<&T> {
        self.tick += 1;
        let tick = self.tick;
        let entry = self.entries.get_mut(&id)?;
        entry.1 = tick;
        Some(&entry.0)
    }

    /// Immutable lookup without touching recency (used during draw).
    pub fn peek(&self, id: u64) -> Option<&T> {
        self.entries.get(&id).map(|(value, _)| value)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_least_recent() {
        let mut cache: SixelCache<u32> = SixelCache::new(2);
        cache.get_or_insert(1, || 10);
        cache.get_or_insert(2, || 20);
        cache.get_or_insert(3, || 30); // evicts 1
        assert_eq!(cache.len(), 2);
        assert!(cache.peek(1).is_none());
        assert_eq!(cache.peek(2), Some(&20));
        assert_eq!(cache.peek(3), Some(&30));

        cache.get(2); // refresh 2 -> 3 is now oldest
        cache.get_or_insert(4, || 40); // evicts 3
        assert_eq!(cache.len(), 2);
        assert!(cache.peek(3).is_none());
        assert_eq!(cache.peek(2), Some(&20));
        assert_eq!(cache.peek(4), Some(&40));
    }

    #[test]
    fn hit_does_not_remake() {
        let mut cache: SixelCache<u32> = SixelCache::new(2);
        cache.get_or_insert(1, || 10);
        let value = cache.get_or_insert(1, || panic!("must not remake on hit"));
        assert_eq!(*value, 10);
        assert_eq!(cache.len(), 1);
    }
}
