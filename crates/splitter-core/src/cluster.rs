//! Port skeleton of `pkg/core/cluster.go`.
//!
//! In the Go upstream, `core.ClusterMap` wraps the private `ClusterMessage` type. The
//! Rust skeleton follows suit.

use crate::pb::atoms::splitter as splitterpb;

#[derive(Debug, Clone)]
pub struct ClusterMap(pub splitterpb::ClusterMessage);

impl ClusterMap {
    pub fn new(pb: splitterpb::ClusterMessage) -> Self {
        Self(pb)
    }
}
