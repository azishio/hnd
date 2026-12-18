use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use hnd::{
    compare, expand,
    ir::Decision,
    lab, model,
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
    after_help = "Exit codes: 0 pass or warnings, 1 violation, 2 invalid input or unknown.",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Revisions {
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
}

#[derive(Subcommand)]
enum Command {
    /// Validate a normalized JSON record or non-empty list of records.
    Validate { file: PathBuf },
    /// Expand a hierarchy and export normalized boundary records.
    Expand { design: PathBuf },
    /// Expand a hierarchy or flat lab into the versioned L2 IR.
    Compile { design: PathBuf },
    /// Compare two independent designs using static L2 forwarding.
    Impact(Revisions),
    /// Render a three-host access lab in a new containerlab directory.
    Build {
        design: PathBuf,
        #[arg(long, value_parser = ["before", "after"])]
        case: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Compare three-host access labs using predictions or saved observations.
    #[command(group(clap::ArgGroup::new("mode").required(true).args(["static_mode", "reports"])))]
    Compare {
        #[command(flatten)]
        revisions: Revisions,
        /// Predict delivery using VLAN membership.
        #[arg(long = "static")]
        static_mode: bool,
        /// Validate and replay a matched pair of measurement reports.
        #[arg(long, num_args = 2, value_names = ["BEFORE_JSON", "AFTER_JSON"])]
        reports: Option<Vec<PathBuf>>,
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
        Command::Validate { file } => {
            let count = model::validate(&Document::read(&file)?.json()?)?;
            emit(&json!({"valid":true, "records":count}), Decision::Pass)
        }
        Command::Expand { design } => {
            let snapshot = load(&design)?;
            emit(&expand::expand(snapshot.topology())?, snapshot.decision())
        }
        Command::Compile { design } => {
            let snapshot = load(&design)?;
            emit(&snapshot, snapshot.decision())
        }
        Command::Impact(args) => {
            let before = load(&args.before)?;
            let after = load(&args.after)?;
            let report = review(
                &before,
                &after,
                &Document::read(&args.baseline)?,
                &args.pin,
                args.candidate.as_deref().map(Document::read),
            )?;
            emit(&report, report.decision)
        }
        Command::Build { design, case, out } => {
            let data = Document::read(&design)?.topology()?;
            emit(&lab::build(&case, &data, &out)?, Decision::Pass)
        }
        Command::Compare {
            revisions: args,
            reports,
            ..
        } => {
            let observations = reports
                .map(|paths| -> Result<_> {
                    Ok([
                        Document::read(&paths[0])?.json()?,
                        Document::read(&paths[1])?.json()?,
                    ])
                })
                .transpose()?;
            let (report, decision) = compare::compare(
                &Document::read(&args.before)?.topology()?,
                &Document::read(&args.after)?.topology()?,
                &Document::read(&args.baseline)?,
                &args.pin,
                args.candidate.as_deref().map(Document::read),
                observations,
            )?;
            emit(&report, decision)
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
