//! Port skeleton of `pkg/core/resolver.go`.
//!
//! The Go file sets up a gRPC resolver shim. In Rust (tonic), routing is usually handled
//! via tower middleware or `Channel::balance_channel`. We leave this as a TODO stub.

#[derive(Debug, Default)]
pub struct Resolver;
