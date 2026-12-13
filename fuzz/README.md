# Parsing fuzz harness

Time-boxed fuzzing for the SDK's untrusted-input surfaces:

| Surface | Entry point | Fuzz target |
| --- | --- | --- |
| Brigadier arguments | `brigadier::parse_arg` (all 14 `ArgumentType`s) | `brigadier_parse_arg` |
| Command line tokenizer | `CommandDispatcher::dispatch` / `::tab_complete` | `command_line_tokenizer` |
| Namespaced keys | `NamespacedKey::parse` / `::new` | `namespaced_key` |

The contract is simple: **malformed input never panics**, and a successful
`parse_arg` never reports a cursor past the end of the input or inside a
multi-byte character. Successful keys must also round-trip through `Display`.

## Deterministic harness (stable, CI-friendly)

`src/lib.rs` contains a dependency-free, seeded SplitMix64 generator plus an
adversarial corpus covering empty input, huge tokens (64 KiB), unicode,
quotes/escapes, NUL, selectors, colors, times, and ragged cursors (including
offsets that split a UTF-8 character). `tests/parsing_properties.rs` runs it
under plain `cargo test`, so no nightly toolchain or `cargo-fuzz` install is
required.

```sh
cargo test --manifest-path fuzz/Cargo.toml
cargo fmt --manifest-path fuzz/Cargo.toml --check
cargo clippy --manifest-path fuzz/Cargo.toml --all-targets -- -D warnings
```

The seed is fixed (`0x5EED_0F5E_ED0F`), so any failure reproduces exactly.
Bump the number of generated inputs by passing a larger count to
`run_brigadier`, `run_command_lines`, or `run_namespaced_keys`.

The optional GitHub Actions workflow (`.github/workflows/fuzz.yml`) runs only on
manual dispatch and a weekly schedule; it never gates pull requests.

## Real libFuzzer runs

The `fuzz_targets/` binaries are real `libFuzzer` targets and are feature-gated
so the deterministic harness above never links `libfuzzer-sys`. They need a
nightly toolchain and a sanitizer-capable C++ toolchain:

```sh
rustup toolchain install nightly --component rust-src
cargo install cargo-fuzz

# From the repository root; cargo-fuzz discovers fuzz/Cargo.toml.
cargo +nightly fuzz run brigadier_parse_arg --features libfuzzer
cargo +nightly fuzz run command_line_tokenizer --features libfuzzer
cargo +nightly fuzz run namespaced_key --features libfuzzer
```

Time-box each run, for example:

```sh
cargo +nightly fuzz run brigadier_parse_arg --features libfuzzer -- -max_total_time=300 -rss_limit_mb=2048
```

Crashes land in `fuzz/artifacts/<target>/`; reproduce the deterministic
property with the same bytes through `cargo test` or `cargo fuzz tmin` first.
Corpora live in `fuzz/corpus/<target>/` (both directories are git-ignored).
