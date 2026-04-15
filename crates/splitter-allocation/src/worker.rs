//! Port of `pkg/allocation/worker.go`.

use std::collections::HashMap;
use std::fmt;

use chrono::{DateTime, Utc};

use crate::grant::{Assignments, Grant, GrantId, GrantModifier, GrantState};
use crate::work::{AdjustedLoad, Load, Work};

/// `Worker` is a temporary entity that can be assigned work. All active and allocated grants
/// are covered by a single renewable lease.
#[derive(Debug, Clone)]
pub struct Worker<K, V>
where
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub id: K,
    pub data: V,
}

impl<K, V> Worker<K, V>
where
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub fn new(id: K, data: V) -> Self {
        Self { id, data }
    }
}

impl<K, V> fmt::Display for Worker<K, V>
where
    K: Clone + Eq + std::hash::Hash + fmt::Display,
    V: Clone + fmt::Display,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Worker[id={}, data={}]", self.id, self.data)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkerState {
    Attached,
    /// Attached, but excluded for allocation.
    Suspended,
    Detached,
}

impl fmt::Display for WorkerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WorkerState::Attached => "attached",
            WorkerState::Suspended => "suspended",
            WorkerState::Detached => "detached",
        })
    }
}

#[derive(Debug, Clone)]
pub struct WorkerInfo<K, V>
where
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub instance: Worker<K, V>,
    pub state: WorkerState,
    /// Capacity limit for intrinsic Load.
    pub limit: Load,
    pub lease: DateTime<Utc>,
}

impl<K, V> WorkerInfo<K, V>
where
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub fn id(&self) -> K {
        self.instance.id.clone()
    }
}

/// `Live` is a grant with worker lease expiration. Internal: mirrors Go's unexported `live`.
#[derive(Debug, Clone)]
pub(crate) struct Live<T, W>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
{
    pub(crate) work: Work<T, W>,
    pub(crate) grant: GrantId,
    pub(crate) state: GrantState,
    pub(crate) modifier: GrantModifier,
    pub(crate) assigned: DateTime<Utc>,
}

/// `WorkerEntry` holds worker lease and grants. If a grant is revoked, the current worker
/// lease sticks as the expiration. Internal; mirrors Go's unexported `worker` struct.
pub(crate) struct WorkerEntry<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub(crate) info: WorkerInfo<K, V>,

    /// `live` holds active + allocated grants.
    pub(crate) live: HashMap<T, Live<T, W>>,
    /// `revoked` holds revoked grants with expiration; their load is ignored.
    pub(crate) revoked: HashMap<T, Grant<T, K>>,

    /// `load` is the adjusted load for this worker.
    pub(crate) load: AdjustedLoad,
    /// `place` stores placement penalty per unit when non-zero.
    pub(crate) place: HashMap<T, Load>,
    /// `colo` stores colocation penalty per unit when non-zero.
    pub(crate) colo: HashMap<T, Load>,
}

impl<T, W, K, V> WorkerEntry<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub(crate) fn new(
        inst: Worker<K, V>,
        state: WorkerState,
        limit: Load,
        lease: DateTime<Utc>,
    ) -> Self {
        Self {
            info: WorkerInfo {
                instance: inst,
                state,
                limit,
                lease,
            },
            live: HashMap::new(),
            revoked: HashMap::new(),
            load: AdjustedLoad::default(),
            place: HashMap::new(),
            colo: HashMap::new(),
        }
    }

    pub(crate) fn assignments(&self) -> Assignments<T, K> {
        let live: Vec<Grant<T, K>> = self.live.values().map(|l| self.to_grant(l)).collect();
        let active: Vec<Grant<T, K>> = live.iter().filter(|g| g.is_active()).cloned().collect();
        let allocated: Vec<Grant<T, K>> = live.iter().filter(|g| g.is_allocated()).cloned().collect();
        let revoked: Vec<Grant<T, K>> = self.revoked.values().cloned().collect();
        Assignments {
            active,
            allocated,
            revoked,
        }
    }

    pub(crate) fn live_map(&self) -> HashMap<T, Work<T, W>> {
        self.live
            .iter()
            .map(|(k, v)| (k.clone(), v.work.clone()))
            .collect()
    }

    pub(crate) fn live_with(&self, extra: &[Work<T, W>]) -> HashMap<T, Work<T, W>> {
        let mut ret = self.live_map();
        for w in extra {
            ret.insert(w.unit.clone(), w.clone());
        }
        ret
    }

    pub(crate) fn live_without(&self, removed: &[T]) -> HashMap<T, Work<T, W>> {
        let mut ret = self.live_map();
        for t in removed {
            ret.remove(t);
        }
        ret
    }

    pub(crate) fn has_capacity(&self, add: Load) -> bool {
        self.info.limit.0 == 0 || (self.load.load + add) <= self.info.limit
    }

    pub(crate) fn full_capacity(&self) -> bool {
        if self.info.limit.0 == 0 {
            return false;
        }
        self.load.load >= self.info.limit
    }

    pub(crate) fn grant(&self, t: &T) -> Option<Grant<T, K>> {
        if let Some(l) = self.live.get(t) {
            return Some(self.to_grant(l));
        }
        self.revoked.get(t).cloned()
    }

    pub(crate) fn to_grant(&self, l: &Live<T, W>) -> Grant<T, K> {
        Grant::new(
            l.grant.clone(),
            l.state,
            l.modifier,
            l.work.unit.clone(),
            self.info.instance.id.clone(),
            l.assigned,
            self.info.lease,
        )
    }

    /// Mirror of Go's `worker.Less`: total-load ascending, #live as tie-breaker ascending.
    pub(crate) fn less(&self, other: &Self) -> bool {
        let a = self.load.total();
        let b = other.load.total();
        if a != b {
            return a < b;
        }
        self.live.len() < other.live.len()
    }
}

impl<T, W, K, V> fmt::Debug for WorkerEntry<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash + fmt::Debug,
    W: Clone + fmt::Debug,
    K: Clone + Eq + std::hash::Hash + fmt::Debug,
    V: Clone + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkerEntry")
            .field("info", &format!("{:?}", self.info.instance.id))
            .field("state", &self.info.state)
            .field("load", &self.load)
            .field("live", &self.live.len())
            .field("revoked", &self.revoked.len())
            .finish()
    }
}
