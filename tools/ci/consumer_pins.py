#!/usr/bin/env python3
"""Fail when a sibling consumer of the SDK pins a version it cannot resolve.

The consumer set is machine-enumerated, never listed by hand. On a development
machine the SDK checkout lives next to its consumers; every sibling repository
whose root ``Cargo.toml`` names ``sunrise-plugin-sdk`` as a dependency is a
consumer, whether or not it is one of the fifteen plugins we know about.

Both expectations are derived, never hardcoded:

- the package version from ``[package] version`` in the SDK ``Cargo.toml``;
- the API version from ``CURRENT_API_VERSION`` in ``src/plugin.rs``, whose
  ``major.minor`` must agree with the package version so the tag under test
  (``v<version>``) is unambiguous.

Failure modes (exit 1):

- a consumer's ``version`` requirement does not accept the SDK version, under
  Cargo's caret/tilde/wildcard/comparator semantics including multi-comparator
  ranges such as ``">=4.0, <6.0"``;
- a consumer names the SDK but declares no version requirement at all (a path or
  git dependency cannot be checked against the tag);
- the enumeration is empty while a sibling ecosystem exists;
- fewer consumers are discovered than the filesystem names, i.e. a manifest that
  names the SDK is unreadable or unparseable;
- the SDK manifest and ``CURRENT_API_VERSION`` disagree.

The gate is a no-op (exit 0, explicit ``SKIP``) when the SDK checkout is absent
or no sibling Cargo project exists: a lone CI checkout has no ecosystem to
enumerate. It fails closed as soon as an ecosystem is present.

Usage: ``python3 tools/ci/consumer_pins.py [SDK_ROOT]``
Exit codes: 0 clean or skipped, 1 stale pin / short enumeration, 2 usage error.
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

SDK_NAME = "sunrise-plugin-sdk"

MANIFEST_VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$")
API_DECL_RE = re.compile(
    r"CURRENT_API_VERSION\s*:\s*ApiVersion\s*=\s*"
    r"(?:ApiVersion\s*\{\s*(?P<fields>[^}]*)\}|ApiVersion\s*::\s*new\s*\((?P<args>[^)]*)\))"
)

# Cheap, parse-independent recognition of a root manifest that names the SDK as a
# dependency. It is used only to derive the enumeration floor: the TOML parse below
# is authoritative for the actual consumer set.
DEP_KEY_RE = re.compile(r'(?m)^\s*["\']?sunrise-plugin-sdk["\']?\s*=')
DEP_TABLE_RE = re.compile(
    r'(?m)^\s*\[[^\]\n]*\bdependencies\s*\.\s*["\']?sunrise-plugin-sdk["\']?\s*\]'
)
ALIAS_RE = re.compile(r'\bpackage\s*=\s*"sunrise-plugin-sdk"')

_COMPARATOR_RE = re.compile(r"^(?P<op>\^|~|=|>=|<=|>|<)?\s*(?P<ver>\S+)$")
_VERSION_PARTS_RE = re.compile(
    r"^(?P<core>[0-9xX*]+(?:\.[0-9xX*]+){0,2})"
    r"(?:-(?P<pre>[0-9A-Za-z.-]+))?"
    r"(?:\+[0-9A-Za-z.-]+)?$"
)


class RequirementError(ValueError):
    """A version requirement is syntactically invalid or cannot be evaluated."""


def _pre_cmp(left: tuple[str, ...], right: tuple[str, ...]) -> int:
    if not left and not right:
        return 0
    if not left:
        return 1
    if not right:
        return -1
    for a, b in zip(left, right):
        if a == b:
            continue
        a_num, b_num = a.isdigit(), b.isdigit()
        if a_num and b_num:
            return -1 if int(a) < int(b) else 1
        if a_num:
            return -1
        if b_num:
            return 1
        return -1 if a < b else 1
    if len(left) == len(right):
        return 0
    return -1 if len(left) < len(right) else 1


@dataclass(frozen=True)
class Version:
    core: tuple[int, int, int]
    pre: tuple[str, ...] = ()

    def __lt__(self, other: "Version") -> bool:
        return self._cmp(other) < 0

    def __le__(self, other: "Version") -> bool:
        return self._cmp(other) <= 0

    def __gt__(self, other: "Version") -> bool:
        return self._cmp(other) > 0

    def __ge__(self, other: "Version") -> bool:
        return self._cmp(other) >= 0

    def _cmp(self, other: "Version") -> int:
        if self.core != other.core:
            return -1 if self.core < other.core else 1
        return _pre_cmp(self.pre, other.pre)

    def __str__(self) -> str:
        text = ".".join(str(part) for part in self.core)
        return f"{text}-{'.'.join(self.pre)}" if self.pre else text


def parse_version(text: str) -> Version:
    """Parse a complete ``MAJOR.MINOR.PATCH[-pre]`` version."""
    match = _VERSION_PARTS_RE.fullmatch(text.strip())
    if match is None:
        raise RequirementError(f"{text!r} is not a version")
    parts = match.group("core").split(".")
    if len(parts) != 3 or not all(part.isdigit() for part in parts):
        raise RequirementError(f"{text!r} is not a complete MAJOR.MINOR.PATCH version")
    pre_text = match.group("pre")
    pre = tuple(pre_text.split(".")) if pre_text else ()
    return Version(tuple(int(part) for part in parts), pre)


def _pad(parts: list[int]) -> tuple[int, int, int]:
    values = (parts + [0, 0, 0])[:3]
    return values[0], values[1], values[2]


def _bump_last(parts: list[int]) -> tuple[int, int, int]:
    values = list(_pad(parts))
    index = len(parts) - 1
    values[index] += 1
    for trailing in range(index + 1, 3):
        values[trailing] = 0
    return values[0], values[1], values[2]


def _caret_upper(parts: list[int]) -> tuple[int, int, int]:
    major, minor, patch = _pad(parts)
    if major:
        return major + 1, 0, 0
    if minor:
        return 0, minor + 1, 0
    if patch:
        return 0, 0, patch + 1
    if len(parts) == 1:
        return 1, 0, 0
    if len(parts) == 2:
        return 0, 1, 0
    return 0, 0, 1


def _tilde_upper(parts: list[int]) -> tuple[int, int, int]:
    major, minor, _ = _pad(parts)
    if len(parts) >= 2:
        return major, minor + 1, 0
    return major + 1, 0, 0


def _constraints_for(part: str) -> list[tuple[str, Version]]:
    match = _COMPARATOR_RE.fullmatch(part.strip())
    if match is None:
        raise RequirementError(f"cannot parse comparator {part!r}")
    op = match.group("op") or "^"
    body = match.group("ver")
    if body in ("*", "x", "X"):
        return []
    version_match = _VERSION_PARTS_RE.fullmatch(body)
    if version_match is None:
        raise RequirementError(f"cannot parse version {body!r}")

    core_parts = version_match.group("core").split(".")
    if any(part in ("*", "x", "X") for part in core_parts):
        first_wildcard = next(
            index for index, part in enumerate(core_parts) if part in ("*", "x", "X")
        )
        if any(part not in ("*", "x", "X") for part in core_parts[first_wildcard:]):
            raise RequirementError(f"wildcard must be trailing in {body!r}")
        if any(part in ("*", "x", "X") for part in core_parts[:first_wildcard]):
            raise RequirementError(f"wildcard must be trailing in {body!r}")
        if op not in ("^", "="):
            raise RequirementError(f"operator {op!r} cannot be combined with a wildcard")
        numbers = [int(part) for part in core_parts[:first_wildcard]]
        lower = _pad(numbers)
        if first_wildcard == 0:
            return []
        upper = list(lower)
        upper[first_wildcard - 1] += 1
        for trailing in range(first_wildcard, 3):
            upper[trailing] = 0
        return [(">=", Version(lower)), ("<", Version(tuple(upper)))]

    numbers = [int(part) for part in core_parts]
    pre_text = version_match.group("pre")
    pre = tuple(pre_text.split(".")) if pre_text else ()
    if pre and len(numbers) != 3:
        raise RequirementError(f"pre-release needs a full version in {body!r}")
    lower = Version(_pad(numbers), pre)

    if op in ("^", "~"):
        upper = _caret_upper(numbers) if op == "^" else _tilde_upper(numbers)
        return [(">=", lower), ("<", Version(upper))]
    if op == "=":
        if len(numbers) == 3:
            return [("==", lower)]
        return [(">=", lower), ("<", Version(_bump_last(numbers)))]
    if op == ">=":
        return [(">=", lower)]
    if op == ">":
        if len(numbers) == 3:
            return [(">", lower)]
        return [(">=", Version(_bump_last(numbers)))]
    if op == "<":
        return [("<", lower)]
    if op == "<=":
        if len(numbers) == 3:
            return [("<=", lower)]
        return [("<", Version(_bump_last(numbers)))]
    raise RequirementError(f"unknown operator {op!r}")


def parse_requirement(requirement: str) -> list[tuple[str, Version]]:
    if "||" in requirement:
        raise RequirementError("Cargo requirements do not support '||'")
    parts = [part.strip() for part in requirement.split(",")]
    if not parts or any(not part for part in parts):
        raise RequirementError(f"empty comparator in requirement {requirement!r}")
    constraints: list[tuple[str, Version]] = []
    for part in parts:
        constraints.extend(_constraints_for(part))
    return constraints


def requirement_accepts(requirement: str, version: Version) -> bool:
    constraints = parse_requirement(requirement)
    if version.pre and not any(
        bound.pre and bound.core == version.core for _, bound in constraints
    ):
        return False
    for op, bound in constraints:
        comparison = version._cmp(bound)
        matched = {
            ">=": comparison >= 0,
            ">": comparison > 0,
            "<=": comparison <= 0,
            "<": comparison < 0,
            "==": comparison == 0,
        }[op]
        if not matched:
            return False
    return True


def describe_requirement(requirement: str) -> str:
    constraints = parse_requirement(requirement)
    if not constraints:
        return "*"
    return ", ".join(f"{op}{bound}" for op, bound in constraints)


@dataclass(frozen=True)
class Sdk:
    root: Path
    version: Version
    api: tuple[int, int]

    @property
    def tag(self) -> str:
        return f"v{self.version}"


@dataclass(frozen=True)
class Consumer:
    name: str
    manifest: Path
    specs: tuple[tuple[str, object], ...]


@dataclass(frozen=True)
class Check:
    consumer: Consumer
    requirements: tuple[tuple[str, str | None], ...]
    failures: tuple[str, ...]

    @property
    def passed(self) -> bool:
        return not self.failures


def read_text(path: Path) -> tuple[str | None, str | None]:
    try:
        return path.read_text(encoding="utf-8"), None
    except OSError as exc:
        return None, str(exc)


def load_sdk(root: Path, errors: list[str]) -> Sdk | None:
    manifest = root / "Cargo.toml"
    if not root.is_dir() or not manifest.is_file():
        return None
    text, read_error = read_text(manifest)
    if text is None:
        errors.append(f"{manifest}: cannot read ({read_error})")
        return None
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        errors.append(f"{manifest}: cannot parse TOML ({exc})")
        return None
    package = data.get("package", {})
    if package.get("name") != SDK_NAME:
        return None
    raw_version = package.get("version")
    if not isinstance(raw_version, str) or not MANIFEST_VERSION_RE.fullmatch(raw_version):
        errors.append(f"{manifest}: [package] version is missing or not MAJOR.MINOR.PATCH")
        return None
    try:
        version = parse_version(raw_version)
    except RequirementError as exc:
        errors.append(f"{manifest}: [package] version {raw_version!r}: {exc}")
        return None

    plugin = root / "src" / "plugin.rs"
    plugin_text, plugin_error = read_text(plugin)
    if plugin_text is None:
        errors.append(f"{plugin}: cannot read ({plugin_error})")
        return None
    api_match = API_DECL_RE.search(plugin_text)
    if api_match is None:
        errors.append(f"{plugin}: no `CURRENT_API_VERSION: ApiVersion = ..` declaration")
        return None
    if api_match.group("fields") is not None:
        major = re.search(r"major\s*:\s*(\d+)", api_match.group("fields"))
        minor = re.search(r"minor\s*:\s*(\d+)", api_match.group("fields"))
        if major is None or minor is None:
            errors.append(f"{plugin}: CURRENT_API_VERSION literal is missing major/minor")
            return None
        api = (int(major.group(1)), int(minor.group(1)))
    else:
        parts = [part.strip() for part in (api_match.group("args") or "").split(",")]
        if len(parts) != 2 or not all(part.isdigit() for part in parts):
            errors.append(f"{plugin}: CURRENT_API_VERSION::new takes two numeric arguments")
            return None
        api = (int(parts[0]), int(parts[1]))
    if version.core[0] != api[0] or version.core[1] < api[1]:
        errors.append(
            f"cannot derive one expected version: Cargo.toml is {version}, "
            f"CURRENT_API_VERSION is {api[0]}.{api[1]}"
        )
        return None
    return Sdk(root=root, version=version, api=api)


def names_sdk(raw: str) -> bool:
    return any(
        pattern.search(raw)
        for pattern in (DEP_KEY_RE, DEP_TABLE_RE, ALIAS_RE)
    )


def iter_sdk_specs(data: object) -> list[tuple[str, object]]:
    """Return every ``(table.path, spec)`` that depends on the SDK."""
    specs: dict[str, object] = {}

    def walk(node: object, path: tuple[str, ...]) -> None:
        if not isinstance(node, dict):
            return
        for key, value in node.items():
            child = path + (str(key),)
            if key == SDK_NAME and isinstance(value, (str, dict)):
                specs[".".join(child)] = value
            if (
                key != SDK_NAME
                and isinstance(value, dict)
                and value.get("package") == SDK_NAME
            ):
                specs[".".join(child)] = value
            walk(value, child)

    walk(data, ())
    return sorted(specs.items())


def requirement_of(spec: object) -> str | None:
    if isinstance(spec, str):
        return spec
    if isinstance(spec, dict):
        version = spec.get("version")
        if isinstance(version, str):
            return version
    return None


def check_consumer(consumer: Consumer, sdk: Sdk) -> Check:
    requirements: list[tuple[str, str | None]] = []
    failures: list[str] = []
    if not consumer.specs:
        failures.append("manifest names the SDK but declares no dependency on it")
    for table, spec in consumer.specs:
        requirement = requirement_of(spec)
        requirements.append((table, requirement))
        if requirement is None:
            failures.append(f"{table}: no `version` requirement to resolve")
            continue
        try:
            accepted = requirement_accepts(requirement, sdk.version)
            described = describe_requirement(requirement)
        except RequirementError as exc:
            failures.append(f"{table}: invalid version requirement {requirement!r} ({exc})")
            continue
        if not accepted:
            failures.append(
                f"{table}: version {requirement!r} ({described}) does not accept {sdk.version}"
            )
    return Check(consumer, tuple(requirements), tuple(failures))


def discover(
    sdk: Sdk,
) -> tuple[list[Consumer], list[str], int, int]:
    """Enumerate consumers, returning (consumers, problems, floor, project_count)."""
    siblings = sdk.root.parent
    problems: list[str] = []
    consumers: list[Consumer] = []
    named = 0
    sdk_checkouts: list[str] = []
    projects = 0
    try:
        entries = sorted(siblings.iterdir())
    except OSError as exc:
        return [], [f"cannot list {siblings}: {exc}"], 0, 0

    for entry in entries:
        if not entry.is_dir():
            continue
        try:
            if entry.resolve() == sdk.root:
                continue
        except OSError:
            pass
        manifest = entry / "Cargo.toml"
        if not manifest.is_file():
            continue
        projects += 1
        raw, read_error = read_text(manifest)
        if raw is None:
            # An unreadable manifest is an unknown: it might name the SDK, so the
            # gate cannot prove the enumeration is complete. Fail closed.
            problems.append(f"{manifest}: cannot read ({read_error})")
            named += 1
            continue
        if not names_sdk(raw):
            continue
        try:
            data = tomllib.loads(raw)
        except tomllib.TOMLDecodeError as exc:
            problems.append(f"{manifest}: names the SDK but cannot parse TOML ({exc})")
            named += 1
            continue
        package = data.get("package", {})
        if package.get("name") == SDK_NAME:
            sdk_checkouts.append(entry.name)
            continue
        specs = iter_sdk_specs(data)
        named += 1
        consumers.append(Consumer(entry.name, manifest, tuple(specs)))

    floor = named - len(sdk_checkouts)
    return consumers, problems, floor, projects


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Fail when a sibling consumer pins a version the SDK cannot satisfy."
    )
    parser.add_argument(
        "root",
        nargs="?",
        default=".",
        help="Path to the Sunrise plugin SDK checkout (default: .)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    root = Path(args.root).resolve()

    errors: list[str] = []
    sdk = load_sdk(root, errors)
    if sdk is None:
        if errors:
            for error in errors:
                print(f"FAIL: {error}", file=sys.stderr)
            return 1
        print(f"SKIP: no {SDK_NAME} checkout at {root}; nothing to enumerate")
        return 0

    consumers, problems, floor, projects = discover(sdk)
    if projects == 0 and not problems:
        print(f"SKIP: no sibling Cargo projects next to {sdk.root}; nothing to enumerate")
        return 0

    print(f"SDK: {SDK_NAME} {sdk.version} (CURRENT_API_VERSION {sdk.api[0]}.{sdk.api[1]}, tag {sdk.tag})")
    print(f"Ecosystem root: {sdk.root.parent}")
    print(f"Floor: {floor} manifest(s) name the SDK; discovered {len(consumers)} consumer(s)")

    checks = [check_consumer(consumer, sdk) for consumer in consumers]
    for check in checks:
        pins = ", ".join(
            f"{table}={requirement if requirement is not None else '<none>'}"
            for table, requirement in check.requirements
        ) or "<none>"
        status = "PASS" if check.passed else "FAIL"
        print(f"{status} {check.consumer.name:<28} {pins}")
        for failure in check.failures:
            print(f"     {failure}")

    for problem in problems:
        print(f"FAIL: {problem}", file=sys.stderr)
    if not consumers and floor == 0:
        print(
            f"FAIL: empty enumeration: {projects} sibling Cargo project(s) exist but "
            "none names the SDK",
            file=sys.stderr,
        )
    if len(consumers) < floor:
        print(
            f"FAIL: short enumeration: discovered {len(consumers)} consumer(s) "
            f"but the filesystem names {floor}",
            file=sys.stderr,
        )

    failed = [check for check in checks if not check.passed]
    passed = len(checks) - len(failed)
    print(
        f"{passed} of {len(checks)} consumer(s) accept {sdk.version}; "
        f"{len(failed)} reject it"
    )
    if failed or problems or not consumers or len(consumers) < floor:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
