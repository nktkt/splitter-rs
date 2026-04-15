//! `splitter-server` — Rust port skeleton for the splitter gRPC server.
//!
//! This crate wires tonic-generated service skeletons to the allocation engine. Per scope B
//! of the port, this is a skeleton: the services are implemented as trait stubs that
//! return `Status::unimplemented`. The scaffolding is ready for flesh-out.

pub mod management;
pub mod consumer;
pub mod cluster;

pub use splitter_allocation as allocation;
pub use splitter_core as core;
pub use splitter_proto as pb;
