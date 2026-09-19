use std::collections::BTreeMap;

/// Set of Names associated with a PointOp
#[derive(Debug, Clone, Eq, Ord, PartialOrd, Default)]
pub struct NameSet {
    index: usize,
    map: BTreeMap<String, usize>,
}

impl NameSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert<S>(&mut self, value: S)
    where
        S: Into<String>,
    {
        self.map.insert(value.into(), self.index);
        self.index += 1;
    }

    pub fn to_vec(&self) -> Vec<String> {
        let count_b: BTreeMap<&usize, &String> = self.map.iter().map(|(k, v)| (v, k)).collect();
        count_b.values().map(|v| v.to_string()).collect()
    }

    pub fn to_vec_str(&self) -> Vec<&str> {
        let count_b: BTreeMap<&usize, &str> =
            self.map.iter().map(|(k, v)| (v, k.as_str())).collect();
        count_b.values().copied().collect()
    }

    pub fn last(&self) -> Option<String> {
        let vec = self.to_vec();
        if !vec.is_empty() {
            Some(vec.last().unwrap().to_string())
        } else {
            None
        }
    }

    pub fn contains(&self, value: &str) -> bool {
        self.map.contains_key(value)
    }
}

impl PartialEq for NameSet {
    fn eq(&self, other: &Self) -> bool {
        self.map.len() == other.map.len() && self.map.keys().all(|k| other.map.contains_key(k))
    }
}

impl std::hash::Hash for NameSet {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.map.hash(state);
    }
}

/// The defs a point came through: `a = { … }` and `main = { a | Fm 2 }`
/// put `a` on every point. Bookkeeping for the mixer — a mute or a solo
/// by def — and never part of a point's identity: two points that differ
/// only here are equal, hash alike and sort alike, so an `expect` written
/// out by hand still matches the def it describes.
#[derive(Debug, Clone, Default)]
pub struct Groups(pub NameSet);

impl Groups {
    pub fn union(mut self, other: &Groups) -> Groups {
        for name in other.0.to_vec() {
            if !self.0.contains(&name) {
                self.0.insert(name);
            }
        }
        self
    }
}

impl PartialEq for Groups {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Groups {}
impl std::hash::Hash for Groups {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}
impl PartialOrd for Groups {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Groups {
    fn cmp(&self, _: &Self) -> std::cmp::Ordering {
        std::cmp::Ordering::Equal
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn it_sorts_values_by_occurrence() {
        let mut set = NameSet::new();
        let events = vec!["a", "b", "a", "c", "a", "d", "c", "a", "c"];
        for event in events {
            set.insert(event);
        }

        assert_eq!(set.to_vec(), vec!["b", "d", "a", "c"]);
    }
}
