//! Allocation engine — 100% faithful Rust port of `go.atoms.co/splitter/pkg/allocation`.
//!
//! Assigns work of type `T` to changeable workers under various constraint and preference
//! rules. An allocation aims to minimize the adjusted total load of the work using a greedy
//! algorithm; it may find a local optimum. After minimizing penalties, it attempts to evenly
//! distribute the domain and total load.
//!
//! Penalty rules must be deterministic. If they change, a new allocation must be created and
//! data transferred as possible. `Update` makes that convenient.

pub mod action;
pub mod grant;
pub mod location;
pub mod rule;
pub mod work;
pub mod worker;

mod allocation;
mod heap;

pub use action::Move;
pub use allocation::{Allocation, NO_CAPACITY_LIMIT};
pub use grant::{Assignments, Grant, GrantId, GrantModifier, GrantState};
pub use rule::{
    Colocation, Colocations, Placement, Placements, PredicateFn, fixed_predicate,
    new_constraint, new_preference, Rule,
};
pub use work::{AdjustedLoad, Load, Work};
pub use worker::{Worker, WorkerInfo, WorkerState};

pub use chrono::{DateTime, Utc};
