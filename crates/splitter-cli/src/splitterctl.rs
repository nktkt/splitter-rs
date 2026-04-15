//! `splitterctl` admin binary — Rust port skeleton of `cmd/splitterctl`.

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "splitterctl", version, about = "Splitter admin CLI (Rust port)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List known tenants.
    Tenants,
    /// List services for a tenant.
    Services {
        #[arg(long)]
        tenant: String,
    },
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let cli = Cli::parse();
    match cli.command {
        Commands::Tenants => {
            tracing::info!("splitterctl tenants (skeleton)");
        }
        Commands::Services { tenant } => {
            tracing::info!(tenant, "splitterctl services (skeleton)");
        }
    }
    Ok(())
}
