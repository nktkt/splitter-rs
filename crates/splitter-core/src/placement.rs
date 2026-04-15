//! Port skeleton of `pkg/core/placement.go`.
//!
//! Wraps the public `atoms.splitter.Placement` protobuf message.

use crate::pb::atoms::splitter as splitterpb;

#[derive(Debug, Clone)]
pub struct Placement(pub splitterpb::Placement);

impl Placement {
    pub fn new(pb: splitterpb::Placement) -> Self {
        Self(pb)
    }

    pub fn into_inner(self) -> splitterpb::Placement {
        self.0
    }
}
