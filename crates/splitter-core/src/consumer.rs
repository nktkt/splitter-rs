//! Port skeleton of `pkg/core/consumer.go`.

use crate::pb::atoms::splitter::r#private as splitterprivatepb;

#[derive(Debug, Clone)]
pub struct ConsumerInfo(pub splitterprivatepb::InstanceInfo);

impl ConsumerInfo {
    pub fn new(pb: splitterprivatepb::InstanceInfo) -> Self {
        Self(pb)
    }
}
