import importlib.util
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"

# Every release workflow promises its GitHub Release notes come from a
# changelog section (RELEASING.md); each row is the line that makes that true.
NOTES_SOURCES = [
    ("release.yml", "taiki-e/create-gh-release-action@", "changelog: CHANGELOG.md"),
    ("mobile-release.yml", "Extract the release notes", "mobile/alix/CHANGELOG.md"),
]

# Each release body is written by scripts/release_notes.py, which puts the
# section's breaking entries first; each row is the step that runs it.
NOTES_BODIES = [
    (
        "release.yml",
        "Open the release notes with the breaking changes",
        ['scripts/release_notes.py CHANGELOG.md "${GITHUB_REF_NAME#v}"', "gh release edit"],
    ),
    (
        "mobile-release.yml",
        "Extract the release notes",
        ['scripts/release_notes.py mobile/alix/CHANGELOG.md "$MOBILE_VERSION"'],
    ),
]

SCRIPT = ROOT / "scripts" / "release_notes.py"
_spec = importlib.util.spec_from_file_location("release_notes", SCRIPT)
release_notes = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(release_notes)

def heading(version, date):
    return f"## [{version}] - {date}"


CRATE = f"""# Changelog

## [Unreleased]

### Added

- Not yet released.

{heading("1.2.0", "2026-01-02")}

### Added

- A plain addition.

### Removed

- Breaking: the key `old` is gone; a config that
  sets it fails to load.

### Changed

- A change that breaks nothing.
- Breaking: `--from` is renamed `--source`.

  ```sh
  tool --source x
  ```

- **Breaking (deck format): a bare `#` is an error.**

{heading("1.1.0", "2026-01-01")}

### Fixed

- Breaking: an older break.
"""

CRATE_BODY = """## Breaking changes

- The key `old` is gone; a config that
  sets it fails to load.
- `--from` is renamed `--source`.

  ```sh
  tool --source x
  ```
- **A bare `#` is an error.**

### Added

- A plain addition.

### Removed

- Breaking: the key `old` is gone; a config that
  sets it fails to load.

### Changed

- A change that breaks nothing.
- Breaking: `--from` is renamed `--source`.

  ```sh
  tool --source x
  ```

- **Breaking (deck format): a bare `#` is an error.**
"""

MOBILE = f"""# Changelog

{heading("0.4.0", "2026-01-02")}

### Changed

- **Breaking:** pairings are keyed by root identity;
  re-pair once.
- The list is calmer.

{heading("0.3.0", "2026-01-01")}

### Fixed

- A fix.

{heading("0.2.0", "2026-01-01")}
"""

MOBILE_BODY = """## Breaking changes

- Pairings are keyed by root identity;
  re-pair once.

### Changed

- **Breaking:** pairings are keyed by root identity;
  re-pair once.
- The list is calmer.
"""

BODIES = [
    ("breaking entries in two subsections, one multi-line with a fence", CRATE, "1.2.0", CRATE_BODY),
    ("the mobile marker style", MOBILE, "0.4.0", MOBILE_BODY),
    ("a section with no breaking entry is the section alone", MOBILE, "0.3.0", "### Fixed\n\n- A fix.\n"),
    ("a version with no heading", MOBILE, "9.9.9", None),
    ("a heading with nothing under it", MOBILE, "0.2.0", None),
    ("a version that is a prefix of another is not that other", CRATE, "1.2", None),
]


def step_block(text, anchor):
    lines = text.splitlines()
    start = next(i for i, line in enumerate(lines) if anchor in line)
    block = [lines[start]]
    for line in lines[start + 1:]:
        if line.startswith("      - ") or not line.strip():
            break
        block.append(line)
    return "\n".join(block)


class ReleaseNotesTest(unittest.TestCase):
    def test_every_release_workflow_names_the_changelog_its_notes_come_from(self):
        for workflow, anchor, needle in NOTES_SOURCES:
            with self.subTest(workflow=workflow):
                text = (WORKFLOWS / workflow).read_text(encoding="utf-8")
                self.assertIn(
                    needle,
                    step_block(text, anchor),
                    f"{workflow}: the step at '{anchor}' must name {needle}",
                )

    def test_every_release_workflow_writes_its_body_with_the_notes_script(self):
        for workflow, anchor, needles in NOTES_BODIES:
            text = (WORKFLOWS / workflow).read_text(encoding="utf-8")
            block = step_block(text, anchor)
            for needle in needles:
                with self.subTest(workflow=workflow, needle=needle):
                    self.assertIn(
                        needle,
                        block,
                        f"{workflow}: the step at '{anchor}' must run {needle}",
                    )

    def test_a_release_body_opens_with_its_sections_breaking_entries(self):
        for name, text, version, expected in BODIES:
            with self.subTest(name=name):
                self.assertEqual(
                    release_notes.release_body(text, version),
                    expected,
                    f"{name}: body for [{version}]",
                )

    def test_a_missing_section_exits_non_zero_and_names_the_version(self):
        with tempfile.TemporaryDirectory() as directory:
            changelog = pathlib.Path(directory) / "CHANGELOG.md"
            changelog.write_text(MOBILE, encoding="utf-8")
            for version, code, out, err in [
                ("0.3.0", 0, "### Fixed\n\n- A fix.\n", ""),
                ("9.9.9", 1, "", f"no [9.9.9] section with entries in {changelog}\n"),
            ]:
                with self.subTest(version=version):
                    run = subprocess.run(
                        [sys.executable, str(SCRIPT), str(changelog), version],
                        capture_output=True,
                        text=True,
                    )
                    self.assertEqual(
                        (run.returncode, run.stdout, run.stderr),
                        (code, out, err),
                        f"[{version}]: exit code, stdout, stderr",
                    )


if __name__ == "__main__":
    unittest.main()
