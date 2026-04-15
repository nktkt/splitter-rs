# splitter-rs

A Rust port of [`atoms-co/splitter`](https://github.com/atoms-co/splitter) — a control-plane coordination service for stateful distributed systems. The upstream Go project manages UUID shard ownership across dynamic clients via a Raft-backed state machine, with region-aware exclusive leases and an automatic routing map propagated to connected consumers.

## Scope of this port

This repository ports the upstream Go codebase (~30,000 LOC) in two layers:

1. **Allocation engine — complete, 100% faithful port with verified tests.**
   `pkg/allocation` (≈1,500 LOC including tests) is reimplemented in Rust with generic type parameters, custom binary heap, placement/colocation rule traits, and all public operations: `attach`, `detach`, `suspend`, `resume`, `revoke`, `release`, `extend`, `modify`, `transition`, `allocate`, `load_balance`, `update`, `reset`, `expire`, `check`. All 13 Go sub-tests from `allocation_test.go` are ported as 21 Rust `#[test]` functions and **all pass**.

2. **Server and client layers — skeleton.**
   `splitter-proto` compiles the upstream `.proto` files into Rust message types via `tonic-build`. `splitter-core`, `splitter-server`, `splitter-client`, and `splitter-cli` provide module scaffolding for the coordination / session / Raft / gRPC pieces. Method bodies are intentionally left as stubs where the full Go implementation depends on `hashicorp/raft`, `BoltDB`, and the coordinator state machine — these are substantial subsystems that a complete Rust implementation would replace with `openraft`, `sled`/`redb`, and `tonic` services.

If you want to understand or reuse the allocation algorithm in Rust, this repository is ready for that today. If you want a fully operational Rust coordination server, this repository gives you the scaffolding to fill in the Raft and service layers.

## Layout

```
splitter-rs/
├── Cargo.toml                                  # workspace manifest
└── crates/
    ├── splitter-allocation/                    # ★ complete port + tests
    │   ├── src/
    │   │   ├── lib.rs
    │   │   ├── allocation.rs                   # Allocation<T,W,K,V>
    │   │   ├── worker.rs                       # Worker / WorkerInfo / WorkerEntry
    │   │   ├── grant.rs                        # Grant / GrantState / GrantModifier
    │   │   ├── rule.rs                         # Placement / Colocation traits
    │   │   ├── work.rs                         # Work / Load / AdjustedLoad
    │   │   ├── action.rs                       # Move
    │   │   ├── location.rs                     # InstanceId / Location / Region
    │   │   └── heap.rs                         # custom binary heap helper
    │   └── tests/
    │       └── allocation.rs                   # port of allocation_test.go (21 tests)
    ├── splitter-proto/                         # protobuf types via tonic-build
    ├── splitter-core/                          # core type skeleton (grant/placement/storage/…)
    ├── splitter-server/                        # gRPC service skeleton (management/consumer/cluster)
    ├── splitter-client/                        # consumer-side library skeleton (session/location)
    └── splitter-cli/                           # `splitter` + `splitterctl` binaries
```

## Build

Requirements:

- Rust toolchain (stable; tested with 1.93)
- `protoc` ≥ 3.x on `PATH` for `tonic-build`
- A clone of [`atoms-co/splitter`](https://github.com/atoms-co/splitter) as a sibling directory so that `build.rs` can locate the upstream `.proto` files at `../splitter/proto/`.

```bash
cargo build              # debug
cargo build --release    # optimized
cargo test               # run the ported allocation tests (21 must pass)
cargo clippy --all-targets
```

## Verification

The allocation engine port is verified by a 1:1 Rust translation of the Go test suite. Running `cargo test -p splitter-allocation` yields:

```text
running 21 tests
test test_empty ... ok
test test_attach ... ok
test test_suspend ... ok
test test_allocate_capacity ... ok
test test_allocate_constraints ... ok
test test_allocate_region_affinity ... ok
test test_revoke ... ok
test test_attach_with_revoked ... ok
test test_update_change_work ... ok
test test_update_add_rules ... ok
test test_update_preserves_grant_modifier ... ok
test test_load_balance_base_case_two_workers ... ok
test test_load_balance_canary_capacity_limit ... ok
test test_load_balance_skew_two_workers ... ok
test test_load_balance_skew_three_workers ... ok
test test_load_balance_skew_six_workers ... ok
test test_load_balance_region_affinity ... ok
test test_load_balance_region_misplaced_correction ... ok
test test_load_balance_skew_regional_balance ... ok
test test_load_balance_wrong_region_placement ... ok
test test_load_balance_too_many_workers ... ok

test result: ok. 21 passed; 0 failed
```

## Using the allocation engine

```rust
use chrono::{Duration, Utc};
use splitter_allocation::{
    location::Location, Allocation, Load, NO_CAPACITY_LIMIT, Work, Worker,
};

let now = Utc::now();
let work = vec![
    Work::new("shard-a".to_string(), Location::with_region("us"), Load(20)),
    Work::new("shard-b".to_string(), Location::with_region("us"), Load(10)),
    Work::new("shard-c".to_string(), Location::with_region("eu"), Load(10)),
];

let mut alloc: Allocation<String, Location, String, Location> =
    Allocation::new("my-service", Vec::new(), Vec::new(), work, now);

let worker = Worker::new("node-1".to_string(), Location::with_region("us"));
alloc
    .attach(worker, NO_CAPACITY_LIMIT, now + Duration::minutes(1), Vec::new())
    .expect("attach");

let grants = alloc.allocate(now);
assert_eq!(grants.len(), 3);
```

## Mapping to the upstream Go code

| Go package              | Rust crate           | Status                                 |
|-------------------------|----------------------|----------------------------------------|
| `pkg/allocation`        | `splitter-allocation`| **complete**, tests included           |
| `lib/service/location`  | `splitter-allocation::location` | complete (minimal surface)  |
| `pkg/core`              | `splitter-core`      | skeleton + key type wrappers           |
| `pkg/server`            | `splitter-server`    | skeleton (tonic services)              |
| `pkg/cluster`           | —                    | TODO (needs `openraft` integration)    |
| `pkg/service/*`         | `splitter-server::*` | skeleton                               |
| `lib/service/session`   | `splitter-client`    | skeleton                               |
| `cmd/splitter`          | `splitter-cli` (`splitter` binary)    | skeleton CLI           |
| `cmd/splitterctl`       | `splitter-cli` (`splitterctl` binary) | skeleton CLI           |
| `proto/atoms/splitter`  | `splitter-proto`     | message types generated; gRPC services deferred (see note below) |

### Note on gRPC service generation

Several private services in `atoms.splitter.private` define RPC methods literally named `new` and `connect`. These collide with tonic-generated client constructor helpers (`Client::new`, `Client::connect`) when `build_client(true)` is enabled. The scoped port therefore generates protobuf **message types only** (`build_client(false).build_server(false)`). A full server port would rename the offending RPCs via `tonic_build::Builder::client_mod_attribute` or per-file method attributes.

## Roadmap to a full port

1. Rename conflicting RPCs in the `.proto` files (or configure tonic-build renames) and re-enable gRPC service generation.
2. Integrate [`openraft`](https://github.com/datafuselabs/openraft) in place of `hashicorp/raft`; persist log + state in `sled` or `redb` rather than BoltDB.
3. Implement the leader state machine on top of `splitter-allocation`: grants lifecycle (`Active → Allocated/Revoked → promote`), snapshot application, coordinator RPC handlers.
4. Port `lib/service/session` to a `tonic` bidirectional stream with heartbeat + grant-update mux.
5. Wire the `splitter` binary to boot gRPC (50051), health (8081), pod-to-pod (50052), and Raft (50053) ports, matching the Go server.

## License

This project is a reimplementation of the upstream Go code. The upstream is licensed under the Apache License 2.0; this port is made available under the same terms. See `LICENSE`.
