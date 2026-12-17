# PHASE 09 — Part 1 Report: UI Language Specification

**Date:** 2026-12-17
**Branch:** `arena/a27d1867-nexa` (branched from `main` @ `2bf8a05e6f71ee10ff4a3d6a27aba491210a3ffc`)
**Deliverables:** `docs/ui/UI_LANGUAGE.md` (specification, 1 862 lines), this report.
**Nature of work:** design/specification only. No parser, AST, lexer, type-checker, runtime or test code was written or modified. Nothing described in the specification is implemented.

---

## 1. Executive Summary

This session produced the formal UI language specification for Nexa (`docs/ui/UI_LANGUAGE.md`, "UI-2027 draft 0.1") in four incremental commits, followed by this report. The specification covers all twelve mandated sections: scope; Compact and Pro component declarations with normative EBNF; composition, conditionals and lists; state/binding/reactivity; events; lifecycle; the compilation story onto the existing semantic model; 13 valid and 27 invalid examples; and 17 open questions, each with the reason it is open and what resolves it.

The central design decision is that **a component is an ordinary function** in the semantic model — `fn Name(__ctx: borrow ui::Context, props…) -> ui::Node` — and that every UI construct (elements with named properties, children blocks, `state`, hooks, keyed `for`, view `if`/`match`) is **defined by its desugaring** into existing HIR constructs plus calls into a `ui` library module. UI syntax exists only in the AST and the semantic checker; HIR, MIR and codegen receive nothing new. Compact and Pro share one AST and must produce byte-identical canonical HIR, exactly as Core does. No new reserved keywords are introduced (`component`, `state`, `view`, `on`, `key` are contextual, like `borrow`).

Three genuine tensions between the UI architecture sketches and the Core type system were found and resolved **without** editing any Core specification file (details in §8); the most important — Core allows no capturing closure to be passed to a function — is resolved by a narrowly scoped, builtin-only "callable-accepting parameter" class and recorded as an open Core question rather than a silent redesign.

Session status: **PASSED_WITH_DOCUMENTED_LIMITATIONS** (§2). The limitation is that five of the twelve sections are honestly marked PARTIAL because parts of them depend on decisions owned by later sub-phases (9B state model, 9C layout, 9G platform) or on Core-level decisions (async handlers, callable parameters, diagnostic code allocation), all of which are enumerated as OPEN items rather than invented.

---

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

- All mandated deliverables exist and are committed (five commits, §9).
- Section 0 toolchain gate passed (§4): build and the full test suite succeeded on the untouched repository.
- All required inputs were located and read (§5); none were missing.
- Limitations (documented, not hidden):
  1. Sections 4, 6, 7, 8 and 9 of the specification are marked **PARTIAL**: the decided parts are complete and normative, but each contains items that are Provisional (owned by 9B/9C/9E/9G) or OPEN (17 numbered questions, specification §12).
  2. The valid examples are written against the *specified* standard library (`STANDARD_LIBRARY_SPEC.md`), not against the subset currently registered in `nexa-sema/src/builtins.rs` (which lacks e.g. `Vec::remove`, `Vec::iter`, `Vec::iter_mut`). They cannot be compiled today in any case, because no UI front end exists; this is noted so that 9A does not mistake a missing library method for a specification error.
  3. Examples were desk-checked against the Core grammar and ownership rules by reading; they were not parsed by any tool (none exists for this syntax).

---

## 3. Repository Baseline

| Item | Value |
|---|---|
| Starting commit | `2bf8a05e6f71ee10ff4a3d6a27aba491210a3ffc` ("Merge pull request #9 from mkl745/arena/d26a58c1-nexa") |
| Branch | `arena/a27d1867-nexa` (working branch; `main` not touched) |
| Initial tree status | clean (`git status` reported no modified, staged or untracked files) |
| `docs/ui/` | did not exist at session start |
| `reports/PHASE_09_PART1_REPORT.md` | did not exist at session start |
| `rust-toolchain.toml` | pins `1.100.1`; the sandbox provided `1.97.0` via PATH override; `--offline` builds succeed with the vendored dependencies |

---

## 4. Toolchain Provisioning (Section 0)

The repository instructions require the Rust toolchain to be provisioned at the start of every session and forbid the package's built-in installer (it fails with `Missing arena_rust_toolchain_data4`). The manual extraction route was used.

**Versions obtained**

| Tool | Version |
|---|---|
| `rustc` | `1.97.0 (2d8144b78 2026-07-07)` |
| `cargo` | `1.97.0 (c980f4866 2026-06-30)` |
| `rustfmt` | `1.9.0-stable` |
| `clippy` | `0.1.97` |

**Method:** download the `arena-rust-toolchain` 1.97.0 wheels from PyPI with pip, unpack them with Python's `zipfile`, concatenate the three zstd-compressed tar parts, decompress with the `zstandard` Python package, and put the extracted `prefix/bin` on `PATH`.

**Exact commands and results**

```text
$ python3 -m pip download -d /tmp/rust-dl "arena-rust-toolchain[all]==1.97.0"
  → 4 wheels downloaded: arena_rust_toolchain_data1 (99.4 MB), _data2 (99.1 MB), _data3 (97.6 MB), arena_rust_toolchain (3.8 kB)

$ python3 -m zipfile -e /tmp/rust-dl/<each wheel> /tmp/rust-wheels/<name>
$ python3 -m pip install --target /tmp/pyzstd zstandard
$ cat <data1 part> <data2 part> <data3 part> > /tmp/combined.tar.zst
$ PYTHONPATH=/tmp/pyzstd python3 -c '<zstandard stream-decompress /tmp/combined.tar.zst and tar-extract into /tmp/arena-rust-installed>'
  → "extracted"

$ export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH; export CARGO_HOME=/tmp/cargo-home
$ rustc --version        → rustc 1.97.0 (2d8144b78 2026-07-07)
$ cargo --version        → cargo 1.97.0 (c980f4866 2026-06-30)

$ cargo build --offline -p nexa
  → Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.85s   (exit 0)

$ cargo test --workspace --lib --tests   (output saved to /tmp/test-output.txt)
  → Finished `test` profile target(s) in 24.48s
  → 52 test binaries; totals: 468 passed, 0 failed, 0 ignored                 (exit 0)
```

The toolchain was re-verified at the end of the session (`rustc 1.97.0`, `cargo 1.97.0` still on PATH; the saved test log still totals 468 passed / 0 failed / 0 ignored across 52 `test result` lines). No source file was changed, so no re-build was needed.

**Not available in the sandbox (as stated by the user, not retested):** rustup, `cargo install`, `cargo doc`, rust-analyzer, miri, crates.io network access, javac, Android NDK, wasm-tools. `/tmp` is not persisted between chats; the next session must repeat this procedure.

---

## 5. Inputs Read

All inputs named by the Phase 09 brief were present. Nothing was missing.

| Input | Read | Used for |
|---|---|---|
| `docs/NEXA_MASTER_PROMPTS.md` — §3 status vocabulary (l.140–158), §25 UI platform (l.626–637), §26 preview (l.639–672), Phase 09 brief (l.1989–2108) | yes | mandated sections, status vocabulary, non-goals |
| `docs/specification/LANGUAGE_SPEC.md` (102 l.) | yes, full | reserved keywords, statement rule, closure/ownership rules, gap list (§1), "UI examples must be rewritten using ordinary function calls" |
| `docs/specification/GRAMMAR_COMPACT.ebnf`, `GRAMMAR_PRO.ebnf` | yes, full | shared productions reused by the UI EBNF; Pro `let` type requirement; `reference_type` |
| `docs/specification/TYPE_SYSTEM.md` | yes, full | coercion list (§7: capturing closures cannot coerce to `fn`), function/closure types, `Option<borrow T>` |
| `docs/specification/COMPACT_PRO_EQUIVALENCE.md` | yes, full | equivalence contract, `nexa fmt --surface` rules, `| |` spelling |
| `docs/specification/MEMORY_MODEL.md` (l.1–45), `ERROR_SEMANTICS.md` (l.1–120), `CONFORMANCE_TESTS.md` (l.1–30), `MVP_DEFINITIONS.md` (MVP 4, l.99–120), `ROADMAP.md` (l.36–78) | yes | RAII/reverse drop, panic=abort, diagnostics style, MVP 4 scope |
| `docs/specification/STANDARD_LIBRARY_SPEC.md`, `CONCURRENCY_MODEL.md`, `MODULE_SYSTEM.md`, `docs/tooling/PROJECT_MANIFEST.md` | grepped for UI-thread, profile, `Vec`/`String` API and iterator facts | example library surface; `platform` dispatcher; `profile`/E0801 |
| `docs/architecture/UI_ARCHITECTURE.md` (121 l.), `PREVIEW_ARCHITECTURE.md` (§1–4) | yes | component model, `State<T>`/`Derived<T>`, batching to frame, keys, Layout IR, Android host |
| `docs/decisions/ADR-0001` … `ADR-0019` + README | yes | ADR-0002, 0004 v2, 0005, 0008, 0011, 0014, 0016, 0019 directly cited |
| `docs/compiler/AST_SPEC.md`, `FRONTEND_DESIGN.md`, `IR_SPEC.md` (l.1–82), `LOWERING.md` (l.1–72), `TYPE_CHECKER.md` (l.53–130); `SEMANTIC_ANALYSIS.md` (headers) | yes | AST invariants, surface-aware parser, HIR kinds, desugaring precedent (`?`), bidirectional checking |
| `compiler/nexa-ast/src/lib.rs` (l.40–240, 560–740), `nexa-parser/src/lib.rs` (let/closure Pro rules, deref), `nexa-sema/src/{builtins,check,types,diag_codes}.rs` (method tables, closure/fn unification, `Ty`, code registry), `nexa-hir/src/{ir,lower}.rs` (`HirCallKind`, capture collection) | yes (targeted) | verifying that the proposed lowering uses only existing IR; builtin registration pattern; existing diagnostic codes |
| `examples/language/{valid_core,ownership,equivalence,async_examples,errors}.nx`, `invalid_examples.md`, `examples/native/06_closures_and_fnptr.nx` | yes | example style; `*value += 1` for `mut` params; invalid-table format |
| `reports/PHASE_01` (grep) … `PHASE_08_REPORT.md` (§1, §2, §9–14) | yes | prior decisions, Exp 9A BLOCKED status, "never claim Android verification" |
| `experiments/exp_9a_android/run_exp_9a.sh` | listed, not run | confirms Android verification is not claimable |

Missing inputs: **none**.

---

## 6. Spec Coverage

| § | Section | Status | Notes |
|---|---|---|---|
| 1 | Scope and non-goals | **COMPLETE** | In scope: declarative components, view grammar, members, library *shapes*, observable semantics, lowering, diagnostics. Deferred with owner: runtime (9B), layout (9C), rendering (9D), a11y/theming (9E), navigation/animation (9F), platform/Android (9G), preview (10). Six design principles P1–P6. Conformance-level registration left to 9A (OQ-UI-11). |
| 2 | Compact form | **COMPLETE** | Anatomy; normative EBNF (`component_decl`, members, `view_block`, `element`, `view_if/for/match/embed`) with six disambiguation rules; signature/props/children/state/handlers/binding/hooks/view rules; 3 complete examples (C-A short form, C-B children+state+handler+if, C-C keyed list + two-way + empty state). |
| 3 | Pro form | **COMPLETE** | Difference table (exactly the Core Pro differences applied to the new productions); normative Pro EBNF; 3 Pro examples (P-A, P-B, P-C with hooks and `match`); 2 side-by-side pairs (Counter, Card); equivalence contract and `nexa fmt --surface` rules. |
| 4 | Composition and reuse | **PARTIAL** | Decided: element resolution, written-order evaluation into temporaries then declaration-order positional call, modes, rules H (handler wrapping) and O (optional elaboration), children as `take children: Vec<ui::Node>`, generics with bounds, instance identity = (parent, slot, key), key conversion via `From<K> for ui::Key`, duplicate-key panic, lint W1001. Provisional: primitive table (10 primitives) and `ui` type shapes (owned by 9C/9D). OPEN: render-props (OQ-UI-8), generic key types (OQ-UI-14). |
| 5 | Conditional rendering and lists | **COMPLETE** | `if`/`else`, `match` (Core exhaustiveness), `for … key …`, no `break`/`continue` (E1031), empty lists produce zero nodes (explicit `if` idiom), view forms only as entries (not in property expressions); worked `TodoList` example. |
| 6 | State, binding, reactivity | **PARTIAL** | Decided: slot model; `State<T>` API (`get/get_clone/with/set/update/replace`), `Copy` `!Send` handles; writes apply immediately, re-render coalesced to next frame; no equality short-cut; one-way/two-way/callback binding; derived `let` recomputed per render; re-render trigger table; render purity enforced dynamically; errors are values in state. OPEN: memoised `Derived<T>` (OQ-UI-3), static after-unmount detection (OQ-UI-4), error boundaries (OQ-UI-6). |
| 7 | Event handling | **PARTIAL** | Decided: handlers are `Handler<E>` properties; inline/named/forwarded spellings; MVP payloads `ClickEvent {}`, `InputEvent { value }`, `SubmitEvent {}`, `FocusEvent { focused }`; `Handler<E>` shape (owned, `Clone`, repeatable; E1035 for consuming captures); return type `()`; no bubbling; dispatch on UI thread against the last committed render. OPEN: async handlers (OQ-UI-7, Planned shape sketched). Provisional: event set (9C/9E). |
| 8 | Lifecycle | **PARTIAL** | Decided: phase diagram; `on mount` after first commit of the subtree (children before parents), `on update` after each later commit, `on unmount` parents-first then slots dropped in reverse order; capability table (may/may not); cleanup via RAII guards stored in state; hook-write loop detection (panic after N frames). OPEN: update payload (OQ-UI-12), cleanup closures (OQ-UI-13). Provisional: `ui::Timer` API (9B). |
| 9 | Compilation to the shared semantic model | **PARTIAL** | Decided: components are functions (alternatives table and rationale); pipeline placement per crate (lexer/token unchanged; AST + parser + sema + HIR-lowering + format change; HIR/MIR/codegen receive no new kinds); full desugaring (item, element, entries, root, rules H/O, children) with a worked lowering of the Counter pair; AST node set; builtin-only callable parameter classes (`once`/`sync`/`escaping`/`root`); semantic check table by pass with codes; convergence/equivalence test plan; preview interaction. OPEN: diagnostic code block (OQ-UI-10), callable generalisation (OQ-UI-15), closure erasure in Backend 0 (OQ-UI-16), Pro named capturing handlers (OQ-UI-17), nameable context (OQ-UI-5). Provisional: application entry `ui::run` (9B/9G). |
| 10 | Valid examples | **COMPLETE** | 13 components: 6 Compact (Toggle, Notes, TodoList, Chooser\<T\>, Accordion, Modal), 4 Pro (Toggle, Status, LoginForm, Gallery), 3 side-by-side pairs (Counter, Card, Pager). Each has name, props, child elements, state, ≥1 handler, ≥1 conditional or list; coverage matrix included. |
| 11 | Invalid examples | **COMPLETE** | 27 cases; 14 in the five mandated categories (missing required property, type mismatch ×2, invalid state update ×3, invalid handler ×4, malformed children ×4) plus 13 more (unknown/duplicate property, `mut` prop, non-component head, call of a component, `break` in view loop, duplicate hook/missing view, view in state, `?` in view, bad key, Pro shorthand, W1001, E0801). Proposed code block summarised. |
| 12 | Open questions | **COMPLETE** | 17 items (OQ-UI-1 … OQ-UI-17), each with question / why open / resolver; 9A.1-blocking items flagged (OQ-UI-10, OQ-UI-11; OQ-UI-16 blocks codegen only). |

---

## 7. Open Questions

Full text in specification §12. Summary with the resolver and urgency:

| ID | Topic | Blocks | Resolver |
|---|---|---|---|
| OQ-UI-1 | reserve `component`/`view` globally vs contextual | nothing | ADR after 9A parser experience |
| OQ-UI-2 | default property values | nothing (`Option<T>` suffices) | Core ADR on default arguments |
| OQ-UI-3 | memoised `Derived<T>` syntax or library-only | nothing | 9B profiling |
| OQ-UI-4 | compile-time "handle after unmount" | nothing (runtime panic specified) | 9B |
| OQ-UI-5 | nameable `ui::Context` | async work | 9B/9G Context API |
| OQ-UI-6 | error boundaries | nothing (errors-as-values specified) | MVP 4 product decision |
| OQ-UI-7 | **async handlers / async loading** | real applications | 9B state model + 9G dispatcher + Phase 8 async roadmap |
| OQ-UI-8 | render-props / item templates | nothing | OQ-UI-9 + OQ-UI-15 |
| OQ-UI-9 | `view` expression outside components | nothing | revisit after 9A fixtures |
| OQ-UI-10 | **diagnostic code block** (E1010–E1099, W1001–W1099 proposed) | 9A.1 | 9A.1 edits `diag_codes.rs` + `ERROR_SEMANTICS.md` |
| OQ-UI-11 | **profile/manifest gating and LANGUAGE_SPEC §2.2 registration** | 9A.1 | 9A.1 edits LANGUAGE_SPEC/PROJECT_MANIFEST as a documented extension |
| OQ-UI-12 | `on update` payload | nothing | 9B |
| OQ-UI-13 | cleanup closure from `on mount` | nothing (RAII specified) | 9B subscription API |
| OQ-UI-14 | generic `Eq + Hash` keys | nothing | 9B reconciler |
| OQ-UI-15 | user-visible callable parameters (`Fn`-like) | nothing for UI; Core feature | Core ADR |
| OQ-UI-16 | **erased closure representation in Backend 0** | 9A codegen (not front end) | 9A/9B spike on Counter |
| OQ-UI-17 | Pro spelling of `let`-bound capturing handler | `nexa fmt --surface pro` completeness | 9A.1 (recommended: `let h: Handler<E> = move |e| …` with rule H applied at `let`) |

---

## 8. Contradictions Found

**No contradiction requiring an edit to `LANGUAGE_SPEC.md`, `GRAMMAR_COMPACT.ebnf` or `GRAMMAR_PRO.ebnf` was found; none of those files was modified.** Three tensions between the UI architecture material and the Core specifications were found and resolved inside the UI specification:

1. **Capturing closures vs. "explicit mutation closures".** `UI_ARCHITECTURE.md` describes `State<T>` with "explicit mutation closures", but `TYPE_SYSTEM.md` §7 permits only *non-capturing* closures to coerce to `fn` pointers, ADR-0004 v2 excludes `Fn` traits, and `STANDARD_LIBRARY_SPEC.md` lists no closure-accepting library method. A `State::update(|n| n.push(x))` that captures `x` is therefore not expressible with Core's existing rules. **Resolution:** specification §9.5 defines a *builtin-only* callable-accepting parameter class (`once`/`sync`/`escaping`) used by exactly the UI entry points that need it (`__state_slot`, `State::with/update`, `Handler::new`, hooks, timers); user functions cannot declare such parameters; the question of generalising it to Core is OQ-UI-15. No Core document was changed.
2. **`counter_view(state: mut State<i64>)` sketch.** The UI_ARCHITECTURE sketch passes state as a `mut` parameter and uses builder-style calls. `LANGUAGE_SPEC.md` §1 already records that these sketches "must be rewritten using ordinary function calls". **Resolution:** `mut` properties are rejected (E1013) because renders must not mutate caller places; shared `State<T>` handles (`Copy`) replace the `mut` parameter; element syntax lowers to positional calls. Consistent with LANGUAGE_SPEC; no edit needed.
3. **Pro `let` requires an explicit type, closure types are anonymous.** `GRAMMAR_PRO.ebnf` (`let_stmt`) and the parser (`"Pro local bindings require an explicit type"`) make a `let`-bound *capturing* closure unspellable in Pro, which affects the common "named handler" idiom. This is a pre-existing Core gap that UI makes visible, not a contradiction between documents. **Resolution:** Pro examples inline their handlers; `nexa fmt --surface pro` must refuse the conversion rather than invent a type (per COMPACT_PRO_EQUIVALENCE); recorded as OQ-UI-17 with a recommended fix for 9A.1.

Also noted (stale report, not a spec contradiction): `reports/PHASE_04_REPORT.md` states that closure→fn-pointer coercion is unsupported; `TYPE_SYSTEM.md` §7 and `examples/language/valid_core.nx` (ex. 22) and `examples/native/06_closures_and_fnptr.nx` show non-capturing coercion is specified and exercised. The specification cites the current documents.

---

## 9. Commits Created

All on `arena/a27d1867-nexa`; nothing pushed to any other branch; no files outside the two deliverables were touched.

| # | Hash | Message | Files |
|---|---|---|---|
| 1 | `99dccb0cc6cfbc8f7ad72cc631b7aae27bc2d733` | docs(ui): add initial UI language specification (sections 1-4) | `docs/ui/UI_LANGUAGE.md` (new) |
| 2 | `8a43ca6feeb71359dba51a197e7b2152e6255f11` | docs(ui): add UI spec sections 5-8 (conditionals/lists, state, events, lifecycle); align examples with Core stdlib | `docs/ui/UI_LANGUAGE.md` |
| 3 | `5cfdd1f2a1ffce9c2fd6766729f6b1fcbfe22aac` | docs(ui): add UI spec section 9 (compilation to the shared semantic model) | `docs/ui/UI_LANGUAGE.md` |
| 4 | `6686c2bb643e650cd99345976140fafd13712f1b` | docs(ui): add UI spec sections 10-12 (valid/invalid examples, open questions) and section status table | `docs/ui/UI_LANGUAGE.md` |
| 5 | *(this commit)* | docs(reports): add Phase 09 Part 1 report | `reports/PHASE_09_PART1_REPORT.md` (new) |

The hash of commit 5 is visible in `git log` and is not reproduced here because the report is part of it.

---

## 10. What Was NOT Done

- **No implementation.** No lexer tokens, parser rules, AST nodes, semantic checks, HIR lowering, runtime code, formatter support or tests were written. The `ui` module, `State<T>`, `Handler<E>`, `ui::Node`, the primitives and all E10xx/W10xx diagnostics are **specified only**.
- **No modification of Core specifications.** `LANGUAGE_SPEC.md`, `GRAMMAR_COMPACT.ebnf`, `GRAMMAR_PRO.ebnf`, `TYPE_SYSTEM.md`, ADRs, `diag_codes.rs` and `ERROR_SEMANTICS.md` are unchanged. The UI conformance level is therefore not yet registered in LANGUAGE_SPEC §2.2 and no manifest gate exists (OQ-UI-11, for 9A.1).
- **No ADR.** The contextual-keyword decision, the builtin-only callable class and the components-are-functions decision are justified in the specification but not yet captured as ADRs (recommended ADR-0020 "UI component model and contextual keywords"; see §11).
- **No machine validation of examples.** The 13 valid and 27 invalid examples were checked by reading against the grammar, ownership rules and the specified standard library; no tool can parse them yet.
- **No layout, rendering, accessibility, navigation, animation, platform or preview design.** The primitive table and event payloads are Provisional shapes for type-checking only.
- **No Phase 9A work was started**, per instruction.
- **No Android or device verification** of anything; Experiment 9A remains BLOCKED (ADR-0014, Phase 08 report).

---

## 11. Next Session Handoff (Phase 9A.1)

**What 9A.1 receives:** a specification in which the parser-facing parts are fully decided — grammar (§2.2, §3.2), AST node set (§9.4), element/property/children rules (§4.2–4.4), view forms (§5), desugaring (§9.3), semantic checks with codes (§9.6), 13 valid fixtures (§10) and 27 negative fixtures (§11) ready to be turned into test files.

**OPEN items 9A.1 must resolve before or while implementing (in order):**
1. **OQ-UI-10** — allocate the UI diagnostic block in `compiler/nexa-sema/src/diag_codes.rs` and `docs/specification/ERROR_SEMANTICS.md` (proposed E1010–E1099, W1001–W1099; table in spec §11.3).
2. **OQ-UI-11** — decide the gate (manifest `profile`/feature) and register "UI-2027" in `LANGUAGE_SPEC.md` §2.2 as a documented extension; emit E0801 for `component` outside the gate.
3. **OQ-UI-17** — adopt the recommended `let h: Handler<E> = move |e| …` rule so Pro can name handlers and `nexa fmt --surface` stays total.
4. **OQ-UI-16** — only when codegen is reached: closure erasure strategy for `Handler<E>` in Backend 0 (a front-end-only 9A.1 can defer this).
Everything else in §12 can remain OPEN through 9A.1 without blocking the parser, AST, sema or HIR lowering work.

**Recommended first task for 9A.1:** implement, in this order, (a) `ItemKind::Component` and the view AST nodes in `nexa-ast` exactly as spec §9.4; (b) `component_decl` + view grammar in `nexa-parser` for both surfaces, recognising the contextual words as identifiers (no lexer change), with the six disambiguation rules of §2.2 and the Pro terminator rule of §3.2; (c) parser fixtures from spec §10 (all 13) and the syntax-level negatives of §11 (X-06, X-11 head-shape, X-21, X-25); (d) the Compact/Pro AST-equality test for the three pairs of §10.3. Only then move to `ComponentInfo` and `check_element` in `nexa-sema`, and finally to the §9.3 desugaring in `nexa-hir::lower`. Write an ADR (ADR-0020) capturing P1 (components are functions), the contextual keywords, and the builtin-only callable class at the point where the parser lands.

**Toolchain reminder:** `/tmp` is not persisted; repeat §4's provisioning commands first.

---

## 12. Final Honest Assessment

- The specification is complete in breadth (all twelve mandated sections exist with the required counts of examples and EBNF) and is deliberately incomplete in depth where the brief said OPEN is acceptable: 17 questions are left open with resolvers, and nothing was invented to make a section look finished.
- The strongest part is §9: the lowering is concrete enough to implement, uses only IR kinds that exist today (verified by reading `nexa-hir/src/ir.rs` and `lower.rs`), and the worked Counter lowering shows that Compact and Pro converge mechanically.
- The weakest parts are (i) the reliance on a builtin-only callable-accepting parameter class — necessary under Core's current closure rules, but it is a new checker concept that 9A must build and a Core question that someone must eventually answer (OQ-UI-15); and (ii) async handlers, which are not specified at all beyond "rejected with E0601 for now" (OQ-UI-7). A real application will hit OQ-UI-7 almost immediately; this is flagged as the most consequential open item.
- The examples are plausible under the written rules but unverified by any tool. Expect 9A to find small corrections (property names, missing `Clone` derives, iterator method availability); none should require changing the design.
- The Core grammar, language spec and ADRs were not modified; the three tensions found were resolved on the UI side and documented in §8 rather than hidden.
- Nothing in this session claims that any UI feature works, renders, or has been exercised on Android. It has not.
