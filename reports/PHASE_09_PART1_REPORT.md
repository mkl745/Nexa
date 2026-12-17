# PHASE 09 — Part 1 Report: UI Language Specification

**Date:** 2026-12-17 (two sessions the same day: specification session, then OQ-resolution session)
**Branch:** `arena/a27d1867-nexa` (branched from `main` @ `2bf8a05e6f71ee10ff4a3d6a27aba491210a3ffc`)
**Deliverables:** `docs/ui/UI_LANGUAGE.md` (specification, 1 974 lines), this report.
**Nature of work:** design/specification only. No parser, AST, lexer, type-checker, runtime or test code was written or modified. Nothing described in the specification is implemented.

> **Continuation session — environment discrepancy (recorded first because it affects every commit hash below).** The continuation was announced as "same session, same repo state, no restart; /tmp and toolchain still live". On inspection the sandbox was a **fresh clone**: `HEAD` was the base commit `2bf8a05`, `git reflog` showed only `clone` + `checkout`, the five commits of the first session (`99dccb0`, `8a43ca6`, `5cfdd1f`, `6686c2b`, `44b8c11`) did not exist as objects, the remote had no `arena/a27d1867-nexa` branch (nothing had been pushed), and `/tmp` contained no toolchain. The two deliverable files **had survived** as untracked workspace files with their exact previous content (1 862 + 228 lines). Actions taken: (1) Section 0 toolchain provisioning was repeated in full (§4); (2) the recovered files were re-committed as `207fbc2` so that the hard gate ("zero commits = not started") holds again; (3) the four OQ resolutions were committed on top, one commit each (§9). The hashes from the first session are therefore **historical only** and are listed in §9 as lost. To prevent a repeat, the branch is pushed to `origin/arena/a27d1867-nexa` at the end of this session (§9).

---

## 1. Executive Summary

The first session produced the formal UI language specification for Nexa (`docs/ui/UI_LANGUAGE.md`, "UI-2027 draft 0.1") in four incremental commits, followed by this report (those commits were later lost with the sandbox and re-committed as one recovery commit — see the note above and §9). The specification covers all twelve mandated sections: scope; Compact and Pro component declarations with normative EBNF; composition, conditionals and lists; state/binding/reactivity; events; lifecycle; the compilation story onto the existing semantic model; 13 valid and 27 invalid examples; and 17 open questions, each with the reason it is open and what resolves it.

The central design decision is that **a component is an ordinary function** in the semantic model — `fn Name(__ctx: ui::Context, props…) -> ui::Node` — and that every UI construct (elements with named properties, children blocks, `state`, hooks, keyed `for`, view `if`/`match`) is **defined by its desugaring** into existing HIR constructs plus calls into a `ui` library module. UI syntax exists only in the AST and the semantic checker; HIR, MIR and codegen receive nothing new. Compact and Pro share one AST and must produce byte-identical canonical HIR, exactly as Core does. No new reserved keywords are introduced (`component`, `state`, `view`, `on`, `key` are contextual, like `borrow`).

Three genuine tensions between the UI architecture sketches and the Core type system were found and resolved **without** editing any Core specification file (details in §8); the most important — Core allows no capturing closure to be passed to a function — is resolved by a narrowly scoped, builtin-only "callable-accepting parameter" class and recorded as an open Core question rather than a silent redesign.

**Continuation session.** Four open questions that gate later work were resolved and recorded in the specification, one commit each (§7, §9): **OQ-UI-10** — UI diagnostics get the dedicated family E1000–E1099 (nine errors assigned E1010–E1018, E1019–E1099 reserved; W1001–W1099 for UI warnings); **OQ-UI-11** — no profile gate and no new conformance level: the UI syntax is parsed and checked in every profile and both surfaces, the `ui` module follows the ordinary library-availability rule, keywords stay contextual, LANGUAGE_SPEC §2.2 is unchanged; **OQ-UI-15** — capturing closures are accepted by a closed list of `ui` builtins only, and generalisation to user functions is recorded as a Core roadmap item; **OQ-UI-7** — async event handlers **are supported** (handler closures returning `Future<()>`, plus `ui::spawn` in hooks/handlers), spawned on a per-instance task scope that is cancelled on unmount and polled on the UI executor, with detailed semantics tracked in 9A.1.8. Each decision was verified against the Master Prompt features named in the brief (Closures and Async/structured concurrency §19, Reactive state §25, MVP 4 network requests, MVP 5 stable diagnostics, Compact/Pro equivalence Part I §5) — see §7. Open questions: **17 → 13**.

Session status: **PASSED_WITH_DOCUMENTED_LIMITATIONS** (§2). The limitation is that five of the twelve sections are honestly marked PARTIAL because parts of them depend on decisions owned by later sub-phases (9B state model, 9C layout, 9G platform) or on remaining Core-level questions (Backend 0 closure erasure, Pro spelling of named handlers), all of which are enumerated as OPEN items rather than invented.

---

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

- All mandated deliverables exist and are committed (five commits in this clone: one recovery commit + four OQ commits, §9; the first session's five commits were lost with the previous sandbox and their content is contained in the recovery commit).
- Section 0 toolchain gate passed in both sessions (§4): build and the full test suite succeeded on the untouched compiler sources.
- The four gating OQs (OQ-UI-7, 10, 11, 15) are resolved and recorded; 13 OQs remain OPEN, none of which blocks 9A.1.1.
- All required inputs were located and read (§5); none were missing.
- Limitations (documented, not hidden):
  1. Sections 4, 6, 7, 8 and 9 of the specification are marked **PARTIAL**: the decided parts are complete and normative, but each contains items that are Provisional (owned by 9B/9C/9E/9G) or OPEN (13 of the 17 numbered questions remain open after the continuation session, specification §12).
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

The toolchain was re-verified at the end of the first session (`rustc 1.97.0`, `cargo 1.97.0` still on PATH; the saved test log still totals 468 passed / 0 failed / 0 ignored across 52 `test result` lines).

**Continuation session (fresh sandbox — provisioning repeated in full):**

```text
$ python3 -m pip download -d /tmp/rust-dl "arena-rust-toolchain[all]==1.97.0"
  → 4 wheels: data1 99 448 109 B, data2 99 111 187 B, data3 97 581 213 B, arena_rust_toolchain 3 812 B ("Successfully downloaded …")
$ for w in /tmp/rust-dl/*.whl; do python3 -m zipfile -e "$w" /tmp/rust-wheels/$(basename "$w" .whl); done
  → parts at …/arena_rust_toolchain_data{1,2,3}/part_{1,2,3}
$ python3 -m pip install --quiet --target /tmp/pyzstd zstandard          → exit 0
$ cat part_1 part_2 part_3 > /tmp/combined.tar.zst                        → 296 984 961 B
$ PYTHONPATH=/tmp/pyzstd python3 -c '<zstandard stream_reader + tarfile r| extract to /tmp/arena-rust-installed>'  → "extracted"
$ export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
$ rustc --version   → rustc 1.97.0 (2d8144b78 2026-07-07)
$ cargo --version   → cargo 1.97.0 (c980f4866 2026-06-30)
$ cargo build --offline -p nexa                 → Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.31s   (exit 0)
$ cargo test --workspace --lib --tests --offline → exit 0; 52 test binaries; 468 passed, 0 failed, 0 ignored
```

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

Continuation session (additional, targeted reads for the OQ decisions): Master Prompt Part I §5 (l.187–215), Part II §19 (l.529–556), §25 (l.626–638), MVP 4/5 (l.835–870), Phase 9 Workstream 2 "Reactive state" (l.2011–2017) and Workstream 9 "Mobile application MVP" (l.2067–2108); `CONCURRENCY_MODEL.md` §1–§2, §4–§5 (task scopes, no detached tasks, `!Send` UI APIs, executor decoupling); `STANDARD_LIBRARY_SPEC.md` §2 (profiles) and §async; `LANGUAGE_SPEC.md` §2.2 (conformance levels); `ERROR_SEMANTICS.md` §3 (code families); `compiler/nexa-sema/src/diag_codes.rs` (family layout, existing W-codes); `docs/compiler/IR_SPEC.md` (E0901/E0902 precedent for a new family); `reports/PHASE_08_REPORT.md` (async runtime exists, no async state machines emitted yet).

Missing inputs: **none**.

---

## 6. Spec Coverage

| § | Section | Status | Notes |
|---|---|---|---|
| 1 | Scope and non-goals | **COMPLETE** | In scope: declarative components, view grammar, members, library *shapes*, observable semantics, lowering, diagnostics. Deferred with owner: runtime (9B), layout (9C), rendering (9D), a11y/theming (9E), navigation/animation (9F), platform/Android (9G), preview (10). Six design principles P1–P6. **Availability decided (OQ-UI-11):** no profile gate, no new conformance level, no LANGUAGE_SPEC §2.2 change; `ui` module follows the library-availability rule. |
| 2 | Compact form | **COMPLETE** | Anatomy; normative EBNF (`component_decl`, members, `view_block`, `element`, `view_if/for/match/embed`) with six disambiguation rules; signature/props/children/state/handlers/binding/hooks/view rules; 3 complete examples (C-A short form, C-B children+state+handler+if, C-C keyed list + two-way + empty state). |
| 3 | Pro form | **COMPLETE** | Difference table (exactly the Core Pro differences applied to the new productions); normative Pro EBNF; 3 Pro examples (P-A, P-B, P-C with hooks and `match`); 2 side-by-side pairs (Counter, Card); equivalence contract and `nexa fmt --surface` rules. |
| 4 | Composition and reuse | **PARTIAL** | Decided: element resolution, written-order evaluation into temporaries then declaration-order positional call, modes, rules H (handler wrapping) and O (optional elaboration), children as `take children: Vec<ui::Node>`, generics with bounds, instance identity = (parent, slot, key), key conversion via `From<K> for ui::Key`, duplicate-key panic, lint W1001. Provisional: primitive table (10 primitives) and `ui` type shapes (owned by 9C/9D). OPEN: render-props (OQ-UI-8), generic key types (OQ-UI-14). |
| 5 | Conditional rendering and lists | **COMPLETE** | `if`/`else`, `match` (Core exhaustiveness), `for … key …`, no `break`/`continue` (E1031), empty lists produce zero nodes (explicit `if` idiom), view forms only as entries (not in property expressions); worked `TodoList` example. |
| 6 | State, binding, reactivity | **PARTIAL** | Decided: slot model; `State<T>` API (`get/get_clone/with/set/update/replace`), `Copy` `!Send` handles; writes apply immediately, re-render coalesced to next frame; no equality short-cut; one-way/two-way/callback binding; derived `let` recomputed per render; re-render trigger table; render purity enforced dynamically; errors are values in state. OPEN: memoised `Derived<T>` (OQ-UI-3), static after-unmount detection (OQ-UI-4), error boundaries (OQ-UI-6). |
| 7 | Event handling | **PARTIAL** | Decided: handlers are `Handler<E>` properties; inline/named/forwarded spellings; MVP payloads `ClickEvent {}`, `InputEvent { value }`, `SubmitEvent {}`, `FocusEvent { focused }`; `Handler<E>` shape (owned, `Clone`, repeatable; E1017 for consuming captures); return type `()` or `Future<()>`; no bubbling; dispatch on UI thread against the last committed render. **Async handlers SUPPORTED (OQ-UI-7 resolved):** closure returning `Future<()>` or `ui::spawn`, instance task scope, cancel on unmount, UI executor; §7.4.5 network-request example; detailed semantics tracked in 9A.1.8. Provisional: event set (9C/9E). |
| 8 | Lifecycle | **PARTIAL** | Decided: phase diagram including detach → cancel instance task scope → `on unmount` → drain → drop slots; `on mount` after first commit of the subtree (children before parents), `on update` after each later commit; capability table (may/may not, now including `ui::spawn`); cleanup via RAII guards stored in state; hook-write loop detection (panic after N frames). OPEN: update payload (OQ-UI-12), cleanup closures (OQ-UI-13). Provisional: `ui::Timer` API (9B). |
| 9 | Compilation to the shared semantic model | **PARTIAL** | Decided: components are functions (alternatives table and rationale); hidden `__ctx: ui::Context` is a `Copy` instance handle; pipeline placement per crate (lexer/token unchanged; AST + parser + sema + HIR-lowering + format change; HIR/MIR/codegen receive no new kinds); full desugaring (item, element, entries, root, rules H/O incl. `Handler::new_async`, children) with a worked lowering of the Counter pair; AST node set; builtin-only callable parameter classes (`once`/`sync`/`escaping`/`root`) — **decided as the MVP rule (OQ-UI-15), generalisation a Core roadmap item**; semantic check table by pass with **allocated** codes (OQ-UI-10); convergence/equivalence test plan; preview interaction. OPEN: closure erasure in Backend 0 (OQ-UI-16), Pro named capturing handlers (OQ-UI-17), nameable context (OQ-UI-5). Provisional: application entry `ui::run` (9B/9G). |
| 10 | Valid examples | **COMPLETE** | 13 components: 6 Compact (Toggle, Notes, TodoList, Chooser\<T\>, Accordion, Modal), 4 Pro (Toggle, Status, LoginForm, Gallery), 3 side-by-side pairs (Counter, Card, Pager). Each has name, props, child elements, state, ≥1 handler, ≥1 conditional or list; coverage matrix included. |
| 11 | Invalid examples | **COMPLETE** | 29 cases; 14 in the five mandated categories (missing required property, type mismatch ×2, invalid state update ×3, invalid handler ×4, malformed children ×4) plus 15 more (unknown/duplicate property, `mut` prop, non-component head, call of a component, `break` in view loop, duplicate hook/missing view, view in state, `?` in view, bad key, Pro shorthand, W1001, E0801 at emission, `ui::spawn` in render, `!Send` handle in a worker task). UI diagnostic family allocated in §11.3 (E1010–E1018, W1001–W1002). |
| 12 | Open questions | **COMPLETE** | 17 items raised (OQ-UI-1 … OQ-UI-17), each with question / why open / resolver; **4 resolved in the continuation session (OQ-UI-7, 10, 11, 15), 13 remain OPEN**; none of the remaining items blocks 9A.1.1 (OQ-UI-16 blocks codegen only). |

---

## 7. Open Questions

### 7.1 Resolved in the continuation session (recorded in `docs/ui/UI_LANGUAGE.md`)

| OQ | Decision recorded | Master Prompt feature preserved — and how | Commit |
|---|---|---|---|
| **OQ-UI-10** — diagnostic codes | UI diagnostics occupy the dedicated family **E1000–E1099** ("UI language"), mirrored by **W1001–W1099**. The nine UI errors are assigned **E1010–E1018** (E1010 missing required property; E1011 unknown property incl. a children block on a children-less component; E1012 duplicate property; E1013 invalid property declaration; E1014 element head not a component; E1015 component used outside a view; E1016 invalid member/view construct — duplicate hook, `break`/`continue` in view `for`, `ui::spawn` in render; E1017 non-repeatable handler; E1018 state type must be owned). **E1019** reserved for the next UI error; **E1020–E1099** reserved. W1001 (unkeyed stateful list) and W1002 (state write in render) keep their numbers. The draft's provisional numbers (E1020/21/22/23/31/32/35/41) were folded into this contiguous block before anything was implemented, so no code is ever renumbered after release. Registration in `diag_codes.rs` + one sentence in `ERROR_SEMANTICS.md` §3 is 9A.1.1's first task (spec §11.3). | **MVP 5 — stable, documented diagnostics:** a dedicated, documented family; codes never reused or renumbered within the schema major; the JSON diagnostic schema v1 is unchanged, so agent-oriented structured diagnostics/repair consume UI codes like Core codes. Follows the repository precedent of E0901/E0902 (a family added by the IR phase) and the warning-mirrors-family convention (W0201/E02xx, W0420/E04xx). Syntax errors stay E0001/E0002 so parser-recovery tooling needs no UI knowledge. | `c67da6c2d785c05b5afa4b2467b3ecbd2a4c367a` |
| **OQ-UI-11** — profile gate / §2.2 registration | **No profile gate.** `component` items and view blocks are parsed, resolved, type-checked and ownership-checked in every manifest profile (`core`, `async`, `server`, `mobile`, `dev`) and every surface; no manifest switch or feature flag; no diagnostic for merely writing a component. The `ui` **module** follows the ordinary library-availability rule (STDLIB §2 "linked only when referenced and allowed by profile"): a profile without `ui` still checks components, and emission reports the existing **E0801** at the first linked component — the same behaviour as `TcpStream` in `core`. Keywords stay contextual (§1.6). **No LANGUAGE_SPEC §2.2 change, no new conformance level**; UI availability is already reported through the "available library modules" metadata that §2.2 mandates. 9A.1.1 adds the productions to the two grammar files additively (spec §1.5). | **Compact/Pro are the only two surfaces (Part I §5):** the UI grammar is identical in both surfaces and is not a third surface or a manifest-selected dialect; the same component lowers to the same HIR from either. **No breaking change to existing code:** no reserved word, no lexer change, no altered production; `component`/`state`/`view`/`on`/`key` remain valid identifiers everywhere Core gives them meaning. **MVP 5:** only the pre-existing E0801 is involved; no profile-specific UI code. | `55b140c95eb563936935ae829dd17c46672629f1` |
| **OQ-UI-15** — closure parameters | For MVP 4, capturing closures are accepted **only** by the closed list of `ui` builtins in spec §9.5 (`ui::__state_slot`, `State::with`, `State::update`, `Handler::new`/`new_async`, `ui::__hook_mount/update/unmount`, `ui::Timer::every_ms`, `ui::run`) through the builtin-only callable-parameter class (`once`/`sync`/`escaping`/`root`); 9B may extend the list only by amending that table. User-defined functions cannot declare callable parameters. **Generalisation is recorded as a Core roadmap item, explicitly not dropped:** 9A.1.4 adds the ROADMAP line quoted in spec §9.5 (post-MVP 4; ADR under ADR-0004 v2); OQ-UI-8 (render-props) is marked downstream of it. | **Closures (Part II §19):** closures continue to exist and work at the language level — definition, borrow/mut/move capture, calling through their own type, non-capturing → `fn` coercion — and additionally may be handed, capturing, to the `ui` builtins. The only deferred ability is passing a *capturing* closure to a *user-defined* function, which Core v0.1 never permitted (TYPE_SYSTEM §7); no existing program regresses. **Reactive state (§25):** `State::update(|n| …)` with captures — UI_ARCHITECTURE's "explicit mutation closures" — is exactly what the `sync` class enables. **Compact/Pro (Part I §5):** a sema rule on builtin signatures, identical for both surfaces. **MVP 5:** no new diagnostic; a closure handed to a non-builtin keeps producing E0201. | `372f6244291f6a238ca2ddccd5391f5a48a7cf5e` |
| **OQ-UI-7** — async event handlers | **SUPPORTED.** The draft's "reject with E0601" is withdrawn (it would have made the MVP 4 sample app's network request/loading/error states inexpressible). Two spellings, no new syntax: (1) a handler closure whose body is an `async move` block (`move |_| async move { … }`; Pro `move |_e: ClickEvent| async move { … }`) or an `async fn` item — Rule H selects `Handler::new_async`; (2) `ui::spawn(future)` in hooks and handlers (`on mount { ui::spawn(async move { … }) }`), lowered to `ui::__spawn(__ctx, future)`. **Lifetime scope:** every instance owns a `TaskScope` (child of the application root scope); all its futures are children of it; unmount requests cancellation before `on unmount`, the instance stays alive ("detached, draining") until children complete, draining never blocks the UI thread, slots drop after the drain. **Execution:** instance tasks are polled on the single-threaded UI executor, so `!Send` handles may be captured; a task's segment between awaits behaves like a handler invocation; writes follow §6.2; CPU/blocking work is offloaded with Core `spawn_blocking`/worker tasks (which require `Send` — E0603 protects `State<T>`). Output type `()`; errors are values in state. Async handlers need Async-2027 (`nxr-async`) via the existing Core async gate; the `mobile` profile must link it. Implementation prerequisite recorded: the compiler emits no async state machines yet. `ui::Context` was made a `Copy` by-value handle so escaping closures/tasks can carry it. **Detailed semantics tracked in 9A.1.8** (scope creation point, drain scheduling, spawn handle, `spawn_latest`, `Future<Result>` policy, test matrix). Full network-request example in spec §7.4.5. | **Async/await and structured concurrency (§19):** Core `async`/`.await`/`async fn` unchanged; every task is a child of a `TaskScope` under the root; no detached tasks; hierarchical cancellation and drain (CONCURRENCY_MODEL §2). **Closures (§19):** an async handler is an ordinary closure returning an async block. **Reactive state and component model (§25) / Workstream 2 "Async state":** tasks write through the same handles with the same re-render rules. **MVP 4 — network requests in the UI sample app:** spec §7.4.5 shows request, loading, error, retry and cancellation-on-unmount, all expressible. **MVP 5:** only existing codes (E0601 for a direct `.await` in a synchronous body, E0602 for `ui::spawn` outside a component, E0603, E0420) plus the allocated E1016 for spawning in a render. **Compact/Pro (Part I §5):** both surfaces lower to the same `Handler::new_async`/`ui::__spawn` calls. | `588d946b747cf989f95d509063e2e584fc902648` |

No proposed decision was found to break a Master Prompt feature, so no alternative was needed. One deviation from the brief's wording is recorded for transparency: the brief says "assign E1010–E1019 to the first nine errors"; the draft had twelve error codes, so three were **merged on principle** (a children block on a children-less component *is* an unknown property → E1011; a malformed `children` declaration *is* an invalid property declaration → E1013; duplicate hook and `break` in a view loop are both "invalid member/view construct" → E1016), yielding exactly nine errors in E1010–E1018 with E1019 reserved. No OQ had to be marked BLOCKED.

### 7.2 Remaining OPEN items (13) — full text in specification §12

| ID | Topic | Blocks | Resolver |
|---|---|---|---|
| OQ-UI-1 | reserve `component`/`view` globally vs contextual | nothing | ADR after 9A parser experience |
| OQ-UI-2 | default property values | nothing (`Option<T>` suffices) | Core ADR on default arguments |
| OQ-UI-3 | memoised `Derived<T>` syntax or library-only | nothing | 9B profiling |
| OQ-UI-4 | compile-time "handle after unmount" | nothing (runtime panic specified) | 9B |
| OQ-UI-5 | nameable `ui::Context` (now only for imperative layout/platform APIs — async no longer needs it) | nothing | 9B/9G Context API |
| OQ-UI-6 | error boundaries | nothing (errors-as-values specified) | MVP 4 product decision |
| OQ-UI-8 | render-props / item templates | nothing | OQ-UI-9 + delivery of the OQ-UI-15 roadmap item |
| OQ-UI-9 | `view` expression outside components | nothing | revisit after 9A fixtures |
| OQ-UI-12 | `on update` payload | nothing | 9B |
| OQ-UI-13 | cleanup closure from `on mount` | nothing (RAII specified) | 9B subscription API |
| OQ-UI-14 | generic `Eq + Hash` keys | nothing | 9B reconciler |
| OQ-UI-16 | **erased closure representation in Backend 0** | 9A codegen (not front end) | 9A/9B spike on Counter |
| OQ-UI-17 | Pro spelling of `let`-bound capturing handler | `nexa fmt --surface pro` completeness | 9A.1.1 (recommended: `let h: Handler<E> = move |e| …` with rule H applied at `let`) |

---

## 8. Contradictions Found

**No contradiction requiring an edit to `LANGUAGE_SPEC.md`, `GRAMMAR_COMPACT.ebnf` or `GRAMMAR_PRO.ebnf` was found; none of those files was modified.** Three tensions between the UI architecture material and the Core specifications were found and resolved inside the UI specification:

1. **Capturing closures vs. "explicit mutation closures".** `UI_ARCHITECTURE.md` describes `State<T>` with "explicit mutation closures", but `TYPE_SYSTEM.md` §7 permits only *non-capturing* closures to coerce to `fn` pointers, ADR-0004 v2 excludes `Fn` traits, and `STANDARD_LIBRARY_SPEC.md` lists no closure-accepting library method. A `State::update(|n| n.push(x))` that captures `x` is therefore not expressible with Core's existing rules. **Resolution:** specification §9.5 defines a *builtin-only* callable-accepting parameter class (`once`/`sync`/`escaping`) used by exactly the UI entry points that need it (`__state_slot`, `State::with/update`, `Handler::new`, hooks, timers); user functions cannot declare such parameters; the question of generalising it to Core is OQ-UI-15. No Core document was changed.
2. **`counter_view(state: mut State<i64>)` sketch.** The UI_ARCHITECTURE sketch passes state as a `mut` parameter and uses builder-style calls. `LANGUAGE_SPEC.md` §1 already records that these sketches "must be rewritten using ordinary function calls". **Resolution:** `mut` properties are rejected (E1013) because renders must not mutate caller places; shared `State<T>` handles (`Copy`) replace the `mut` parameter; element syntax lowers to positional calls. Consistent with LANGUAGE_SPEC; no edit needed.
3. **Pro `let` requires an explicit type, closure types are anonymous.** `GRAMMAR_PRO.ebnf` (`let_stmt`) and the parser (`"Pro local bindings require an explicit type"`) make a `let`-bound *capturing* closure unspellable in Pro, which affects the common "named handler" idiom. This is a pre-existing Core gap that UI makes visible, not a contradiction between documents. **Resolution:** Pro examples inline their handlers; `nexa fmt --surface pro` must refuse the conversion rather than invent a type (per COMPACT_PRO_EQUIVALENCE); recorded as OQ-UI-17 with a recommended fix for 9A.1.

Continuation session: no new contradiction with any Core document was found while resolving the four OQs. One **internal** reversal is recorded: draft 0.1 §7.4 rejected async handlers with E0601; that rule contradicted the Master Prompt's Phase 9 requirements (Workstream 9 "Network request", Workstream 2 "Async state") and was replaced by the SUPPORTED design (commit `588d946`). The reversal touched only `docs/ui/UI_LANGUAGE.md`.

Also noted (stale report, not a spec contradiction): `reports/PHASE_04_REPORT.md` states that closure→fn-pointer coercion is unsupported; `TYPE_SYSTEM.md` §7 and `examples/language/valid_core.nx` (ex. 22) and `examples/native/06_closures_and_fnptr.nx` show non-capturing coercion is specified and exercised. The specification cites the current documents.

---

## 9. Commits Created

All on `arena/a27d1867-nexa`; nothing committed or pushed to any other branch; no files outside the two deliverables were touched.

### 9.1 Commits present in the repository (continuation session)

| # | Hash | Message | Files |
|---|---|---|---|
| 1 | `207fbc2370d2fa7f79ea5e7290ca80441a77dcae` | docs(ui): re-commit Phase 09 Part 1 spec and report (recovered from workspace after sandbox reset; original commits 99dccb0..44b8c11 lost with the previous clone) | `docs/ui/UI_LANGUAGE.md` (new, 1 862 lines), `reports/PHASE_09_PART1_REPORT.md` (new, 228 lines) — byte-identical to the first session's final state |
| 2 | `c67da6c2d785c05b5afa4b2467b3ecbd2a4c367a` | docs(ui): resolve OQ-UI-10 (UI diagnostic family E1000-E1099, codes E1010-E1018 assigned, E1019-E1099 reserved) | `docs/ui/UI_LANGUAGE.md` |
| 3 | `55b140c95eb563936935ae829dd17c46672629f1` | docs(ui): resolve OQ-UI-11 (no profile gate; ui module follows library availability; keywords contextual; no LANGUAGE_SPEC 2.2 change) | `docs/ui/UI_LANGUAGE.md` |
| 4 | `372f6244291f6a238ca2ddccd5391f5a48a7cf5e` | docs(ui): resolve OQ-UI-15 (closure parameters, builtin exception) | `docs/ui/UI_LANGUAGE.md` |
| 5 | `588d946b747cf989f95d509063e2e584fc902648` | docs(ui): resolve OQ-UI-7 (async event handlers SUPPORTED: instance task scope, ui::spawn, UI executor; details tracked in 9A.1.8) | `docs/ui/UI_LANGUAGE.md` |
| 6 | *(this commit)* | docs(reports): update Phase 09 Part 1 report with OQ resolutions, recovery note and new commit hashes | `reports/PHASE_09_PART1_REPORT.md` |

After commit 6 the branch is pushed to `origin/arena/a27d1867-nexa` so that the commits survive a sandbox replacement; the push result is stated in the session summary.

### 9.2 Commits of the first session (lost with the previous sandbox — historical record only)

These hashes no longer exist in any clone or on the remote; their cumulative content is exactly commit 1 above.

| Hash | Message |
|---|---|
| `99dccb0cc6cfbc8f7ad72cc631b7aae27bc2d733` | docs(ui): add initial UI language specification (sections 1-4) |
| `8a43ca6feeb71359dba51a197e7b2152e6255f11` | docs(ui): add UI spec sections 5-8 (conditionals/lists, state, events, lifecycle); align examples with Core stdlib |
| `5cfdd1f2a1ffce9c2fd6766729f6b1fcbfe22aac` | docs(ui): add UI spec section 9 (compilation to the shared semantic model) |
| `6686c2bb643e650cd99345976140fafd13712f1b` | docs(ui): add UI spec sections 10-12 (valid/invalid examples, open questions) and section status table |
| `44b8c118b5880ad1b84ec533c6cec24d213f57ed` | docs(reports): add Phase 09 Part 1 report |

---

## 10. What Was NOT Done

- **No implementation.** No lexer tokens, parser rules, AST nodes, semantic checks, HIR lowering, runtime code, formatter support or tests were written. The `ui` module, `State<T>`, `Handler<E>`, `ui::Node`, the primitives and all E10xx/W10xx diagnostics are **specified only**.
- **No modification of Core specifications.** `LANGUAGE_SPEC.md`, `GRAMMAR_COMPACT.ebnf`, `GRAMMAR_PRO.ebnf`, `TYPE_SYSTEM.md`, `ROADMAP.md`, ADRs, `diag_codes.rs` and `ERROR_SEMANTICS.md` are unchanged. Consequences of the resolved OQs that touch those files are scheduled, not done: the E1000–E1099 family registration (`diag_codes.rs`, `ERROR_SEMANTICS.md` §3 — 9A.1.1), the additive UI productions in the two grammar files (9A.1.1), and the ROADMAP line for user-level callable parameters (9A.1.4). By decision (OQ-UI-11) LANGUAGE_SPEC §2.2 needs no change.
- **No ADR.** The contextual-keyword decision, the builtin-only callable class and the components-are-functions decision are justified in the specification but not yet captured as ADRs (recommended ADR-0020 "UI component model and contextual keywords"; see §11).
- **No machine validation of examples.** The 13 valid and 27 invalid examples were checked by reading against the grammar, ownership rules and the specified standard library; no tool can parse them yet.
- **No layout, rendering, accessibility, navigation, animation, platform or preview design.** The primitive table and event payloads are Provisional shapes for type-checking only.
- **No Phase 9A work was started** (neither 9A.1.1 nor any later step), per instruction in both sessions.
- **No async semantics beyond the decided shape.** Scope creation point, drain scheduling, a cancellable spawn handle, `spawn_latest`, the `Future<Result<(), E>>` policy and the async test matrix are deliberately left to 9A.1.8 (spec §7.4.4).
- **No Android or device verification** of anything; Experiment 9A remains BLOCKED (ADR-0014, Phase 08 report).

---

## 11. Next Session Handoff (Phase 9A.1)

**What 9A.1 receives:** a specification in which the parser-facing parts are fully decided — grammar (§2.2, §3.2), AST node set (§9.4), element/property/children rules (§4.2–4.4), view forms (§5), desugaring (§9.3), semantic checks with codes (§9.6), 13 valid fixtures (§10) and 27 negative fixtures (§11) ready to be turned into test files.

**Decisions 9A.1 must carry out (already made — no further deliberation needed):**
1. **9A.1.1 (from OQ-UI-10):** add the "UI language family (E1000–E1099)" block with constants E1010–E1018 and W1001–W1002 to `compiler/nexa-sema/src/diag_codes.rs`; extend the family sentence in `docs/specification/ERROR_SEMANTICS.md` §3 with `E1000–1099 UI language; W1001–1099 UI warnings`; use the exact meanings of spec §11.3.
2. **9A.1.1 (from OQ-UI-11):** add `component_decl` and the view productions to `GRAMMAR_COMPACT.ebnf`/`GRAMMAR_PRO.ebnf` **additively** (spec §2.2/§3.2); no manifest gate, no `LANGUAGE_SPEC.md` §2.2 edit, no new keyword; E0801 only at emission in a profile without `ui`.
3. **9A.1.4 (from OQ-UI-15):** implement the builtin-only `Callable` parameter class for the closed list in spec §9.5; add the quoted roadmap line to `docs/specification/ROADMAP.md`.
4. **9A.1.8 (from OQ-UI-7):** implement async handlers per spec §7.4 — `Handler::new_async`, `ui::spawn` → `ui::__spawn(__ctx, f)`, per-instance `TaskScope`, cancel-on-unmount/drain, UI executor — and settle the refinements listed in §7.4.4 (document them in `STATE_MODEL.md`). Prerequisite to *run* them natively: async codegen (not yet emitted by the compiler).

**Remaining OPEN items relevant to 9A.1 (none blocking 9A.1.1):**
- **OQ-UI-17** — adopt the recommended `let h: Handler<E> = move |e| …` rule so Pro can name handlers and `nexa fmt --surface` stays total (9A.1.1 or 9A.1.4).
- **OQ-UI-16** — only when codegen is reached: closure erasure strategy for `Handler<E>` in Backend 0 (a front-end-only 9A.1 can defer this).
Everything else in spec §12 can remain OPEN through 9A.1 without blocking the parser, AST, sema or HIR lowering work.

**Recommended first task for 9A.1:** implement, in this order, (a) `ItemKind::Component` and the view AST nodes in `nexa-ast` exactly as spec §9.4; (b) `component_decl` + view grammar in `nexa-parser` for both surfaces, recognising the contextual words as identifiers (no lexer change), with the six disambiguation rules of §2.2 and the Pro terminator rule of §3.2; (c) parser fixtures from spec §10 (all 13) and the syntax-level negatives of §11 (X-06, X-11 head-shape, X-21, X-25); (d) the Compact/Pro AST-equality test for the three pairs of §10.3. Only then move to `ComponentInfo` and `check_element` in `nexa-sema`, and finally to the §9.3 desugaring in `nexa-hir::lower`. Write an ADR (ADR-0020) capturing P1 (components are functions), the contextual keywords, and the builtin-only callable class at the point where the parser lands.

**Toolchain and repository reminders:** `/tmp` is not persisted — repeat §4's provisioning commands first. Verify at session start that `git log` shows the commits of §9.1 (the previous sandbox replacement silently dropped unpushed commits); if they are missing, fetch `origin/arena/a27d1867-nexa`, which now carries them.

---

## 12. Final Honest Assessment

- The specification is complete in breadth (all twelve mandated sections exist with the required counts of examples and EBNF) and is deliberately incomplete in depth where the brief said OPEN is acceptable: 17 questions are left open with resolvers, and nothing was invented to make a section look finished.
- The strongest part is §9: the lowering is concrete enough to implement, uses only IR kinds that exist today (verified by reading `nexa-hir/src/ir.rs` and `lower.rs`), and the worked Counter lowering shows that Compact and Pro converge mechanically.
- The weakest parts are (i) the reliance on a builtin-only callable-accepting parameter class — necessary under Core's current closure rules, but it is a new checker concept that 9A must build and a Core question that someone must eventually answer (OQ-UI-15); and (ii) async handlers, which are not specified at all beyond "rejected with E0601 for now" (OQ-UI-7). A real application will hit OQ-UI-7 almost immediately; this is flagged as the most consequential open item.
- The examples are plausible under the written rules but unverified by any tool. Expect 9A to find small corrections (property names, missing `Clone` derives, iterator method availability); none should require changing the design.
- The Core grammar, language spec and ADRs were not modified; the three tensions found were resolved on the UI side and documented in §8 rather than hidden.
- The four OQ resolutions are decisions, not implementations: nothing about diagnostics, profiles, callable parameters or async handlers has been coded. The async design in particular rests on two things that do not exist yet — the UI executor (9B/9G) and compiler-emitted async state machines — and the specification says so rather than implying otherwise.
- The sandbox replacement between the two sessions lost five commits without losing any file content; the recovery is documented in the header and §9, and the branch is pushed so it cannot recur silently.
- Nothing in either session claims that any UI feature works, renders, or has been exercised on Android. It has not.
