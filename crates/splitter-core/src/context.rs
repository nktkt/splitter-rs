//! Port skeleton of `pkg/core/context.go`.
//!
//! The Go `context.go` is a 15-line helper that plumbs a `context.Context` key for the
//! current instance. In Rust, we use task-local storage via `tokio::task_local!` when
//! running under an async runtime; for the core library we expose a simple struct.

use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct InstanceContext {
    pub instance_id: Arc<String>,
}

impl InstanceContext {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            instance_id: Arc::new(id.into()),
        }
    }
}
