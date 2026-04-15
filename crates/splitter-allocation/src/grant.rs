//! Port of `pkg/allocation/grant.go`.

use std::fmt;

use chrono::{DateTime, Utc};

/// `GrantID` is a globally-unique fresh id for a grant to a specific worker.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct GrantId(pub String);

impl GrantId {
    pub fn new<S: Into<String>>(s: S) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for GrantId {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl From<String> for GrantId {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl fmt::Display for GrantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `GrantState` describes the state of work assignment. A given work unit can have zero, one or
/// two grants in different states at the same time. Work with no assignments has no grants. The
/// grant state is independent of whether the worker is attached or detached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrantState {
    /// `Active` indicates work assigned to a single worker. No other grants for this work exist.
    Active,
    /// `Allocated` indicates the destination location for work movement, matching a `Revoked`
    /// grant (possibly unassigned). Grants are directly created as active if not revoked from
    /// another worker.
    Allocated,
    /// `Revoked` indicates the source location for work movement, matching an `Allocated` grant
    /// (possibly unassigned).
    Revoked,
}

impl GrantState {
    /// Mirrors `GrantState.InvertIfTransitional` in Go.
    pub fn invert_if_transitional(self) -> GrantState {
        match self {
            GrantState::Revoked => GrantState::Allocated,
            GrantState::Allocated => GrantState::Revoked,
            GrantState::Active => GrantState::Active,
        }
    }
}

impl fmt::Display for GrantState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            GrantState::Active => "active",
            GrantState::Allocated => "allocated",
            GrantState::Revoked => "revoked",
        })
    }
}

/// `GrantModifier` describes any modifications on the Grant. Currently two modifications are
/// supported, `Loaded` and `Unloaded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GrantModifier {
    /// `None` indicates no modifier.
    #[default]
    None,
    /// `Loaded` indicates the Grant has been loaded by the worker of an `Allocated` Grant.
    Loaded,
    /// `Unloaded` indicates the Grant has been unloaded by the worker of a `Revoked` Grant.
    Unloaded,
}

impl fmt::Display for GrantModifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            GrantModifier::None => "",
            GrantModifier::Loaded => "loaded",
            GrantModifier::Unloaded => "unloaded",
        })
    }
}

/// `Grant` holds the state of work assignment to a worker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Grant<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    pub id: GrantId,
    pub state: GrantState,
    pub modifier: GrantModifier,
    pub unit: T,
    pub worker: K,
    pub assigned: DateTime<Utc>,
    pub expiration: DateTime<Utc>,
}

impl<T, K> Grant<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    pub fn new(
        id: GrantId,
        state: GrantState,
        modifier: GrantModifier,
        unit: T,
        worker: K,
        assigned: DateTime<Utc>,
        expiration: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            state,
            modifier,
            unit,
            worker,
            assigned,
            expiration,
        }
    }

    pub fn is_active(&self) -> bool {
        self.state == GrantState::Active
    }

    pub fn is_allocated(&self) -> bool {
        self.state == GrantState::Allocated
    }

    pub fn is_revoked(&self) -> bool {
        self.state == GrantState::Revoked
    }

    pub fn with_modifier(&self, modifier: GrantModifier) -> Self {
        Self {
            modifier,
            ..self.clone()
        }
    }

    /// `WithState` in Go always resets `Mod` to `None`. We preserve that behavior.
    pub fn with_state(&self, state: GrantState) -> Self {
        Self {
            state,
            modifier: GrantModifier::None,
            ..self.clone()
        }
    }

    pub fn with_expiration(&self, expiration: DateTime<Utc>) -> Self {
        Self {
            expiration,
            ..self.clone()
        }
    }
}

/// `Assignments` holds assigned grants by status — steady, incoming and outgoing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignments<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    pub active: Vec<Grant<T, K>>,
    pub allocated: Vec<Grant<T, K>>,
    pub revoked: Vec<Grant<T, K>>,
}

impl<T, K> Default for Assignments<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    fn default() -> Self {
        Self {
            active: Vec::new(),
            allocated: Vec::new(),
            revoked: Vec::new(),
        }
    }
}

impl<T, K> Assignments<T, K>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    pub fn new() -> Self {
        Self::default()
    }

    /// Mirrors Go's `All` which returns `append(a.Allocated, append(a.Revoked, a.Active...)...)`.
    pub fn all(&self) -> Vec<Grant<T, K>> {
        let mut ret = Vec::with_capacity(self.allocated.len() + self.revoked.len() + self.active.len());
        ret.extend(self.allocated.iter().cloned());
        ret.extend(self.revoked.iter().cloned());
        ret.extend(self.active.iter().cloned());
        ret
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty() && self.allocated.is_empty() && self.revoked.is_empty()
    }
}
