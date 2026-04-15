//! `splitter` server binary — Rust port skeleton of `cmd/splitter`.
//!
//! The Go `cmd/splitter/cmd/start.go` sets up BoltDB + Raft + gRPC on four ports. Here we
//! provide a minimal CLI skeleton that wires clap for arguments and leaves boot-up of the
//! full control plane as a TODO. Running `splitter start` currently prints a banner and
//! exits.

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "splitter", version, about = "Splitter coordination server (Rust port)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the splitter server (skeleton — does not yet boot Raft/gRPC).
    Start {
        #[arg(long, default_value_t = 50051)]
        grpc_port: u16,
        #[arg(long, default_value_t = 8081)]
        health_port: u16,
        #[arg(long, default_value_t = 50052)]
        pod_port: u16,
        #[arg(long, default_value_t = 50053)]
        raft_port: u16,
    },
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Start {
            grpc_port,
            health_port,
            pod_port,
            raft_port,
        } => {
            tracing::info!(
                grpc_port,
                health_port,
                pod_port,
                raft_port,
                "splitter server (skeleton) — allocation engine crate is fully ported"
            );
        }
    }
    Ok(())
}
