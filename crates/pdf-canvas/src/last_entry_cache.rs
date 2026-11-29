/// The last value computed, reused while it is asked for under the same key.
pub(crate) struct LastEntryCache<K, V> {
    /// The cached value and the key it was computed for, or `None` before the first.
    entry: Option<CacheEntry<K, V>>,
}

/// A cached value and the key it was computed for.
struct CacheEntry<K, V> {
    /// What the value was computed from.
    key: K,
    /// The computed value.
    value: V,
}

impl<K: PartialEq, V> LastEntryCache<K, V> {
    /// Returns the cached value when it was computed for `key`.
    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.entry
            .as_ref()
            .filter(|entry| entry.key == *key)
            .map(|entry| &entry.value)
    }

    /// Replaces the cached value with `value`, computed for `key`.
    pub(crate) fn insert(&mut self, key: K, value: V) {
        self.entry = Some(CacheEntry { key, value });
    }
}

impl<K, V> Default for LastEntryCache<K, V> {
    fn default() -> Self {
        Self { entry: None }
    }
}
