#!/usr/bin/env python3
"""Print a release's GitHub Release body from a changelog.

The body is the version's changelog section. When that section holds entries
marked breaking (`- Breaking: ...` or `- **Breaking:** ...`), they are
repeated first under `## Breaking changes`, so a reader updating from the
previous release meets them before the full list.

With `--check` nothing is printed: the exit code says whether the body would
fit a GitHub Release, and a section with no entries passes.

Stdlib only. Usage: release_notes.py [--check] CHANGELOG VERSION
"""
import re
import sys

LIMIT = 125_000

MARKER = re.compile(r"^- (\*\*)?Breaking(?: \([^)]*\))?:(\*\*)? ?")


def section(text, version):
    lines = text.splitlines()
    heading = re.compile(r"^## \[" + re.escape(version) + r"\]")
    start = next((i for i, line in enumerate(lines) if heading.match(line)), None)
    if start is None:
        return None
    body = []
    for line in lines[start + 1:]:
        if line.startswith("## ["):
            break
        body.append(line)
    while body and not body[0].strip():
        body.pop(0)
    while body and not body[-1].strip():
        body.pop()
    return body


def entries(body):
    current = None
    for line in body:
        if line.startswith("- "):
            if current:
                yield current
            current = [line]
        elif line and not line[0].isspace():
            if current:
                yield current
            current = None
        elif current is not None:
            current.append(line)
    if current:
        yield current


def unmarked(entry):
    match = MARKER.match(entry[0])
    if not match:
        return None
    rest = entry[0][match.end():]
    if match.group(1) and not match.group(2):
        rest = "**" + rest[:1].upper() + rest[1:]
    else:
        rest = rest[:1].upper() + rest[1:]
    lines = ["- " + rest] + entry[1:]
    while lines and not lines[-1].strip():
        lines.pop()
    return lines


def release_body(text, version):
    body = section(text, version)
    if body is None or not any(line.strip() for line in body):
        return None
    breaking = [lines for lines in map(unmarked, entries(body)) if lines]
    out = []
    if breaking:
        out.append("## Breaking changes")
        out.append("")
        for lines in breaking:
            out.extend(lines)
        out.append("")
    out.extend(body)
    return "\n".join(out) + "\n"


def too_long(body, path, version):
    if len(body) <= LIMIT:
        return None
    return (
        f"the release body for [{version}] in {path} is {len(body)} characters;"
        f" a GitHub Release takes at most {LIMIT}"
    )


def main(argv):
    args = argv[1:]
    check = args[:1] == ["--check"]
    if check:
        args = args[1:]
    if len(args) != 2:
        print("usage: release_notes.py [--check] CHANGELOG VERSION", file=sys.stderr)
        return 2
    path, version = args
    with open(path, encoding="utf-8") as handle:
        body = release_body(handle.read(), version)
    if body is None:
        if check:
            return 0
        print(f"no [{version}] section with entries in {path}", file=sys.stderr)
        return 1
    refusal = too_long(body, path, version)
    if refusal:
        print(refusal, file=sys.stderr)
        return 1
    if not check:
        sys.stdout.write(body)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
