//! Native Jupyter entry point. Registration is the only operation that invokes Jupyter.
mod session;
mod transport;

use std::{env, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde_json::json;

#[derive(Parser)]
#[command(
    version,
    about = "Run Stata code in Jupyter with Rustata",
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true,
    arg_required_else_help = true
)]
struct Args {
    /// Connection file supplied by Jupyter.
    #[arg(short = 'f', long, required = true)]
    connection_file: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Register this executable as the current user's Rustata kernel.
    Install {
        /// Register in PREFIX/share/jupyter instead of the default user directory.
        #[arg(long)]
        prefix: Option<PathBuf>,
    },
}

fn install(prefix: Option<PathBuf>) -> Result<()> {
    let executable = env::current_exe()?;
    let spec = json!({
        "argv": [executable, "-f", "{connection_file}"],
        "display_name": "Rustata",
        "language": "stata",
        "interrupt_mode": "message"
    });
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("kernel.json"),
        serde_json::to_vec_pretty(&spec)?,
    )?;
    let mut jupyter = Command::new("jupyter");
    jupyter.args(["kernelspec", "install", "--name", "rustata"]);
    if let Some(prefix) = prefix {
        jupyter.arg("--prefix").arg(prefix);
    } else {
        jupyter.arg("--user");
    }
    let status = jupyter
        .arg(dir.path())
        .status()
        .context("could not run jupyter. Install Jupyter and ensure it is on PATH")?;
    ensure!(
        status.success(),
        "jupyter kernelspec install failed ({status})"
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    match args.command {
        Some(Action::Install { prefix }) => install(prefix),
        None => transport::run(&args.connection_file.context("missing connection file")?).await,
    }
}
