//! Skeleton for the `ManagementAPI` gRPC service.
//!
//! The full Go implementation lives in `pkg/server` and dispatches requests into the
//! coordinator state machine. Here we expose a typed struct that will implement the
//! tonic-generated `management_api_server::ManagementApi` trait. The detailed method
//! bodies are intentional `unimplemented!` stubs.

use std::sync::Arc;

use splitter_core::SnapshotStore;

#[derive(Clone)]
pub struct ManagementService {
    #[allow(dead_code)]
    pub(crate) store: Arc<SnapshotStore>,
}

impl ManagementService {
    pub fn new(store: Arc<SnapshotStore>) -> Self {
        Self { store }
    }
}

// NOTE: The concrete `ManagementApi` trait impl is guarded on the presence of the generated
// service code. Once `splitter-proto` builds the `ManagementAPI` service into its
// `atoms.splitter` module, re-enable this impl and route calls into the coordinator.
