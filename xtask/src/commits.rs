use anyhow::{Result, ensure};
use clap::Args;
use regex::Regex;
use std::{fs::File, path::PathBuf, process::Command, sync::LazyLock};

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(super) struct Input {
    /// Commit message file, cleaned according to Git's comment rules.
    #[arg(long)]
    file: Option<PathBuf>,
    /// Git revision or range, for example HEAD or BASE..HEAD.
    #[arg(long)]
    range: Option<String>,
}

const TYPES: &[&str] = &[
    "build", "chore", "ci", "docs", "feat", "fix", "perf", "refactor", "revert", "style", "test",
];

fn error(message: &str) -> Option<String> {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([a-z]+)(?:\([^()\s]+\))?!?: \S.*$").unwrap());
    static BREAKING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^BREAKING[ -]CHANGE\b").unwrap());
    static FOOTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^BREAKING[ -]CHANGE: \S.*$").unwrap());
    static TRAILER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:BREAKING CHANGE|[\w-]+)(?:: | #)\S.*$").unwrap());

    let mut lines = message.lines();
    let valid = lines
        .next()
        .and_then(|line| HEADER.captures(line))
        .is_some_and(|header| TYPES.contains(&&header[1]));
    if !valid {
        return Some(format!(
            "expected 'type(scope)!: description' (scope and ! optional), type must be one of {}",
            TYPES.join(", ")
        ));
    }
    if lines.next().is_some_and(|line| !line.trim().is_empty()) {
        return Some("leave a blank line after the subject".into());
    }
    let mut previous_blank = true;
    let mut in_trailers = false;
    for line in lines {
        if BREAKING.is_match(line) {
            if !FOOTER.is_match(line) {
                return Some("expected 'BREAKING CHANGE: description'".into());
            }
            if !in_trailers && !previous_blank {
                return Some("leave a blank line before the footer block".into());
            }
        }
        if line.trim().is_empty() {
            in_trailers = false;
        } else if previous_blank && TRAILER.is_match(line) {
            in_trailers = true;
        }
        previous_blank = line.trim().is_empty();
    }
    None
}

fn git(cmd: &mut Command) -> Result<String> {
    let out = cmd.output()?;
    ensure!(
        out.status.success(),
        "git failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8(out.stdout)?)
}

// Git separates hash/message pairs with NULs. Blank lines in the body do
// not introduce new subjects.
fn history(log: &str) -> Result<Vec<String>> {
    let mut fields = log.split_terminator('\0');
    let mut errors = Vec::new();
    while let Some(id) = fields.next() {
        let Some(message) = fields.next() else {
            anyhow::bail!("invalid git log record")
        };
        if let Some(reason) = error(message) {
            errors.push(format!("{id:.12}: {reason}"));
        }
    }
    Ok(errors)
}

pub(super) fn check(input: Input) -> Result<bool> {
    let mut cmd = Command::new("git");
    let errors = if let Some(path) = input.file {
        let message = git(cmd
            .args(["stripspace", "--strip-comments"])
            .stdin(File::open(&path)?))?;
        error(&message)
            .map(|reason| format!("{}: {reason}", path.display()))
            .into_iter()
            .collect()
    } else {
        let range = input.range.as_deref().expect("clap requires file or range");
        let log = git(cmd.args([
            "log",
            "--no-show-signature",
            "-z",
            "--format=%H%x00%B",
            "--end-of-options",
            range,
            "--",
        ]))?;
        history(&log)?
    };
    for message in &errors {
        eprintln!("{message}");
    }
    Ok(errors.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_headers() {
        for kind in TYPES {
            for suffix in ["", "!", "(cli)", "(model/v1)!"] {
                assert_eq!(error(&format!("{kind}{suffix}: 公開契約を検査する")), None);
            }
        }
    }

    #[test]
    fn invalid_headers() {
        for header in [
            "",
            "fix:",
            "fix:  ",
            "fix:  subject",
            "fix:subject",
            "Fix: something",
            "feat(): invalid",
            "feat(  ): invalid",
            "feat(missing: invalid",
            "unknown: subject",
            "Merge pull request #4",
            "fixup! fix: later",
            "squash! docs: later",
            "Revert \"docs: example\"",
        ] {
            assert!(error(header).is_some(), "{header}");
        }
    }

    #[test]
    fn body_and_breaking_change() {
        for separator in [" ", "-"] {
            let footer = format!("BREAKING{separator}CHANGE: rename input");
            for prefix in ["", "Details\n\n", "Details\n\nRefs #12\n"] {
                assert_eq!(
                    error(&format!("feat: change input\n\n{prefix}{footer}")),
                    None
                );
            }
            assert!(error(&format!("feat: change input\n\nDetails\n{footer}")).is_some());
        }
        assert!(error("fix: test\nMissing blank line").is_some());
        assert!(error("fix: test\n\nBREAKING CHANGE: ").is_some());
    }

    #[test]
    fn old_invalid_subject_not_hidden_by_new_valid_commit() {
        let errors = history(&format!(
            "{}\0feat: change\n\nBody\n\0{}\0unformatted\n\0",
            "a".repeat(40),
            "b".repeat(40)
        ))
        .unwrap();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("bbbbbbbbbbbb: "));
        assert!(history("").unwrap().is_empty());
        assert!(history("hash\0").is_err());
    }

    #[test]
    fn strip_git_comments() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("message with spaces");
        for (text, valid) in [
            ("# comment\ndocs: 説明を追加\n", true),
            ("# comments only\n", false),
            ("oops\n", false),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(
                check(Input {
                    file: Some(path.clone()),
                    range: None
                })
                .unwrap(),
                valid
            );
        }
    }
}
