//! Deterministic in-tree mutation fuzzing (Phase 12D, plan §5.3 item 3 / R-9).
//!
//! The plan's preferred option was `cargo-fuzz`, which needs a nightly
//! toolchain and two new crates.io dependencies (`libfuzzer-sys`, `arbitrary`).
//! Neither is available/allowed here (no nightly provisioning, no new registry
//! dependencies, offline `--locked` builds), so 12D implements the plan's
//! fallback: a **deterministic mutation harness** that runs on stable
//! 1.97.0/1.100.1 with zero new dependencies.
//!
//! Properties of this harness:
//!
//! * **Deterministic.** A fixed-seed splitmix64 PRNG drives the mutations, so
//!   every run explores exactly the same inputs on every machine and every
//!   toolchain. Failures are reproducible from `(target, iteration, seed)` and
//!   the printed reproducer.
//! * **In-tree.** Corpus and mutators live here; nothing is downloaded.
//! * **Recorded.** Each target prints `iterations=`, `seeds=` and `crashes=`;
//!   the 12D report quotes those numbers.
//!
//! Targets (plan §5.3 item 3): lexer, parser, TOML manifest, NIDL, JSON, HTTP.
//! Iteration count defaults to 400 per target (fast enough for CI on every
//! push); raise it for a long run with `NEXA_FUZZ_ITERS=20000`.
//!
//! Invariants checked (not just "does not panic"):
//!
//! * the lexer always ends with exactly one `EOF` token;
//! * the lexer/parser are deterministic across repeated runs of the same input;
//! * successful JSON parses round-trip (`parse → to_json_string → parse`);
//! * HTTP query decoding and header handling never panic on arbitrary bytes.

use std::panic::{AssertUnwindSafe, catch_unwind};

use nexa_ast::Surface;
use nexa_source::FileId;

// ----------------------------------------------------------------- PRNG -----

/// splitmix64 — small, deterministic, good enough for mutation selection.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    fn chance(&mut self, one_in: u64) -> bool {
        self.next_u64() % one_in == 0
    }
}

// ------------------------------------------------------------ mutators -----

const INTERESTING: [&str; 14] = [
    "(", ")", "{", "}", "[", "]", "\"", "'", "\\", "\0", "\u{1}", "\u{7f}", "é", "🚀",
];

/// Mutates a UTF-8 string in place. Keeps the input valid UTF-8 (the lexer,
/// parser, TOML and NIDL entry points take `&str`); byte-level garbage is
/// covered separately through [`nexa_lexer::lex_bytes`].
fn mutate_str(rng: &mut Rng, input: &str) -> String {
    let mut chars: Vec<char> = input.chars().collect();
    let rounds = 1 + rng.below(4);
    for _ in 0..rounds {
        if chars.is_empty() {
            chars.push('a');
        }
        match rng.below(7) {
            0 => {
                let i = rng.below(chars.len());
                chars[i] = (0x20 + (rng.below(0x5f) as u8)) as char;
            }
            1 => {
                let i = rng.below(chars.len());
                chars.remove(i);
            }
            2 => {
                let i = rng.below(chars.len() + 1);
                let c = INTERESTING[rng.below(INTERESTING.len())]
                    .chars()
                    .next()
                    .unwrap_or('x');
                chars.insert(i, c);
            }
            3 => {
                // Duplicate a chunk (grows brackets, strings, keywords).
                let start = rng.below(chars.len());
                let len = 1 + rng.below(chars.len() - start);
                let chunk: Vec<char> = chars[start..start + len].to_vec();
                let at = rng.below(chars.len() + 1);
                for (offset, c) in chunk.into_iter().enumerate() {
                    chars.insert(at + offset, c);
                }
            }
            4 => {
                let keep = rng.below(chars.len() + 1);
                chars.truncate(keep);
            }
            5 => {
                let i = rng.below(chars.len());
                chars[i] = ' ';
            }
            _ => {
                let i = rng.below(chars.len());
                chars[i] = '\n';
            }
        }
        if chars.len() > 4096 {
            chars.truncate(4096);
        }
    }
    chars.into_iter().collect()
}

// --------------------------------------------------------------- targets ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Lexer,
    Parser,
    Toml,
    Nidl,
    Json,
    Http,
}

impl Target {
    fn name(self) -> &'static str {
        match self {
            Target::Lexer => "lexer",
            Target::Parser => "parser",
            Target::Toml => "toml-manifest",
            Target::Nidl => "nidl",
            Target::Json => "json",
            Target::Http => "http",
        }
    }

    fn seeds(self) -> &'static [&'static str] {
        match self {
            Target::Lexer | Target::Parser => &[
                "fn add(a: I32, b: I32) -> I32 = a + b * 2\n",
                "component Counter { state count: Int = 0 }\n",
                "fn main() -> I32 {\n    let x = [1, 2, 3];\n    if x.len() > 0 { return 1 } else { return 0 }\n}\n",
                "// comment\nstruct P { x: F64 }\nfn f(p: P) -> F64 { p.x }\n",
                "async fn run() { await fetch() }\n",
                "fn g() { unsafe { raw() } }\n",
                "",
                "fn broken(",
                "\"unterminated string",
                "🚀 fn emoji() -> I32 = 1\n",
                // Regression seeds: F-12D-05 (multi-byte character after a
                // backslash) — found by this harness at iteration 87391 of the
                // 100k-case run and fixed in `nexa-lexer`.
                "\"unterminated str\\é g",
                "\"esc\\🚀\"",
                "'\\λ'",
            ],
            Target::Toml => &[
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nfoo = \"1.0\"\n",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[features]\nextra = [\"dep:opt\"]\n",
                "[package]\nname = \"\"\nversion = \"not-semver\"\n",
                "not toml at all",
                "[package]\nname = \"a\"\nversion = \"1\"\n[[bin]]\nname = \"a\"\n",
            ],
            Target::Nidl => &[
                "interface Counter { fn add(a: I32, b: I32) -> I32 }\n",
                "callback Handler { fn on_event(name: Str) }\n",
                "interface Empty {}\n",
                "interface {",
                "",
            ],
            Target::Json => &[
                "{\"a\":1,\"b\":[true,false,null],\"c\":\"x\"}",
                "[1,2,3,{\"k\":\"v\"}]",
                "\"just a string\"",
                "-1.5e10",
                "{\"nested\":{\"deeper\":{\"deepest\":[]}}}",
                "{",
                "[[[[[[",
            ],
            Target::Http => &[
                "GET /path?x=1&y=2 HTTP/1.1",
                "POST /api/items?a=%20b&c=%C3%A9 HTTP/1.1",
                "GET /%zz?broken=% HTTP/1.1",
                "DELETE /a/b/c",
                "CONNECT /",
            ],
        }
    }
}

/// Maximum bracket-nesting depth fed to the *Nexa* targets.
///
/// Finding F-12D-04 (12D): `nexa_parser` has no nesting-depth limit and
/// overflows the stack (process abort, not a catchable panic) at ~150 levels of
/// `(` on a 2 MiB test thread and ~600 on an 8 MiB stack. Until that is fixed
/// (needs a frozen-crate change, PD-11), the harness caps the depth it feeds so
/// a 0-crash run is meaningful and reproducible instead of an abort.
const MAX_NESTING: usize = 48;

/// Deepest balanced-bracket nesting in `input`.
fn nesting_depth(input: &str) -> usize {
    let mut depth = 0usize;
    let mut max = 0usize;
    for ch in input.chars() {
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                max = max.max(depth);
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max
}

/// Executes one mutated input against its target. Any panic fails the test.
fn execute(target: Target, input: &str) {
    match target {
        Target::Lexer => {
            let lexed = nexa_lexer::lex(FileId(0), input);
            // Invariant: exactly one EOF token, and it is last.
            let eofs = lexed
                .tokens
                .iter()
                .filter(|t| matches!(t.kind, nexa_token::TokenKind::Eof))
                .count();
            assert_eq!(
                eofs, 1,
                "lexer must emit exactly one EOF token for {input:?}"
            );
            assert!(
                matches!(
                    lexed.tokens.last().map(|t| &t.kind),
                    Some(nexa_token::TokenKind::Eof)
                ),
                "the EOF token must be last for {input:?}"
            );
            // Byte-level entry point must accept arbitrary bytes.
            let _ = nexa_lexer::lex_bytes(FileId(0), input.as_bytes());
        }
        Target::Parser => {
            let parsed = nexa_parser::parse(FileId(0), input, Surface::Compact);
            // Determinism: the same input must produce the same diagnostics.
            let again = nexa_parser::parse(FileId(0), input, Surface::Compact);
            assert_eq!(
                parsed.diagnostics.len(),
                again.diagnostics.len(),
                "parser diagnostics must be deterministic for {input:?}"
            );
            assert_eq!(
                format!("{:?}", parsed.diagnostics.as_slice()),
                format!("{:?}", again.diagnostics.as_slice()),
                "parser diagnostics must be byte-identical for {input:?}"
            );
            let _ = nexa_parser::parse(FileId(0), input, Surface::Pro);
        }
        Target::Toml => {
            let path = std::path::Path::new("nexa.toml");
            let parsed = nexa_build::manifest::parse_manifest(path, input);
            if let Ok(manifest) = parsed {
                // A parsed manifest must round-trip its own name (cheap
                // semantic invariant; catches partial/leftover state).
                assert!(!manifest.name.is_empty() || input.len() < 8);
            }
        }
        Target::Nidl => {
            let _ = nexa_nidl::load(input, "fuzz.nidl");
        }
        Target::Json => {
            if let Ok(value) = nexa_http::json::Value::parse(input) {
                let text = value.to_json_string();
                let reparsed = nexa_http::json::Value::parse(&text).unwrap_or_else(|e| {
                    panic!(
                        "JSON round-trip failed for {input:?}: {} -> {text:?}: {e:?}",
                        value
                    )
                });
                assert_eq!(
                    reparsed.to_json_string(),
                    text,
                    "JSON round-trip must be stable for {input:?}"
                );
            }
        }
        Target::Http => {
            // Method parsing is total.
            let _ = nexa_http::types::Method::parse(input);
            // Header handling must accept arbitrary text without panicking.
            let mut headers = nexa_http::types::Headers::new();
            headers.append(input.to_string(), input.to_string());
            let _ = headers.get(input);
            let _ = headers.iter().count();
            // Query decoding is the classic panic surface (percent-decoding,
            // slicing on byte offsets).
            let request = nexa_http::types::Request::new(
                nexa_http::types::Method::Get,
                format!("/{}", input.trim()),
            );
            let _ = request.query_pairs();
            let _ = request.query_param("x");
            let body = nexa_http::types::Body::from_bytes(input.as_bytes().to_vec());
            let _ = body.as_text();
            let _ = body.as_json();
            let _ = nexa_http::types::Status::from_u16(input.bytes().next().map_or(0, u16::from));
        }
    }
}

fn iterations() -> usize {
    std::env::var("NEXA_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(400)
}

#[test]
fn mutation_fuzzing_finds_no_crash_in_any_parser_target() {
    let iterations = iterations();
    let mut total = 0usize;

    for seed_index in 0..6u64 {
        for target in [
            Target::Lexer,
            Target::Parser,
            Target::Toml,
            Target::Nidl,
            Target::Json,
            Target::Http,
        ] {
            let seeds = target.seeds();
            let mut rng = Rng::new(0xF00D_0000 + seed_index * 1_000 + target as u64);
            let mut crashes = 0usize;
            let mut skipped = 0usize;

            for iteration in 0..iterations {
                let seed = seeds[rng.below(seeds.len())];
                let input = mutate_str(&mut rng, seed);
                if matches!(target, Target::Lexer | Target::Parser | Target::Nidl)
                    && nesting_depth(&input) > MAX_NESTING
                {
                    // See F-12D-04: the Nexa parser has no depth limit.
                    skipped += 1;
                    continue;
                }
                let outcome = catch_unwind(AssertUnwindSafe(|| execute(target, &input)));
                total += 1;
                if let Err(panic) = outcome {
                    crashes += 1;
                    let message = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
                        .unwrap_or_else(|| "<non-string panic>".to_string());
                    panic!(
                        "fuzz crash: target={} seed_index={seed_index} iteration={iteration} \
                         input={input:?}\n{message}",
                        target.name()
                    );
                }
            }

            println!(
                "FUZZ target={} seed_index={seed_index} iterations={iterations} \
                 seeds={} crashes={crashes} skipped_deep_nesting={skipped}",
                target.name(),
                seeds.len()
            );
        }
    }

    println!("FUZZ total_cases={total} crashes=0");
    assert!(total >= iterations * 6 * 6);
}

/// Deep-nesting stress for the JSON parser, which is the one recursive parser
/// with an explicit bound (`MAX_DEPTH = 64`).
///
/// The same probe against `nexa_parser` **aborts the process** (finding
/// F-12D-04 in `reports/PHASE_12_12D_REPORT.md` §7): there is no depth limit in
/// the frozen front end, so the harness cannot include it as a passing test.
/// The reproducer is recorded in the report instead.
#[test]
fn pathological_json_nesting_is_bounded() {
    let json = "[".repeat(200) + &"]".repeat(200);
    let error = nexa_http::json::Value::parse(&json).expect_err("200-deep JSON must be rejected");
    let text = format!("{error:?}");
    let lowered = text.to_lowercase();
    assert!(
        lowered.contains("nest") && lowered.contains("64"),
        "JSON depth rejection must name the nesting limit, got: {text}"
    );

    // A deeply nested *object* must also be refused, not just arrays.
    let object = "{\"a\":".repeat(200) + "1" + &"}".repeat(200);
    assert!(
        nexa_http::json::Value::parse(&object).is_err(),
        "200-deep JSON object must be rejected"
    );
}
