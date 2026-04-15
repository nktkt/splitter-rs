//! Build script: compile `.proto` files into Rust bindings using tonic-build.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // manifest_dir = .../ver-10/splitter-rs/crates/splitter-proto
    // go up 3: ver-10, then splitter/proto
    let proto_root = manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("splitter")
        .join("proto");

    if !proto_root.exists() {
        println!(
            "cargo:warning=proto root {} does not exist — skipping proto build",
            proto_root.display()
        );
        return;
    }

    let proto_files: Vec<PathBuf> = vec![
        "atoms/splitter/lib/service/location/location.proto",
        "atoms/splitter/lib/service/session/session.proto",
        "atoms/splitter/model.proto",
        "atoms/splitter/cluster.proto",
        "atoms/splitter/consumer.proto",
        "atoms/splitter/consumerapi.proto",
        "atoms/splitter/management.proto",
        "atoms/splitter/managementapi.proto",
        "atoms/splitter/placement.proto",
        "atoms/splitter/placementapi.proto",
        "atoms/splitter/private/cluster.proto",
        "atoms/splitter/private/coordinator.proto",
        "atoms/splitter/private/leader.proto",
        "atoms/splitter/private/observer.proto",
        "atoms/splitter/private/operation.proto",
        "atoms/splitter/private/placement.proto",
        "atoms/splitter/private/state.proto",
    ]
    .into_iter()
    .map(|p| proto_root.join(p))
    .collect();

    for p in &proto_files {
        println!("cargo:rerun-if-changed={}", p.display());
    }

    // For the scoped Rust port we generate protobuf message types only. Several private
    // services (`atoms.splitter.private`) have RPC methods literally named `new` or
    // `connect`, which collide with the tonic-generated client constructor helpers of the
    // same names. A full port would disambiguate via per-method attributes; the skeleton
    // only needs the message types.
    tonic_build::configure()
        .build_client(false)
        .build_server(false)
        .compile_protos(
            &proto_files
                .iter()
                .map(|p| p.to_str().unwrap())
                .collect::<Vec<_>>(),
            &[proto_root.to_str().unwrap()],
        )
        .expect("tonic-build compile failed");
}
