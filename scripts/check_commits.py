"""Check HND's Conventional Commits policy from a Git hook or a history range."""
import argparse
from pathlib import Path
import re
import subprocess
import sys

TYPES = "build chore ci docs feat fix perf refactor revert style test".split()
HEADER = re.compile(r"([a-z]+)(?:\([^()\s]+\))?!?: \S.*")
BREAKING = re.compile(r"BREAKING[ -]CHANGE\b")
TRAILER = re.compile(r"(?:BREAKING CHANGE|[\w-]+)(?:: | #)\S.*")


def error(message):
    lines = message.splitlines()
    header = HEADER.fullmatch(lines[0]) if lines else None
    if not header or header[1] not in TYPES:
        return ("expected 'type(scope)!: description' (scope and ! optional), "
                "type must be one of " + ", ".join(TYPES))
    if len(lines) > 1 and lines[1].strip():
        return "leave a blank line after the subject"

    # A breaking change can also be declared without '!' in a footer.
    in_trailers = False
    previous = ""
    for line in lines[2:]:
        if BREAKING.match(line):
            if not re.fullmatch(r"BREAKING[ -]CHANGE: \S.*", line):
                return "expected 'BREAKING CHANGE: description'"
            if not in_trailers and previous:
                return "leave a blank line before the footer block"
        if not line.strip():
            in_trailers = False
        elif TRAILER.fullmatch(line) and not previous:
            in_trailers = True
        previous = line.strip()
    return None


def messages(args):
    if args.file is not None:
        # Honor Git's comment marker and its normal whitespace cleanup on edit.
        text = subprocess.check_output(
            ["git", "stripspace", "--strip-comments"], input=args.file.read_bytes()
        )
        yield str(args.file), text.decode("utf-8")
        return

    # NUL separates fields so a multi-line body never becomes a new subject.
    data = subprocess.check_output([
        "git", "log", "--no-show-signature", "-z", "--format=%H%x00%B",
        "--end-of-options", args.range, "--",
    ])
    if data:
        fields = data.removesuffix(b"\0").decode("utf-8").split("\0")
        if len(fields) % 2:
            raise ValueError("invalid git log record")
        for i in range(0, len(fields), 2):
            yield fields[i][:12], fields[i + 1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--file", type=Path, help="Git commit message file")
    mode.add_argument("--range", help="Git revision or range, e.g. HEAD or BASE..HEAD")
    failed = False
    try:
        for name, text in messages(parser.parse_args()):
            reason = error(text)
            if reason:
                print(f"{name}: {reason}", file=sys.stderr)
                failed = True
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        print(f"Cannot read commit messages: {exc}", file=sys.stderr)
        return 2
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
