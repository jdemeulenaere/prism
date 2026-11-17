//! Layered tables: a file's own entries over a shared, immutable base (D26 of
//! `kotlin-collections`).
//!
//! The definitions of the member files that give built-in names (the collection interfaces of
//! D-021) are the same for every workspace file. They are ingested once per process into a
//! checker whose tables are then frozen ([`LayeredHashMap::frozen`]): every entry moves into
//! a base shared behind an [`Arc`], and a file's checker starts from a clone of the frozen
//! tables, a pointer copy per table. A read looks in the file's own entries first and in the
//! base on a miss, so an entry the file adds or changes hides the base's; a change to a base
//! entry copies it into the file's own entries first ([`LayeredHashMap::get_mut`]), and a
//! removal of one is recorded as such, so the base is never written. The base holds no
//! interior mutability and no per-file state: tables of files checked on several threads may
//! share it.
//!
//! Each type mirrors the part of its standard collection's interface the checker uses, so
//! that a table becomes layered without its readers changing. Iteration yields the file's own
//! entries and then the base's that the file does not hide; the ordered maps and sets merge
//! the two in key order, as their standard counterparts iterate. A table that has no base
//! costs what its standard collection costs, plus one test of an empty `Option`.

use std::borrow::Borrow;
use std::collections::{btree_map, BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::iter::Peekable;
use std::sync::Arc;

/// A hash map of a file's own entries over an optional shared base.
#[derive(Clone)]
pub struct LayeredHashMap<K, V> {
    own: HashMap<K, V>,
    base: Option<Arc<HashMap<K, V>>>,
    /// The base's keys this file removed.
    removed: HashSet<K>,
}

impl<K, V> Default for LayeredHashMap<K, V> {
    fn default() -> Self {
        Self {
            own: HashMap::new(),
            base: None,
            removed: HashSet::new(),
        }
    }
}

impl<K: Hash + Eq + Clone, V: Clone> LayeredHashMap<K, V> {
    /// An empty map without a base.
    pub fn new() -> Self {
        Self::default()
    }

    /// The map with every entry moved into its base, which clones of it share: what a frozen
    /// table of the member files' definitions is.
    pub fn frozen(self) -> Self {
        if self.base.is_none() {
            return Self {
                own: HashMap::new(),
                base: Some(Arc::new(self.own)),
                removed: Default::default(),
            };
        }
        let mut merged: HashMap<K, V> = match self.base {
            Some(base) if !base.is_empty() => {
                let removed = &self.removed;
                Arc::unwrap_or_clone(base)
                    .into_iter()
                    .filter(|(key, _)| !removed.contains(key))
                    .collect()
            }
            _ => HashMap::new(),
        };
        merged.extend(self.own);
        Self {
            own: HashMap::new(),
            base: Some(Arc::new(merged)),
            removed: HashSet::new(),
        }
    }

    fn base_entry<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let base = self.base.as_ref()?;
        let entry = base.get_key_value(key)?;
        if !self.removed.is_empty() && self.removed.contains(key) {
            return None;
        }
        Some(entry)
    }

    /// Whether the shared base holds an entry for `key`, whether or not the file hides it.
    pub fn is_in_base<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.base
            .as_ref()
            .is_some_and(|base| base.contains_key(key))
    }

    /// The keys of the shared base, whether or not the file hides them.
    pub fn base_keys(&self) -> impl Iterator<Item = &K> {
        self.base.iter().flat_map(|base| base.keys())
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        match self.own.get(key) {
            Some(value) => Some(value),
            None => self.base_entry(key).map(|(_, value)| value),
        }
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.own.contains_key(key) || self.base_entry(key).is_some()
    }

    /// The entry of `key`, copied from the base into the file's own entries first when only
    /// the base holds it.
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        if !self.own.contains_key(key) {
            let (key, value) = self.base_entry(key)?;
            let (key, value) = (key.clone(), value.clone());
            self.own.insert(key, value);
        }
        self.own.get_mut(key)
    }

    /// Inserts `value` under `key`, hiding any entry of the base, and gives the entry it
    /// replaced.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if self.base.is_none() {
            return self.own.insert(key, value);
        }
        let previous = self.own.insert(key.clone(), value);
        if previous.is_some() {
            return previous;
        }
        if !self.removed.is_empty() && self.removed.remove(&key) {
            return None;
        }
        self.base_entry(&key).map(|(_, value)| value.clone())
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let own = self.own.remove(key);
        match self.base_entry(key) {
            Some((key, value)) => {
                let (key, value) = (key.clone(), value.clone());
                self.removed.insert(key);
                own.or(Some(value))
            }
            None => own,
        }
    }

    /// Inserts `make()` under `key` when the map holds no entry for it, the base's included:
    /// `entry(key).or_insert_with(make)` whose entry is not used, which copies nothing.
    pub fn insert_if_absent(&mut self, key: K, make: impl FnOnce() -> V) {
        if self.base.is_none() {
            self.own.entry(key).or_insert_with(make);
            return;
        }
        if !self.contains_key(&key) {
            self.insert(key, make());
        }
    }

    /// The entry of `key`, inserted as `make()` gives it when the map has none: the base's
    /// entry copied into the file's own entries when only the base holds it.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        if !self.own.contains_key(&key) {
            let value = match self.base_entry(&key) {
                Some((_, value)) => value.clone(),
                None => {
                    self.removed.remove(&key);
                    make()
                }
            };
            return self.own.entry(key).or_insert(value);
        }
        self.own.get_mut(&key).expect("an own entry")
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let own = &self.own;
        let removed = &self.removed;
        self.own.iter().chain(
            self.base
                .iter()
                .flat_map(|base| base.iter())
                .filter(move |(key, _)| !own.contains_key(*key) && !removed.contains(*key)),
        )
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub fn len(&self) -> usize {
        match &self.base {
            None => self.own.len(),
            Some(_) => self.iter().count(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.iter().next().is_none()
    }
}

impl<K: Hash + Eq + Clone, V: Clone + PartialEq> PartialEq for LayeredHashMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key).is_some_and(|other| other == value))
    }
}

impl<K: Hash + Eq + Clone, V: Clone + Eq> Eq for LayeredHashMap<K, V> {}

impl<K: Hash + Eq + Clone + std::fmt::Debug, V: Clone + std::fmt::Debug> std::fmt::Debug
    for LayeredHashMap<K, V>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl<K: Hash + Eq + Clone, V: Clone> FromIterator<(K, V)> for LayeredHashMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        Self {
            own: entries.into_iter().collect(),
            base: None,
            removed: HashSet::new(),
        }
    }
}

/// A hash set of a file's own elements over an optional shared base.
pub struct LayeredHashSet<K> {
    map: LayeredHashMap<K, ()>,
}

impl<K: Clone> Clone for LayeredHashSet<K> {
    fn clone(&self) -> Self {
        Self {
            map: self.map.clone(),
        }
    }
}

impl<K> Default for LayeredHashSet<K> {
    fn default() -> Self {
        Self {
            map: LayeredHashMap::default(),
        }
    }
}

impl<K: Hash + Eq + Clone> PartialEq for LayeredHashSet<K> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K: Hash + Eq + Clone> Eq for LayeredHashSet<K> {}

impl<K: Hash + Eq + Clone> LayeredHashSet<K> {
    pub fn new() -> Self {
        Self {
            map: LayeredHashMap::new(),
        }
    }

    /// [`LayeredHashMap::frozen`].
    pub fn frozen(self) -> Self {
        Self {
            map: self.map.frozen(),
        }
    }

    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.contains_key(key)
    }

    /// Adds `key`, and gives whether the set did not hold it.
    pub fn insert(&mut self, key: K) -> bool {
        if self.map.base.is_none() {
            return self.map.own.insert(key, ()).is_none();
        }
        if self.map.contains_key(&key) {
            return false;
        }
        self.map.insert(key, ());
        true
    }

    pub fn remove<Q>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.remove(key).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.map.keys()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl<K: Hash + Eq + Clone + std::fmt::Debug> std::fmt::Debug for LayeredHashSet<K> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<K: Hash + Eq + Clone> FromIterator<K> for LayeredHashSet<K> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Self {
        Self {
            map: keys.into_iter().map(|key| (key, ())).collect(),
        }
    }
}

impl<K: Hash + Eq + Clone> Extend<K> for LayeredHashSet<K> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, keys: I) {
        for key in keys {
            self.insert(key);
        }
    }
}

/// An ordered map of a file's own entries over an optional shared base, iterated in key order
/// as a [`BTreeMap`] is.
#[derive(Clone)]
pub struct LayeredBTreeMap<K, V> {
    own: BTreeMap<K, V>,
    base: Option<Arc<BTreeMap<K, V>>>,
    /// The base's keys this file removed.
    removed: BTreeSet<K>,
}

impl<K, V> Default for LayeredBTreeMap<K, V> {
    fn default() -> Self {
        Self {
            own: BTreeMap::new(),
            base: None,
            removed: BTreeSet::new(),
        }
    }
}

/// The entries of a [`LayeredBTreeMap`] in key order: the file's own and the base's that it
/// does not hide, merged.
pub struct MergedEntries<'a, K, V> {
    own: Peekable<btree_map::Iter<'a, K, V>>,
    base: Option<Peekable<btree_map::Iter<'a, K, V>>>,
    removed: &'a BTreeSet<K>,
}

impl<'a, K: Ord, V> Iterator for MergedEntries<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        let Some(base) = self.base.as_mut() else {
            return self.own.next();
        };
        loop {
            let take_own = match (self.own.peek(), base.peek()) {
                (None, None) => return None,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some((own, _)), Some((base_key, _))) => match own.cmp(base_key) {
                    std::cmp::Ordering::Less => true,
                    std::cmp::Ordering::Greater => false,
                    // The file's own entry hides the base's.
                    std::cmp::Ordering::Equal => {
                        base.next();
                        true
                    }
                },
            };
            if take_own {
                return self.own.next();
            }
            let entry = base.next().expect("a base entry");
            if !self.removed.contains(entry.0) {
                return Some(entry);
            }
        }
    }
}

impl<K: Ord + Clone, V: Clone> LayeredBTreeMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    /// [`LayeredHashMap::frozen`].
    pub fn frozen(self) -> Self {
        if self.base.is_none() {
            return Self {
                own: BTreeMap::new(),
                base: Some(Arc::new(self.own)),
                removed: Default::default(),
            };
        }
        let mut merged: BTreeMap<K, V> = match self.base {
            Some(base) if !base.is_empty() => {
                let removed = &self.removed;
                Arc::unwrap_or_clone(base)
                    .into_iter()
                    .filter(|(key, _)| !removed.contains(key))
                    .collect()
            }
            _ => BTreeMap::new(),
        };
        merged.extend(self.own);
        Self {
            own: BTreeMap::new(),
            base: Some(Arc::new(merged)),
            removed: BTreeSet::new(),
        }
    }

    fn base_entry<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let base = self.base.as_ref()?;
        let entry = base.get_key_value(key)?;
        if !self.removed.is_empty() && self.removed.contains(key) {
            return None;
        }
        Some(entry)
    }

    /// Whether the shared base holds an entry for `key`, whether or not the file hides it.
    pub fn is_in_base<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.base
            .as_ref()
            .is_some_and(|base| base.contains_key(key))
    }

    /// The keys of the shared base, whether or not the file hides them.
    pub fn base_keys(&self) -> impl Iterator<Item = &K> {
        self.base.iter().flat_map(|base| base.keys())
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        match self.own.get(key) {
            Some(value) => Some(value),
            None => self.base_entry(key).map(|(_, value)| value),
        }
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.own.contains_key(key) || self.base_entry(key).is_some()
    }

    /// [`LayeredHashMap::get_mut`].
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        if !self.own.contains_key(key) {
            let (key, value) = self.base_entry(key)?;
            let (key, value) = (key.clone(), value.clone());
            self.own.insert(key, value);
        }
        self.own.get_mut(key)
    }

    /// [`LayeredHashMap::insert`].
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if self.base.is_none() {
            return self.own.insert(key, value);
        }
        let previous = self.own.insert(key.clone(), value);
        if previous.is_some() {
            return previous;
        }
        if !self.removed.is_empty() && self.removed.remove(&key) {
            return None;
        }
        self.base_entry(&key).map(|(_, value)| value.clone())
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let own = self.own.remove(key);
        match self.base_entry(key) {
            Some((key, value)) => {
                let (key, value) = (key.clone(), value.clone());
                self.removed.insert(key);
                own.or(Some(value))
            }
            None => own,
        }
    }

    /// Inserts `make()` under `key` when the map holds no entry for it, the base's included:
    /// `entry(key).or_insert_with(make)` whose entry is not used, which copies nothing.
    pub fn insert_if_absent(&mut self, key: K, make: impl FnOnce() -> V) {
        if self.base.is_none() {
            self.own.entry(key).or_insert_with(make);
            return;
        }
        if !self.contains_key(&key) {
            self.insert(key, make());
        }
    }

    /// [`LayeredHashMap::get_or_insert_with`].
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        if !self.own.contains_key(&key) {
            let value = match self.base_entry(&key) {
                Some((_, value)) => value.clone(),
                None => {
                    self.removed.remove(&key);
                    make()
                }
            };
            return self.own.entry(key).or_insert(value);
        }
        self.own.get_mut(&key).expect("an own entry")
    }

    pub fn iter(&self) -> MergedEntries<'_, K, V> {
        MergedEntries {
            own: self.own.iter().peekable(),
            base: self
                .base
                .as_ref()
                .filter(|base| !base.is_empty())
                .map(|base| base.iter().peekable()),
            removed: &self.removed,
        }
    }

    /// Every entry, mutable: the base's copied into the file's own entries first.
    pub fn iter_mut(&mut self) -> btree_map::IterMut<'_, K, V> {
        self.materialize();
        self.own.iter_mut()
    }

    /// Copies the base's entries the file does not hide into its own, and drops the base.
    fn materialize(&mut self) {
        if let Some(base) = self.base.take() {
            for (key, value) in base.iter() {
                if !self.removed.contains(key) && !self.own.contains_key(key) {
                    self.own.insert(key.clone(), value.clone());
                }
            }
            self.removed.clear();
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub fn len(&self) -> usize {
        match &self.base {
            None => self.own.len(),
            Some(_) => self.iter().count(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.iter().next().is_none()
    }

    /// Every entry, owned and in key order.
    pub fn into_entries(self) -> btree_map::IntoIter<K, V> {
        let mut table = self;
        table.materialize();
        table.own.into_iter()
    }
}

impl<K: Ord + Clone, V: Clone> Extend<(K, V)> for LayeredBTreeMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

impl<'a, K: Ord + Clone, V: Clone> IntoIterator for &'a LayeredBTreeMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = MergedEntries<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<K: Ord + Clone, V: Clone> std::ops::Index<&K> for LayeredBTreeMap<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        self.get(key).expect("an entry of the layered map")
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq> PartialEq for LayeredBTreeMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<K: Ord + Clone, V: Clone + Eq> Eq for LayeredBTreeMap<K, V> {}

impl<K: Ord + Clone + std::fmt::Debug, V: Clone + std::fmt::Debug> std::fmt::Debug
    for LayeredBTreeMap<K, V>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl<K: Ord + Clone, V: Clone> FromIterator<(K, V)> for LayeredBTreeMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        Self {
            own: entries.into_iter().collect(),
            base: None,
            removed: BTreeSet::new(),
        }
    }
}

/// An ordered set of a file's own elements over an optional shared base.
pub struct LayeredBTreeSet<K> {
    map: LayeredBTreeMap<K, ()>,
}

impl<K: Clone> Clone for LayeredBTreeSet<K> {
    fn clone(&self) -> Self {
        Self {
            map: self.map.clone(),
        }
    }
}

impl<K> Default for LayeredBTreeSet<K> {
    fn default() -> Self {
        Self {
            map: LayeredBTreeMap::default(),
        }
    }
}

impl<K: Ord + Clone> PartialEq for LayeredBTreeSet<K> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K: Ord + Clone> Eq for LayeredBTreeSet<K> {}

impl<K: Ord + Clone> LayeredBTreeSet<K> {
    pub fn new() -> Self {
        Self {
            map: LayeredBTreeMap::new(),
        }
    }

    /// [`LayeredHashMap::frozen`].
    pub fn frozen(self) -> Self {
        Self {
            map: self.map.frozen(),
        }
    }

    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.map.contains_key(key)
    }

    /// Adds `key`, and gives whether the set did not hold it.
    pub fn insert(&mut self, key: K) -> bool {
        if self.map.base.is_none() {
            return self.map.own.insert(key, ()).is_none();
        }
        if self.map.contains_key(&key) {
            return false;
        }
        self.map.insert(key, ());
        true
    }

    pub fn remove<Q>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.map.remove(key).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.map.keys()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl<K: Ord + Clone + std::fmt::Debug> std::fmt::Debug for LayeredBTreeSet<K> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<K: Ord + Clone> FromIterator<K> for LayeredBTreeSet<K> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Self {
        Self {
            map: keys.into_iter().map(|key| (key, ())).collect(),
        }
    }
}

impl<K: Ord + Clone> Extend<K> for LayeredBTreeSet<K> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, keys: I) {
        for key in keys {
            self.insert(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_s_entries_hide_the_base_s_and_the_base_is_never_written() {
        let mut base: LayeredBTreeMap<&str, i32> = [("a", 1), ("c", 3)].into_iter().collect();
        base.insert("e", 5);
        let base = base.frozen();
        let mut file = base.clone();
        file.insert("b", 2);
        file.insert("c", 30);
        *file.get_mut(&"e").unwrap() = 50;
        assert_eq!(file.remove(&"a"), Some(1));
        let entries: Vec<(&str, i32)> = file.iter().map(|(k, v)| (*k, *v)).collect();
        assert_eq!(entries, vec![("b", 2), ("c", 30), ("e", 50)]);
        assert_eq!(file.len(), 3);
        assert!(!file.contains_key(&"a"));
        // The base and every other file's view of it are unchanged.
        let other: Vec<(&str, i32)> = base.iter().map(|(k, v)| (*k, *v)).collect();
        assert_eq!(other, vec![("a", 1), ("c", 3), ("e", 5)]);
        // An entry inserted again after its removal is the file's.
        file.insert("a", 10);
        assert_eq!(file.get(&"a"), Some(&10));
    }

    #[test]
    fn a_layered_hash_set_answers_as_a_set() {
        let base: LayeredHashSet<String> = ["x".to_string()].into_iter().collect();
        let mut file = base.frozen();
        assert!(!file.insert("x".to_string()));
        assert!(file.insert("y".to_string()));
        assert!(file.remove("x"));
        assert!(!file.contains("x"));
        let mut items: Vec<&String> = file.iter().collect();
        items.sort();
        assert_eq!(items, vec!["y"]);
    }

    #[test]
    fn a_frozen_table_is_shared_by_its_clones() {
        let table: LayeredHashMap<i32, i32> = (0..100).map(|i| (i, i)).collect();
        let frozen = table.frozen();
        let first = frozen.clone();
        let second = frozen.clone();
        assert!(Arc::ptr_eq(
            first.base.as_ref().unwrap(),
            second.base.as_ref().unwrap()
        ));
        assert_eq!(first, second);
    }
}
