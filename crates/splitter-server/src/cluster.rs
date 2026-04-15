//! Skeleton for the internal cluster gRPC service (`ClusterAPI`).
//!
//! Inter-node coordination. Raft is expected to be backed by `openraft` in a full Rust
//! port; this crate only scaffolds the service surface.

#[derive(Clone, Default)]
pub struct ClusterService;
