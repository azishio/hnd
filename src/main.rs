use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use hnd::{
    ir::Decision,
    review::{Snapshot, review},
    source::Document,
};
use serde::Serialize;
use serde_json::json;

#[derive(Parser)]
#[command(
    name = "HND",
    bin_name = "hnd",
    version,
    about,
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Expand a hierarchy or flat lab into the versioned L2 IR.
    Compile { design: PathBuf },
    /// Compare two independent designs using static L2 forwarding.
    Impact {
        before: PathBuf,
        after: PathBuf,
        /// Approved v0.5 requirements JSON.
        #[arg(long)]
        baseline: PathBuf,
        /// Previously approved SHA-256 of the exact baseline bytes.
        #[arg(long)]
        pin: String,
        /// Additional requirements to score separately.
        #[arg(long)]
        candidate: Option<PathBuf>,
    },
}

fn load(path: &Path) -> Result<Snapshot> {
    Snapshot::compile(&Document::read(path)?).with_context(|| format!("compile {}", path.display()))
}

fn emit(report: &impl Serialize, decision: Decision) -> Result<Decision> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, report)?;
    writeln!(out)?;
    Ok(decision)
}

fn run(command: Command) -> Result<Decision> {
    match command {
        Command::Compile { design } => {
            let snapshot = load(&design)?;
            emit(&snapshot, snapshot.decision())
        }
        Command::Impact {
            before,
            after,
            baseline,
            pin,
            candidate,
        } => {
            let before = load(&before)?;
            let after = load(&after)?;
            let report = review(
                &before,
                &after,
                &Document::read(&baseline)?,
                &pin,
                candidate.as_deref().map(Document::read),
            )?;
            emit(&report, report.decision)
        }
    }
}

fn main() -> ExitCode {
    let decision = run(Cli::parse().command).unwrap_or_else(|err| {
        let report = json!({"decision":Decision::Unknown, "error": format!("{err:#}")});
        let _ = writeln!(io::stdout().lock(), "{report}");
        Decision::Unknown
    });
    decision.exit_code().into()
}
