//! Port skeleton of `pkg/core/grant.go` — a thin wrapper over the protobuf `Grant` message.
//!
//! The Go code stores a pointer to the protobuf message and exposes typed accessors. We
//! mirror the shape, but own the message (Rust lacks nullable pointers-as-optional wrappers
//! without explicit `Option`).

use chrono::{DateTime, Utc};

use splitter_allocation::GrantId;

use crate::pb::atoms::splitter::r#private as splitterprivatepb;

/// Typed grant ID — reuses the allocation engine's `GrantId`.
pub type GrantKey = GrantId;

/// Domain grant — a thin wrapper over the protobuf `Grant` message used by the leader
/// state machine. For the Rust port we keep this as a transparent wrapper.
#[derive(Debug, Clone)]
pub struct Grant(pub splitterprivatepb::Grant);

impl Grant {
    pub fn new(pb: splitterprivatepb::Grant) -> Self {
        Self(pb)
    }

    pub fn id(&self) -> GrantKey {
        GrantId::new(self.0.id.clone())
    }

    pub fn lease(&self) -> Option<DateTime<Utc>> {
        self.0
            .lease
            .as_ref()
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts.seconds, ts.nanos as u32))
    }

    pub fn assigned(&self) -> Option<DateTime<Utc>> {
        self.0
            .assigned
            .as_ref()
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts.seconds, ts.nanos as u32))
    }
}
