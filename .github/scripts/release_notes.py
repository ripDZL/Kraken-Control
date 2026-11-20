"""Writes the release notes for a version: .github/release-notes.md with
{{VERSION}} / {{SHA256}} filled in and "What's new" taken from CHANGELOG.md.

    python .github/scripts/release_notes.py VERSION SHA256 OUT
    python .github/scripts/release_notes.py --check     (CI: Cargo.toml version)

Fails if CHANGELOG.md has no section for the version; warns (GitHub Actions
annotation) if that section is not dated yet.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
PLACEHOLDER = "<!-- Filled from CHANGELOG.md by .github/scripts/release_notes.py. -->"
HISTORY = "Full history: [CHANGELOG.md](https://github.com/ripDZL/Kraken-Control/blob/main/CHANGELOG.md)"


def changelog_entry(version: str) -> tuple[str, str]:
    """(heading date part, bullet text) of `## [version] - ...` in CHANGELOG.md."""
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    m = re.search(rf"^## \[{re.escape(version)}\](?: - ([^\n]*))?\n(.*?)(?=^## \[|\Z)", text, re.M | re.S)
    if not m:
        sys.exit(f"CHANGELOG.md has no '## [{version}]' section")
    body = m.group(2).strip()
    if not body:
        sys.exit(f"CHANGELOG.md section {version} is empty")
    return (m.group(1) or "").strip(), body


def cargo_version() -> str:
    m = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)
    if not m:
        sys.exit("no version in Cargo.toml")
    return m.group(1)


def notes(version: str, sha256: str) -> str:
    date, body = changelog_entry(version)
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", date):
        print(f"::warning::CHANGELOG.md section {version} is not dated ('{date or 'no date'}')")
    template = (ROOT / ".github" / "release-notes.md").read_text(encoding="utf-8")
    if PLACEHOLDER not in template:
        sys.exit(f"release-notes.md has no '{PLACEHOLDER}'")
    out = template.replace(PLACEHOLDER, f"{body}\n\n{HISTORY}")
    return out.replace("{{VERSION}}", version).replace("{{SHA256}}", sha256)


def main() -> None:
    if sys.argv[1:] == ["--check"]:
        v = cargo_version()
        notes(v, "0" * 64)
        items = sum(line.startswith("- ") for line in changelog_entry(v)[1].splitlines())
        print(f"release notes for {v}: What's new has {items} items")
        return
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    version, sha256, out = sys.argv[1:]
    pathlib.Path(out).write_text(notes(version, sha256), encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
