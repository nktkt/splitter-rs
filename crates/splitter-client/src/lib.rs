//! `splitter-client` — Rust port skeleton for `lib/service` (client library).
//!
//! Provides the session (bidirectional streaming) primitives that a consumer uses to
//! maintain a heartbeat with the splitter server and receive grant updates.

pub mod location;
pub mod session;
