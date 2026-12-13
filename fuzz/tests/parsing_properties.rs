//! `cargo test` entry point for the deterministic parsing property harness.
//!
//! Every run is seeded, so a failure reproduces with the printed seed. The
//! adversarial corpus always runs, which is what pins down empty, huge,
//! unicode, quoted, and NUL inputs.

#![deny(clippy::unwrap_used, clippy::expect_used)]

use sunrise_plugin_sdk_fuzz::{
    adversarial_inputs, argument_types, run_brigadier, run_command_lines, run_namespaced_keys,
};

const SEED: u64 = 0x5EED_0F5E_ED0F;

#[test]
fn adversarial_corpus_covers_the_required_shapes() {
    let corpus = adversarial_inputs();
    assert!(corpus.iter().any(String::is_empty), "missing empty input");
    assert!(
        corpus.iter().any(|input| input.len() >= 32 * 1024),
        "missing huge input",
    );
    assert!(
        corpus.iter().any(|input| !input.is_ascii()),
        "missing unicode input",
    );
    assert!(
        corpus.iter().any(|input| input.contains('"')),
        "missing double-quoted input",
    );
    assert!(
        corpus.iter().any(|input| input.contains('\'')),
        "missing single-quoted input",
    );
    assert!(
        corpus.iter().any(|input| input.contains('\0')),
        "missing NUL input",
    );
}

#[test]
fn all_argument_types_are_exercised() {
    assert_eq!(argument_types().len(), 14);
}

#[test]
fn brigadier_parse_arg_never_panics_on_malformed_input() {
    let coverage = run_brigadier(SEED, 384);
    println!(
        "brigadier: {} inputs, {} cursor checks",
        coverage.inputs, coverage.checks
    );
    assert!(coverage.inputs > 100, "adversarial corpus went missing");
    assert!(
        coverage.checks > 10_000,
        "expected broad cursor coverage, got {}",
        coverage.checks,
    );
}

#[test]
fn command_line_tokenizer_never_panics_on_malformed_input() {
    let coverage = run_command_lines(SEED, 384);
    println!(
        "command tokenizer: {} inputs, {} dispatch/tab-complete checks",
        coverage.inputs, coverage.checks
    );
    assert!(coverage.inputs > 100, "adversarial corpus went missing");
}

#[test]
fn namespaced_key_parse_never_panics_on_malformed_input() {
    let coverage = run_namespaced_keys(SEED, 384);
    println!(
        "namespaced key: {} inputs, {} parse checks",
        coverage.inputs, coverage.checks
    );
    assert!(coverage.inputs > 100, "adversarial corpus went missing");
}
