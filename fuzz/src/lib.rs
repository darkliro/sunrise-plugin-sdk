//! Deterministic, dependency-free property harness for the SDK's parsing surfaces.
//!
//! Three surfaces are exercised:
//!
//! * [`sunrise_plugin_sdk::brigadier::parse_arg`] for every [`ArgumentType`] and a
//!   cursor at every interesting byte offset (including offsets that split a
//!   multi-byte character),
//! * the command-line tokenizer, through [`CommandDispatcher::dispatch`] and
//!   [`CommandDispatcher::tab_complete`],
//! * [`NamespacedKey::parse`] and [`NamespacedKey::new`].
//!
//! The contract under test is "never panic and never return a cursor outside the
//! input". Successful parses get their invariants checked as well. A seeded
//! SplitMix64 PRNG generates inputs, so failures reproduce exactly; see
//! `tests/parsing_properties.rs`.
//!
//! The same checks drive the libFuzzer targets in `fuzz_targets/`; see
//! `fuzz/README.md` for running real fuzzing on nightly.

#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::OnceLock;

use sunrise_plugin_sdk::actor::{CommandActor, VecMessageSink};
use sunrise_plugin_sdk::brigadier::{ArgumentType, parse_arg};
use sunrise_plugin_sdk::command::{ArgSpec, CommandDispatcher, CommandSpec};
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::pdc::NamespacedKey;
use sunrise_plugin_sdk::plugin::CommandResult;

/// Number of inputs and individual property checks a run performed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub inputs: usize,
    pub checks: usize,
}

/// Deterministic SplitMix64 generator. Avoids external dependencies on purpose.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, upper: usize) -> usize {
        if upper == 0 {
            return 0;
        }
        (self.next_u64() % upper as u64) as usize
    }
}

const ALPHABET: &[char] = &[
    'a', 'b', 'c', 'z', 'A', 'Z', '0', '9', '_', '-', '.', ':', '/', '@', '[', ']', '=', ',', '"',
    '\'', '\\', '#', '!', '?', '+', '*', '%', ' ', '\n', '\t', '\r', '\0', 'é', '日', '🦀',
    '\u{0301}',
];

/// Inputs chosen to hit every parser branch: empty, whitespace, quotes, escapes,
/// selectors, keys, numbers, colors, unicode, NUL, and oversized strings.
#[must_use]
pub fn adversarial_inputs() -> Vec<String> {
    let mut corpus = vec![
        String::new(),
        " ".to_owned(),
        "\t\n\r ".to_owned(),
        "\0".to_owned(),
        "\0\0\0".to_owned(),
        "\"".to_owned(),
        "'".to_owned(),
        "\\".to_owned(),
        "\"\"".to_owned(),
        "''".to_owned(),
        "\"unterminated".to_owned(),
        "'unterminated".to_owned(),
        "\"a\\\"b\"".to_owned(),
        "\"a\\\\b\"".to_owned(),
        "\\\\\\".to_owned(),
        "@".to_owned(),
        "@p".to_owned(),
        "@p[".to_owned(),
        "@p[]".to_owned(),
        "@p[x=y]".to_owned(),
        "@p[x=y".to_owned(),
        "@p[x=y],".to_owned(),
        "@p[a=b,c=d] trailing".to_owned(),
        "@😀".to_owned(),
        "@p😀".to_owned(),
        "é".to_owned(),
        "日本語".to_owned(),
        "🦀🦀🦀".to_owned(),
        "e\u{0301}".to_owned(),
        "#".to_owned(),
        "#fff".to_owned(),
        "##ffffff".to_owned(),
        "#gggggg".to_owned(),
        "-".to_owned(),
        "--".to_owned(),
        "..".to_owned(),
        "1e999".to_owned(),
        "NaN".to_owned(),
        "inf".to_owned(),
        "-0".to_owned(),
        "t".to_owned(),
        "s".to_owned(),
        "d".to_owned(),
        "repeated".to_owned(),
        ":".to_owned(),
        "a:".to_owned(),
        ":b".to_owned(),
        "a:b".to_owned(),
        "a:b:c".to_owned(),
        "A:B".to_owned(),
        "a/b".to_owned(),
        "a b".to_owned(),
        "/pay".to_owned(),
        "//".to_owned(),
        "/pay 5".to_owned(),
        "pay \"quoted arg\"".to_owned(),
        "pay 'unterminated".to_owned(),
        "pay \\".to_owned(),
        "pay \"\\\"\"".to_owned(),
        "tp @e[type=pig".to_owned(),
        "msg Bob hello world".to_owned(),
        "  /  pay  5  ".to_owned(),
    ];

    // Oversized single tokens and repeated structural prefixes.
    corpus.push("x".repeat(64 * 1024));
    corpus.push(" ".repeat(64 * 1024));
    corpus.push("\"".repeat(64 * 1024));
    corpus.push("\\".repeat(64 * 1024));
    corpus.push("@p[".repeat(8 * 1024));
    corpus.push(":".repeat(64 * 1024));
    corpus.push("🦀".repeat(16 * 1024));

    corpus
}

/// `count` seeded inputs built from a deliberately hostile character alphabet.
#[must_use]
pub fn generated_inputs(seed: u64, count: usize, max_len: usize) -> Vec<String> {
    let mut rng = Rng::new(seed);
    let mut inputs = Vec::with_capacity(count);
    for _ in 0..count {
        let len = rng.below(max_len.saturating_add(1));
        let mut input = String::new();
        for _ in 0..len {
            // Every so often emit an arbitrary Unicode scalar for wider coverage.
            if rng.below(8) == 0
                && let Some(ch) = char::from_u32(rng.below(0x11_0000) as u32)
            {
                input.push(ch);
                continue;
            }
            input.push(ALPHABET[rng.below(ALPHABET.len())]);
        }
        inputs.push(input);
    }
    inputs
}

/// Every [`ArgumentType`] variant with the widest finite range where relevant.
#[must_use]
pub fn argument_types() -> Vec<ArgumentType> {
    vec![
        ArgumentType::Bool,
        ArgumentType::Integer {
            min: i32::MIN,
            max: i32::MAX,
        },
        ArgumentType::Float {
            min: f32::MIN,
            max: f32::MAX,
        },
        ArgumentType::Double {
            min: f64::MIN,
            max: f64::MAX,
        },
        ArgumentType::Word,
        ArgumentType::QuotedString,
        ArgumentType::GreedyString,
        ArgumentType::EntitySelector,
        ArgumentType::BlockPosition,
        ArgumentType::Angle,
        ArgumentType::GameMode,
        ArgumentType::NamespacedKey,
        ArgumentType::TimeTicks,
        ArgumentType::Color,
    ]
}

fn cursor_samples(input: &str) -> Vec<usize> {
    let len = input.len();
    let mut cursors = vec![0, len, len.saturating_add(1)];
    if len > 0 {
        cursors.push(len - 1);
    }

    const WINDOW: usize = 32;
    if len <= WINDOW * 4 {
        cursors.extend((0..=len).filter(|&cursor| input.is_char_boundary(cursor)));
    } else {
        cursors.extend((0..=WINDOW).filter(|&cursor| input.is_char_boundary(cursor)));
        cursors.extend((len - WINDOW..=len).filter(|&cursor| input.is_char_boundary(cursor)));
        let midpoint = len / 2;
        if let Some(cursor) = (midpoint..=len).find(|&cursor| input.is_char_boundary(cursor)) {
            cursors.push(cursor);
        }
    }

    // A cursor landing inside a multi-byte character must be rejected, not index-panic.
    if let Some((index, _)) = input.char_indices().find(|(_, ch)| ch.len_utf8() > 1) {
        cursors.push(index + 1);
    }

    cursors.sort_unstable();
    cursors.dedup();
    cursors
}

/// Drives `parse_arg` across sampled cursors and checks the returned cursor.
///
/// Returns the number of cursor positions exercised.
pub fn check_parse_arg(input: &str, arg_type: &ArgumentType) -> usize {
    let cursors = cursor_samples(input);
    for &cursor in &cursors {
        if let Ok((_arg, end)) = parse_arg(arg_type, input, cursor) {
            assert!(
                end <= input.len(),
                "parse_arg({arg_type:?}) returned end {end} past input length {} for cursor {cursor} on {input:?}",
                input.len(),
            );
            assert!(
                input.is_char_boundary(end),
                "parse_arg({arg_type:?}) returned end {end}, which is not a char boundary, for cursor {cursor} on {input:?}",
            );
        }
    }
    cursors.len()
}

fn build_dispatcher() -> Result<CommandDispatcher, String> {
    let mut host = LiveServerHost::new();
    {
        let mut ctx = host.plugin_context("fuzz");
        ctx.register_command(
            CommandSpec::new("pay").usage("/pay <amount>").arg(
                ArgSpec::required("amount").with_type(ArgumentType::Integer { min: 1, max: 64 }),
            ),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        )
        .map_err(|err| err.to_string())?;
        ctx.register_command(
            CommandSpec::new("msg")
                .arg(ArgSpec::required("target").with_type(ArgumentType::Word))
                .arg(ArgSpec::required("text").with_type(ArgumentType::GreedyString)),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        )
        .map_err(|err| err.to_string())?;
        ctx.register_command(
            CommandSpec::new("tp")
                .arg(ArgSpec::required("target").with_type(ArgumentType::EntitySelector))
                .arg(ArgSpec::required("pos").with_type(ArgumentType::BlockPosition)),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(std::mem::take(host.commands_mut()))
}

fn dispatcher() -> Result<&'static CommandDispatcher, String> {
    static DISPATCHER: OnceLock<Result<CommandDispatcher, String>> = OnceLock::new();
    match DISPATCHER.get_or_init(build_dispatcher) {
        Ok(dispatcher) => Ok(dispatcher),
        Err(err) => Err(err.clone()),
    }
}

/// Feeds one raw command line through the tokenizer via dispatch and tab completion.
pub fn check_command_line(line: &str) -> Result<(), String> {
    let dispatcher = dispatcher()?;
    let actor = CommandActor::console();
    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let _ = dispatcher.dispatch(&actor, &mut server, line, &mut sink);
    let _ = dispatcher.tab_complete(&actor, &server, line);
    Ok(())
}

/// Parses a key and checks success invariants, including `Display` round-tripping.
pub fn check_namespaced_key(raw: &str) {
    if let Ok(key) = NamespacedKey::parse(raw) {
        assert!(!key.namespace().is_empty(), "empty namespace for {raw:?}");
        assert!(!key.key().is_empty(), "empty key for {raw:?}");
        assert!(
            key.namespace().bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            }),
            "invalid namespace bytes in {key:?} parsed from {raw:?}",
        );
        assert!(
            key.key().bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'/' | b'.' | b'_' | b'-')
            }),
            "invalid key bytes in {key:?} parsed from {raw:?}",
        );
        let rendered = key.to_string();
        assert_eq!(
            rendered,
            format!("{}:{}", key.namespace(), key.key()),
            "display mismatch for {raw:?}",
        );
        assert_eq!(
            NamespacedKey::parse(&rendered),
            Ok(key),
            "key did not round-trip through display for {raw:?}",
        );
    }
    // Direct construction with hostile parts must also stay panic-free.
    let _ = NamespacedKey::new(raw, raw);
}

/// Runs the brigadier surface over the adversarial corpus plus generated inputs.
#[must_use]
pub fn run_brigadier(seed: u64, generated: usize) -> Coverage {
    let types = argument_types();
    let mut coverage = Coverage {
        inputs: 0,
        checks: 0,
    };
    for input in adversarial_inputs()
        .into_iter()
        .chain(generated_inputs(seed, generated, 48))
    {
        coverage.inputs += 1;
        for arg_type in &types {
            coverage.checks += check_parse_arg(&input, arg_type);
        }
    }
    coverage
}

/// Runs the command-line tokenizer surface over the adversarial plus generated lines.
#[must_use]
pub fn run_command_lines(seed: u64, generated: usize) -> Coverage {
    let mut coverage = Coverage {
        inputs: 0,
        checks: 0,
    };
    for line in adversarial_inputs()
        .into_iter()
        .chain(generated_inputs(seed, generated, 64))
    {
        coverage.inputs += 1;
        coverage.checks += 1;
        if let Err(err) = check_command_line(&line) {
            panic!("command line harness setup failed: {err}");
        }
    }
    coverage
}

/// Runs the `NamespacedKey` surface over the adversarial plus generated keys.
#[must_use]
pub fn run_namespaced_keys(seed: u64, generated: usize) -> Coverage {
    let mut coverage = Coverage {
        inputs: 0,
        checks: 0,
    };
    for raw in adversarial_inputs()
        .into_iter()
        .chain(generated_inputs(seed, generated, 64))
    {
        coverage.inputs += 1;
        coverage.checks += 1;
        check_namespaced_key(&raw);
    }
    coverage
}
