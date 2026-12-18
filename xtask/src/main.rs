//! Repository maintenance commands. No connection to GitHub is required.
mod commits;
mod demo;
mod docs;
mod schema;

use clap::{Parser, Subcommand};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check HND's Conventional Commits policy in a hook or across history.
    Commits(commits::Input),
    /// Verify containerlab artifacts using the official 0.83.0 schema.
    ClabSchema { file: PathBuf },
    /// Verify the GitHub Pages allowlist, asset hashes and link graph.
    Docs {
        /// Refresh versioned asset URLs after all checks pass.
        #[arg(long)]
        write: bool,
    },
}

fn main() -> ExitCode {
    match Cli::parse().task {
        Task::Commits(input) => match commits::check(input) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(err) => {
                eprintln!("Cannot read commit messages: {err:#}");
                ExitCode::from(2)
            }
        },
        Task::Docs { write } => status(docs::check(write)),
        Task::ClabSchema { file } => status(schema::check(&file)),
    }
}

fn status(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commits_requires_exactly_one_source() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["xtask", "commits"].into_iter().chain(args.iter().copied()))
        };
        assert!(parse(&["--range", "HEAD"]).is_ok());
        assert!(parse(&["--file", "COMMIT_EDITMSG"]).is_ok());
        assert!(parse(&[]).is_err());
        assert!(parse(&["--file", "COMMIT_EDITMSG", "--range", "HEAD"]).is_err());
    }
}
