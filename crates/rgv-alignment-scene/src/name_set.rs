//! Sets of read names a layout depends on, held outside the layout contract.
//!
//! A layout contract is a small copyable value identified by its fingerprint. A grouping that
//! depends on a set of names (the marked reads) therefore carries the set's fingerprint, and
//! the set itself is kept here, where the row oracle looks it up.

use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex},
};

use crate::{ContractFingerprint, fingerprint::StableHasher};

/// How many sets are kept. A layout is built from the newest; older ones only matter while a
/// build that started under them is still running.
const RETAINED_SETS: usize = 64;

type NameSet = Arc<BTreeSet<Vec<u8>>>;

static SETS: Mutex<VecDeque<(ContractFingerprint, NameSet)>> = Mutex::new(VecDeque::new());

/// Keeps `names` and returns the fingerprint a layout contract names them by.
pub fn intern_name_set(names: impl IntoIterator<Item = Vec<u8>>) -> ContractFingerprint {
    let names = names.into_iter().collect::<BTreeSet<_>>();
    let mut hash = StableHasher::default();
    hash.write(b"read-name-set\0");
    for name in &names {
        hash.write(&(name.len() as u64).to_le_bytes());
        hash.write(name);
    }
    let fingerprint = hash.finish();
    let mut sets = SETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !sets.iter().any(|(known, _)| *known == fingerprint) {
        if sets.len() >= RETAINED_SETS {
            sets.pop_front();
        }
        sets.push_back((fingerprint, Arc::new(names)));
    }
    fingerprint
}

/// The set `fingerprint` names, when it is still kept.
#[must_use]
pub fn name_set(fingerprint: ContractFingerprint) -> Option<Arc<BTreeSet<Vec<u8>>>> {
    SETS.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(known, _)| *known == fingerprint)
        .map(|(_, names)| Arc::clone(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_is_found_by_its_fingerprint_whatever_order_it_was_given_in() {
        let first = intern_name_set([b"b".to_vec(), b"a".to_vec()]);
        let second = intern_name_set([b"a".to_vec(), b"b".to_vec(), b"a".to_vec()]);
        assert_eq!(first, second);
        assert_ne!(first, intern_name_set([b"a".to_vec()]));
        assert!(name_set(first).unwrap().contains(&b"b"[..]));
    }
}
