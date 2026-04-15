//! Session primitives — port skeleton of `lib/service/session`.
//!
//! A session is a long-lived bidirectional streaming gRPC connection. The client sends
//! heartbeats and applies grant updates from the server. In Go, this is implemented
//! around a `Stream` abstraction that muxes incoming/outgoing messages on a single stream.
//!
//! The Rust skeleton exposes the `Session` struct; the full runtime loop is TODO.

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub heartbeat_interval: Duration,
    pub lease_duration: Duration,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(10),
            lease_duration: Duration::from_secs(40),
        }
    }
}
