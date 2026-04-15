//! Port of `pkg/allocation/action.go`.

use std::fmt;

use crate::grant::Grant;

/// `Move` holds a grant movement with a Revoked `from` grant and an Allocated `to` grant.
#[derive(Debug, Clone)]
pub struct Move<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    pub from: Grant<T, K>,
    pub to: Grant<T, K>,
}

impl<T, K> fmt::Display for Move<T, K>
where
    T: Clone + Eq + std::hash::Hash + fmt::Display,
    K: Clone + Eq + std::hash::Hash + fmt::Display,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Move[unit={} {}@{}->{}@{}]",
            self.from.unit, self.from.id, self.from.worker, self.to.id, self.to.worker
        )
    }
}
