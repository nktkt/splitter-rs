//! Skeleton for the consumer-facing gRPC service (`ConsumerAPI`).
//!
//! This is where a connected consumer session streams heartbeats and receives grant
//! updates. In Go this is `pkg/service/coordinator`. The Rust port scaffolds the service;
//! the bidirectional stream handler is left as a TODO stub.

use std::sync::Arc;

use splitter_core::SnapshotStore;

#[derive(Clone)]
pub struct ConsumerService {
    #[allow(dead_code)]
    pub(crate) store: Arc<SnapshotStore>,
}

impl ConsumerService {
    pub fn new(store: Arc<SnapshotStore>) -> Self {
        Self { store }
    }
}
