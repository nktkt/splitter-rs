//! `splitter-core` — Rust port skeleton for `pkg/core` types.
//!
//! The scope of this crate is to provide the Rust equivalents of the domain / shard /
//! placement / grant / storage abstractions used by the server-side allocation coordinator.
//! Per the agreed B-scope: this module defines the types and thin convenience wrappers;
//! full server logic lives in `splitter-server`.

pub mod cluster;
pub mod consumer;
pub mod context;
pub mod grant;
pub mod placement;
pub mod resolver;
pub mod storage;

pub use splitter_allocation as allocation;
pub use splitter_proto as pb;
pub use storage::SnapshotStore;
