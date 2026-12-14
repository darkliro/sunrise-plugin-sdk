#!/usr/bin/env python3
"""Fail when a current-declaration version site disagrees with the crate.

Both expectations are derived, never hardcoded:

- the package version from ``[package] version`` in ``Cargo.toml``;
- the API version from ``CURRENT_API_VERSION`` in ``src/plugin.rs``.

Checked sites (this list is the whole scope):

- ``README.md``: the ``- **Version:**`` header, every ``tag = "v..."`` line in the
  *Quick start* section, and every ``ApiVersion::new(..)`` in *Scaffold a new plugin*.
- ``templates/new-sunrise-plugin/README.md``: the *Ship it* ``tag`` and its
  ``ApiVersion::new(..)`` claim.
- ``templates/new-sunrise-plugin/src/lib.rs``: every ``ApiVersion::new(..)``.

Every literal at those sites must equal the derived value, so a future ``v5.0.0`` or a
``v4.1.0`` typo fails as surely as yesterday's stale tag. A missing site also fails: the
gate is fail-closed rather than quietly checking nothing.

Exempt, and never read: ``CHANGELOG.md`` (historical Keep-a-Changelog entries) and
``MIGRATING-3.x-TO-4.0.md`` (before/after 3.x examples). Both legitimately carry 3.x
literals; the only ways to make a check over them go green would be to exempt them
silently or to erase the history that makes them useful.

Scope note: the five sibling plugin repositories have no equivalent gate, so this check
covers the SDK repository only.

Exit codes: 0 clean, 1 drift or missing site, 2 usage error.
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from pathlib import Path

VERSION_HEADER_RE = re.compile(
    r"^[ \t]*[-*][ \t]*\*\*Version:\*\*[ \t]+(\S+)[ \t]*$", re.MULTILINE
)
TAG_RE = re.compile(r'tag\s*=\s*"([^"]*)"')
API_NEW_RE = re.compile(r"ApiVersion::new\s*\(\s*(\d+)\s*,\s*(\d+)\s*\)")
SECTION_RE = re.compile(r"^## (.+?)\s*$", re.MULTILINE)
MANIFEST_VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$")
API_DECL_RE = re.compile(
    r"CURRENT_API_VERSION\s*:\s*ApiVersion\s*=\s*"
    r"(?:ApiVersion\s*\{\s*(?P<fields>[^}]*)\}|ApiVersion\s*::\s*new\s*\((?P<args>[^)]*)\))"
)

def read_text(path: Path, errors: list[str]) -> str | None:
    try:
        return path.read_text(encoding="utf-8")
    except OSError as exc:
        errors.append(f"{path.name}: cannot read ({exc})")
        return None


def line_at(text: str, offset: int, base_line: int) -> int:
    return base_line + text.count("\n", 0, offset)


def find_section(text: str, heading: str, rel: str, errors: list[str]) -> tuple[int, str] | None:
    """Return (line of first body character, body) for an H2 section."""
    headings = list(SECTION_RE.finditer(text))
    for index, match in enumerate(headings):
        if match.group(1).strip().strip("`") == heading:
            start = match.end()
            end = headings[index + 1].start() if index + 1 < len(headings) else len(text)
            return line_at(text, start, 1), text[start:end]
    errors.append(f'{rel}: section "## {heading}" not found')
    return None


def manifest_version(root: Path, errors: list[str]) -> str | None:
    path = root / "Cargo.toml"
    text = read_text(path, errors)
    if text is None:
        return None
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        errors.append(f"Cargo.toml: cannot parse TOML ({exc})")
        return None
    version = data.get("package", {}).get("version")
    if not isinstance(version, str):
        errors.append("Cargo.toml: [package] version is missing")
        return None
    if not MANIFEST_VERSION_RE.fullmatch(version):
        errors.append(f"Cargo.toml: [package] version {version!r} is not MAJOR.MINOR.PATCH")
        return None
    return version


def api_version(root: Path, errors: list[str]) -> tuple[int, int] | None:
    path = root / "src" / "plugin.rs"
    text = read_text(path, errors)
    if text is None:
        return None
    match = API_DECL_RE.search(text)
    if match is None:
        errors.append("src/plugin.rs: no `CURRENT_API_VERSION: ApiVersion = ..` declaration")
        return None
    if match.group("fields") is not None:
        major = re.search(r"major\s*:\s*(\d+)", match.group("fields"))
        minor = re.search(r"minor\s*:\s*(\d+)", match.group("fields"))
        if major is None or minor is None:
            errors.append("src/plugin.rs: CURRENT_API_VERSION literal is missing major/minor")
            return None
        return int(major.group(1)), int(minor.group(1))
    parts = [part.strip() for part in match.group("args").split(",")]
    if len(parts) != 2 or not all(part.isdigit() for part in parts):
        errors.append("src/plugin.rs: CURRENT_API_VERSION::new takes two numeric arguments")
        return None
    return int(parts[0]), int(parts[1])


def check_version_header(rel: str, text: str, base_line: int, version: str, errors: list[str]) -> int:
    matches = list(VERSION_HEADER_RE.finditer(text))
    if not matches:
        errors.append(f"{rel}: no `- **Version:**` header found")
        return 0
    for match in matches:
        found = match.group(1)
        if found != version:
            errors.append(
                f"{rel}:{line_at(text, match.start(), base_line)}: "
                f"Version header is {found}, expected {version} (from Cargo.toml)"
            )
    return len(matches)


def check_tags(
    rel: str, text: str, base_line: int, version: str, where: str, errors: list[str]
) -> int:
    matches = list(TAG_RE.finditer(text))
    if not matches:
        errors.append(f'{rel}: no `tag = "v..."` declaration in {where}')
        return 0
    expected = f"v{version}"
    for match in matches:
        found = match.group(1)
        if found != expected:
            errors.append(
                f"{rel}:{line_at(text, match.start(), base_line)}: "
                f"tag is {found!r}, expected {expected!r} (from Cargo.toml)"
            )
    return len(matches)


def check_api_new(
    rel: str, text: str, base_line: int, api: tuple[int, int], where: str, errors: list[str]
) -> int:
    matches = list(API_NEW_RE.finditer(text))
    if not matches:
        errors.append(f"{rel}: no `ApiVersion::new(..)` declaration in {where}")
        return 0
    expected = f"ApiVersion::new({api[0]}, {api[1]})"
    for match in matches:
        found = (int(match.group(1)), int(match.group(2)))
        if found != api:
            errors.append(
                f"{rel}:{line_at(text, match.start(), base_line)}: "
                f"{match.group(0)} disagrees with CURRENT_API_VERSION {expected} "
                "(from src/plugin.rs)"
            )
    return len(matches)


def check_readme(root: Path, version: str, api: tuple[int, int], errors: list[str]) -> int:
    rel = "README.md"
    text = read_text(root / rel, errors)
    if text is None:
        return 0
    sites = check_version_header(rel, text, 1, version, errors)

    quick_start = find_section(text, "Quick start", rel, errors)
    if quick_start is not None:
        sites += check_tags(rel, quick_start[1], quick_start[0], version, "Quick start", errors)

    scaffold = find_section(text, "Scaffold a new plugin", rel, errors)
    if scaffold is not None:
        sites += check_api_new(rel, scaffold[1], scaffold[0], api, "Scaffold a new plugin", errors)

    return sites


def check_template_readme(root: Path, version: str, api: tuple[int, int], errors: list[str]) -> int:
    rel = "templates/new-sunrise-plugin/README.md"
    text = read_text(root / rel, errors)
    if text is None:
        return 0
    ship_it = find_section(text, "Ship it", rel, errors)
    if ship_it is None:
        return 0
    body, base_line = ship_it[1], ship_it[0]
    return check_tags(rel, body, base_line, version, "Ship it", errors) + check_api_new(
        rel, body, base_line, api, "Ship it", errors
    )


def check_template_lib(root: Path, api: tuple[int, int], errors: list[str]) -> int:
    rel = "templates/new-sunrise-plugin/src/lib.rs"
    text = read_text(root / rel, errors)
    if text is None:
        return 0
    return check_api_new(rel, text, 1, api, "the template crate", errors)


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Fail when current-declaration doc versions drift from the crate."
    )
    parser.add_argument(
        "root",
        nargs="?",
        default=".",
        help="Path to the Sunrise plugin SDK repository root (default: .)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    root = Path(args.root).resolve()
    if not root.is_dir():
        print(f"ERROR: repository root does not exist: {root}", file=sys.stderr)
        return 2

    errors: list[str] = []
    version = manifest_version(root, errors)
    api = api_version(root, errors)

    sites = 0
    if version is not None and api is not None:
        sites += check_readme(root, version, api, errors)
        sites += check_template_readme(root, version, api, errors)
        sites += check_template_lib(root, api, errors)

    if errors:
        for error in errors:
            print(f"FAIL: {error}", file=sys.stderr)
        return 1

    print(
        f"OK: {sites} doc version site(s) match Cargo.toml {version} "
        f"and CURRENT_API_VERSION {api[0]}.{api[1]} for {root}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
