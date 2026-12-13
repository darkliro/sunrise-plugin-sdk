#!/usr/bin/env python3
from __future__ import annotations

import argparse
import re
import sys
import tomllib
from pathlib import Path

STATUS_WEIGHTS = {
    "done": 1.0,
    "partial": 0.5,
}
MIN_MODULE_NON_EMPTY_LINES = 10
PUB_MOD_RE = re.compile(r"^\s*pub\s+mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
FORBIDDEN_CALL_RE = re.compile(r"\.(unwrap|expect)\s*\(")
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
EVENT_DECL_RE = re.compile(
    r"^\s*pub\s+(?:struct|enum)\s+([A-Za-z_][A-Za-z0-9_]*Event)\b"
)

# Reference listener families, taken from sunrise-coreprotect/src/listeners.
# A --strict run fails when one of these is absent from PARITY_LEDGER.toml.
REFERENCE_FAMILIES = {
    "blocks": "src/listeners/blocks.rs",
    "player": "src/listeners/player.rs",
    "containers": "src/listeners/containers.rs",
    "entities": "src/listeners/entities.rs",
    "channel": "src/listeners/channel.rs",
    "world": "src/listeners/world.rs",
}
VALID_HOST_EMISSION = {"emitted", "pending"}
LEDGER_SCHEMA_VERSION = 1


def find_ledger(root: Path) -> Path | None:
    for candidate in (root / "PARITY_LEDGER.toml", root / "parity" / "PARITY_LEDGER.toml"):
        if candidate.is_file():
            return candidate
    return None


def extract_ledger_rows(data: dict) -> list[dict]:
    rows: list[dict] = []
    for value in data.values():
        if isinstance(value, list):
            for item in value:
                if isinstance(item, dict) and "status" in item:
                    rows.append(item)
    return rows


def is_family_ledger(data: dict) -> bool:
    families = data.get("family")
    return isinstance(families, list)


def declared_event_names(root: Path) -> set[str]:
    src_root = root / "src"
    names: set[str] = set()
    if not src_root.is_dir():
        return names
    for rs_file in sorted(src_root.rglob("*.rs")):
        for line in rs_file.read_text(encoding="utf-8").splitlines():
            match = EVENT_DECL_RE.match(line)
            if match:
                names.add(match.group(1))
    return names


def check_family_ledger(root: Path, ledger: Path, data: dict, strict: bool) -> list[str]:
    errors: list[str] = []
    rel = ledger.relative_to(root)
    meta = data.get("meta", {})
    families = data.get("family", [])

    if not isinstance(meta, dict):
        return [f"[parity] {rel}: [meta] must be a table"]
    if any(not isinstance(row, dict) for row in families):
        return [f"[parity] {rel}: every [[family]] entry must be a table"]

    if meta.get("schema_version") != LEDGER_SCHEMA_VERSION:
        message = (
            f"[parity] {rel}: [meta].schema_version is {meta.get('schema_version')!r}, "
            f"expected {LEDGER_SCHEMA_VERSION}"
        )
        if strict:
            errors.append(message)
        else:
            print(f"WARNING: {message}")

    declared = declared_event_names(root)
    seen: set[str] = set()
    emitted_families = 0
    event_total = 0

    for idx, row in enumerate(families):
        row_id = row.get("id")
        if not isinstance(row_id, str) or not row_id.strip():
            errors.append(f"[parity] {rel}: family #{idx} is missing a non-empty id")
            continue
        if row_id in seen:
            errors.append(f"[parity] {rel}: duplicate family id '{row_id}'")
        seen.add(row_id)

        status = str(row.get("host_emission", "")).strip().lower()
        if status not in VALID_HOST_EMISSION:
            errors.append(
                f"[parity] {rel}: family '{row_id}' has host_emission {status!r} "
                f"(expected 'emitted' or 'pending')"
            )
        if status == "emitted":
            emitted_families += 1

        note = row.get("note")
        if not isinstance(note, str) or not note.strip():
            errors.append(f"[parity] {rel}: family '{row_id}' has no note")

        events = row.get("events")
        if not isinstance(events, list) or not events:
            errors.append(f"[parity] {rel}: family '{row_id}' has no events")
            events = []
        elif any(not isinstance(event, str) or not event.strip() for event in events):
            errors.append(f"[parity] {rel}: family '{row_id}' has a non-string event name")
        else:
            if len(set(events)) != len(events):
                errors.append(f"[parity] {rel}: family '{row_id}' lists a duplicate event")
            for event in events:
                if event not in declared:
                    errors.append(
                        f"[parity] {rel}: family '{row_id}' lists event '{event}' "
                        f"that is not declared in src/events"
                    )
        event_total += len(events)

        emitted_events = row.get("emitted_events", [])
        if not isinstance(emitted_events, list) or any(
            not isinstance(event, str) for event in emitted_events
        ):
            errors.append(
                f"[parity] {rel}: family '{row_id}' has a malformed emitted_events list"
            )
            emitted_events = []
        for event in emitted_events:
            if event not in events:
                errors.append(
                    f"[parity] {rel}: family '{row_id}' emits '{event}' "
                    f"which is not in its events list"
                )
        if status == "emitted" and not emitted_events:
            errors.append(
                f"[parity] {rel}: family '{row_id}' is emitted but has no emitted_events"
            )
        if status == "pending" and emitted_events:
            errors.append(
                f"[parity] {rel}: family '{row_id}' is pending but lists emitted_events"
            )

        documented_count = row.get("event_count")
        if not isinstance(documented_count, int) or isinstance(documented_count, bool):
            if strict:
                errors.append(
                    f"[parity] {rel}: family '{row_id}' is missing an integer event_count"
                )
        elif documented_count != len(events):
            message = (
                f"[parity] {rel}: family '{row_id}' documents event_count = "
                f"{documented_count} but lists {len(events)} events"
            )
            if strict:
                errors.append(message)
            else:
                print(f"WARNING: {message}")

        if strict:
            expected_listener = REFERENCE_FAMILIES.get(row_id)
            if expected_listener is None:
                errors.append(
                    f"[parity] {rel}: family '{row_id}' is not in the reference set"
                )
            elif row.get("listener") != expected_listener:
                errors.append(
                    f"[parity] {rel}: family '{row_id}' listener is "
                    f"{row.get('listener')!r}, expected {expected_listener!r}"
                )

    if strict:
        for family_id in sorted(set(REFERENCE_FAMILIES) - seen):
            errors.append(
                f"[parity] {rel}: reference family '{family_id}' "
                f"({REFERENCE_FAMILIES[family_id]}) is absent from the ledger"
            )

        documented_families = meta.get("family_count")
        if documented_families != len(families):
            errors.append(
                f"[parity] {rel}: [meta].family_count = {documented_families!r} "
                f"but the ledger lists {len(families)} families"
            )

        documented_emitted = meta.get("emitted_count")
        if documented_emitted != emitted_families:
            errors.append(
                f"[parity] {rel}: [meta].emitted_count = {documented_emitted!r} "
                f"but {emitted_families} families are emitted"
            )

        documented_events = meta.get("event_total")
        if documented_events != event_total:
            errors.append(
                f"[parity] {rel}: [meta].event_total = {documented_events!r} "
                f"but the ledger lists {event_total} events"
            )

    print(
        f"[parity] {rel}: {len(families)} families "
        f"({emitted_families} emitted, {len(families) - emitted_families} pending), "
        f"{event_total} events"
    )
    return errors


def check_weight_ledger(root: Path, ledger: Path, data: dict) -> list[str]:
    errors: list[str] = []
    rows = extract_ledger_rows(data)
    total_weight = 0.0
    earned_weight = 0.0
    counts: dict[str, int] = {}

    for idx, row in enumerate(rows):
        status = str(row.get("status", "")).strip().lower()
        weight = float(row.get("weight", 1.0))
        counts[status] = counts.get(status, 0) + 1
        total_weight += weight
        earned_weight += weight * STATUS_WEIGHTS.get(status, 0.0)

        if status == "done":
            tests = row.get("tests")
            valid_tests = isinstance(tests, list) and any(
                isinstance(t, str) and t.strip() for t in tests
            )
            if not valid_tests:
                row_id = row.get("id") or row.get("name") or f"row#{idx}"
                errors.append(
                    f"[ledger] done row '{row_id}' in {ledger} has missing or empty tests"
                )

    pct = (earned_weight / total_weight * 100.0) if total_weight > 0 else 100.0
    summary = ", ".join(f"{k}={v}" for k, v in sorted(counts.items()))
    print(
        f"[ledger] {ledger.relative_to(root)}: {earned_weight:.1f}/{total_weight:.1f} "
        f"({pct:.1f}%) [{summary}]"
    )
    return errors


def check_ledger(root: Path, strict: bool) -> list[str]:
    ledger = find_ledger(root)
    if ledger is None:
        if strict:
            return [f"[parity] no PARITY_LEDGER.toml found under {root}"]
        print(f"[ledger] skipped (no PARITY_LEDGER.toml in {root})")
        return []

    with ledger.open("rb") as fh:
        data = tomllib.load(fh)

    if is_family_ledger(data):
        return check_family_ledger(root, ledger, data, strict=strict)
    return check_weight_ledger(root, ledger, data)


def resolve_module_file(src_root: Path, declaring_file: Path, mod_name: str) -> Path | None:
    if declaring_file.name in ("lib.rs", "main.rs", "mod.rs"):
        base_dir = declaring_file.parent
    else:
        base_dir = declaring_file.parent / declaring_file.stem

    candidates = [
        base_dir / f"{mod_name}.rs",
        base_dir / mod_name / "mod.rs",
        src_root / f"{mod_name}.rs",
        src_root / mod_name / "mod.rs",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    return None


def non_empty_line_count(path: Path) -> int:
    return sum(1 for line in path.read_text(encoding="utf-8").splitlines() if line.strip())


def check_pub_modules(root: Path) -> list[str]:
    errors: list[str] = []
    src_root = root / "src"
    if not src_root.is_dir():
        return errors

    checked: set[Path] = set()
    for rs_file in sorted(src_root.rglob("*.rs")):
        for line in rs_file.read_text(encoding="utf-8").splitlines():
            match = PUB_MOD_RE.match(line)
            if not match:
                continue
            mod_name = match.group(1)
            mod_file = resolve_module_file(src_root, rs_file, mod_name)
            if mod_file is None:
                errors.append(
                    f"[modules] {rs_file.relative_to(root)} declares 'pub mod {mod_name};' "
                    f"but no module file was found"
                )
                continue
            if mod_file in checked:
                continue
            checked.add(mod_file)
            count = non_empty_line_count(mod_file)
            if count < MIN_MODULE_NON_EMPTY_LINES:
                errors.append(
                    f"[modules] {mod_file.relative_to(root)} has {count} non-empty lines "
                    f"(minimum {MIN_MODULE_NON_EMPTY_LINES})"
                )

    print(f"[modules] checked {len(checked)} public module file(s)")
    return errors


def strip_line_comment(line: str) -> str:
    in_string = False
    escaped = False
    for idx, ch in enumerate(line):
        if escaped:
            escaped = False
            continue
        if ch == "\\" and in_string:
            escaped = True
            continue
        if ch == '"':
            in_string = not in_string
            continue
        if not in_string and ch == "/" and idx + 1 < len(line) and line[idx + 1] == "/":
            return line[:idx]
    return line


def check_unwrap_expect(root: Path, strict: bool) -> list[str]:
    errors: list[str] = []
    src_root = root / "src"
    if not src_root.is_dir():
        return errors

    for rs_file in sorted(src_root.rglob("*.rs")):
        in_cfg_test = False
        waiting_for_brace = False
        brace_depth = 0
        for line_no, raw_line in enumerate(
            rs_file.read_text(encoding="utf-8").splitlines(), start=1
        ):
            code = strip_line_comment(raw_line)
            if CFG_TEST_RE.search(code):
                in_cfg_test = True
                waiting_for_brace = True
                brace_depth = 0

            if in_cfg_test:
                opens = code.count("{")
                closes = code.count("}")
                if waiting_for_brace and opens > 0:
                    waiting_for_brace = False
                brace_depth += opens - closes
                if not waiting_for_brace and brace_depth <= 0:
                    in_cfg_test = False
                continue

            match = FORBIDDEN_CALL_RE.search(code)
            if match:
                errors.append(
                    f"[hygiene] {rs_file.relative_to(root)}:{line_no} uses .{match.group(1)}()"
                )

    lib_rs = src_root / "lib.rs"
    if lib_rs.is_file():
        lib_text = lib_rs.read_text(encoding="utf-8")
        if "deny(clippy::unwrap_used" not in lib_text:
            msg = f"[hygiene] {lib_rs.relative_to(root)} is missing deny(clippy::unwrap_used...)"
            if strict:
                errors.append(msg)
            else:
                print(f"WARNING: {msg}")

    return errors


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Universal strict parity and hygiene checker for Sunrise plugin crates."
    )
    parser.add_argument(
        "root",
        nargs="?",
        default=".",
        help="Path to the Sunrise plugin crate root (default: .)",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help=(
            "Fail if src/lib.rs is missing deny(clippy::unwrap_used...), if the parity "
            "ledger is missing a reference family, or if its documented counts drift"
        ),
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    root = Path(args.root).resolve()
    if not root.is_dir():
        print(f"ERROR: crate root does not exist: {root}", file=sys.stderr)
        return 1

    errors: list[str] = []
    errors.extend(check_ledger(root, strict=args.strict))
    errors.extend(check_pub_modules(root))
    errors.extend(check_unwrap_expect(root, strict=args.strict))

    if errors:
        for err in errors:
            print(f"FAIL: {err}", file=sys.stderr)
        return 1

    print(f"OK: parity and hygiene checks passed for {root}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
