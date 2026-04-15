//! Port skeleton of `pkg/core/storage.go`.
//!
//! The Go storage.go implements an in-memory materialized view of Raft state (snapshots +
//! operations). Our Rust skeleton exposes the top-level API and leaves detailed state
//! machinery to `splitter-server`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::pb::atoms::splitter::r#private as splitterprivatepb;

#[derive(Debug, Default)]
pub struct SnapshotStore {
    inner: RwLock<HashMap<String, splitterprivatepb::Snapshot>>,
}

impl SnapshotStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, tenant: &str) -> Option<splitterprivatepb::Snapshot> {
        self.inner.read().unwrap().get(tenant).cloned()
    }

    pub fn put(&self, tenant: impl Into<String>, state: splitterprivatepb::Snapshot) {
        self.inner.write().unwrap().insert(tenant.into(), state);
    }
}

pub type SharedSnapshotStore = Arc<SnapshotStore>;
