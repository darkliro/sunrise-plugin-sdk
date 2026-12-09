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


def check_ledger(root: Path) -> list[str]:
    errors: list[str] = []
    ledger = find_ledger(root)
    if ledger is None:
        print(f"[ledger] skipped (no PARITY_LEDGER.toml in {root})")
        return errors

    with ledger.open("rb") as fh:
        data = tomllib.load(fh)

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
        help="Fail if src/lib.rs is missing deny(clippy::unwrap_used...)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    root = Path(args.root).resolve()
    if not root.is_dir():
        print(f"ERROR: crate root does not exist: {root}", file=sys.stderr)
        return 1

    errors: list[str] = []
    errors.extend(check_ledger(root))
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
