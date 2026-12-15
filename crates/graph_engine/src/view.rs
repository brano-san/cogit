use std::borrow::Borrow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use serde::{Deserialize, Serialize};

/// A merge shown as one row, and how many commits its fold holds so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Fold {
    pub row: u32,
    pub hidden: u32,
}

#[derive(Debug, Clone, Copy)]
enum Claim {
    Visible,
    Folded(u32),
}

/// Collapsed merges (#26); first parents only is the walk's own (R-341).
#[derive(Debug, Clone)]
pub struct ViewFilter<I = String> {
    expanded: HashSet<I>,
    claims: HashMap<I, Claim>,
    sole_visible: Option<I>,
    hidden: HashMap<u32, u32>,
    grown: BTreeSet<u32>,
    rows: u32,
}

impl<I> Default for ViewFilter<I> {
    fn default() -> Self {
        Self {
            expanded: HashSet::new(),
            claims: HashMap::new(),
            sole_visible: None,
            hidden: HashMap::new(),
            grown: BTreeSet::new(),
            rows: 0,
        }
    }
}

impl<I: Clone + Eq + Hash> ViewFilter<I> {
    #[must_use]
    pub fn collapse_merged(
        roots: impl IntoIterator<Item = I>,
        expanded: impl IntoIterator<Item = I>,
    ) -> Self {
        Self {
            claims: roots.into_iter().map(|id| (id, Claim::Visible)).collect(),
            expanded: expanded.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Children come before parents in the walk, so every claim on `oid` is in by now.
    pub fn admit<Q>(&mut self, oid: &Q, parents: &mut crate::Parents<I>) -> bool
    where
        I: Borrow<Q>,
        Q: ?Sized + Eq + Hash,
    {
        let claim = if let Some(next) = &self.sole_visible {
            if next.borrow() != oid {
                return false;
            }
            self.sole_visible = None;
            Some(Claim::Visible)
        } else {
            self.claims.remove(oid)
        };
        match claim {
            None => return false,
            Some(Claim::Folded(row)) => {
                *self.hidden.entry(row).or_default() += 1;
                self.grown.insert(row);
                for parent in parents.iter() {
                    self.claims
                        .entry(parent.clone())
                        .or_insert(Claim::Folded(row));
                }
                return false;
            }
            Some(Claim::Visible) => {}
        }
        let row = self.rows;
        self.rows += 1;
        if parents.len() > 1 && !self.expanded.contains(oid) {
            let merged: crate::Parents<I> = parents.drain(1..).collect();
            for parent in merged {
                // A line to a commit the graph shows anyway stays.
                if matches!(self.claims.get::<I>(&parent), Some(Claim::Visible)) {
                    parents.push(parent);
                } else {
                    self.claims.entry(parent).or_insert(Claim::Folded(row));
                }
            }
        }
        if self.claims.is_empty()
            && let [parent] = parents.as_slice()
        {
            self.sole_visible = Some(parent.clone());
        } else {
            self.claims
                .extend(parents.iter().cloned().map(|id| (id, Claim::Visible)));
        }
        true
    }

    pub fn take_folds(&mut self) -> Vec<Fold> {
        std::mem::take(&mut self.grown)
            .into_iter()
            .map(|row| Fold {
                row,
                hidden: self.hidden.get(&row).copied().unwrap_or(0),
            })
            .collect()
    }
}

#[test]
fn a_single_visible_chain_needs_no_hash_entries() {
    let mut view = ViewFilter::collapse_merged([0], []);
    for oid in 0..100 {
        assert!(view.admit(&oid, &mut smallvec::smallvec![oid + 1]));
        assert!(view.claims.is_empty());
        assert!(!view.admit(&-1, &mut smallvec::smallvec![oid + 1]));
    }
    let mut copy = view.clone();
    assert!(copy.admit(&100, &mut smallvec::smallvec![101, 102]));
    assert!(!copy.admit(&102, &mut smallvec::smallvec![101]));
    assert!(copy.admit(&101, &mut crate::Parents::new()));
    assert_eq!(
        copy.take_folds(),
        [Fold {
            row: 100,
            hidden: 1
        }]
    );
    assert!(view.admit(&100, &mut crate::Parents::new()));
}
