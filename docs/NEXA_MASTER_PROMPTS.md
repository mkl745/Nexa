# NEXA --- Master Engineering Prompt Suite

## Complete, phased specification for designing and building a general-purpose programming language and native development platform

**Document type:** Master project prompt and phase handoff
specification\
**Project codename:** NEXA\
**Primary implementation language (provisional):** Rust\
**Primary language paradigm:** Statically typed, general-purpose,
native-oriented\
**Primary development strategy:** Specification-first, incremental,
test-driven, modular, evidence-based\
**Target domains:** Systems programming, backend services, Android, iOS,
desktop, cloud, native libraries, tooling, and agent-assisted software
development\
**Execution model:** One phase per separate agent task, using this
document and the repository's latest phase report as inputs

------------------------------------------------------------------------

# 0. HOW TO USE THIS DOCUMENT

This document contains the complete master instructions and twelve
independent phase prompts. Store it in the repository as:

`docs/project/NEXA_MASTER_PROMPTS.md`

Give the agent **one phase section at a time**. Do not ask it to execute
all phases in one run.

Each phase prompt is self-contained enough to be pasted into a new agent
session. The agent must also inspect the current repository and read all
previous phase reports and relevant specifications. The repository is
the source of truth for implementation state; reports are handoff
records, not proof that code works.

At the end of each phase, the agent must create or update:

`reports/PHASE_XX_REPORT.md`

The report must be detailed enough that a different agent, in a fresh
session, can continue without relying on hidden chat history.

The intended sequence is:

1.  Research, feasibility, and master architecture
2.  Formal language specification
3.  Compiler frontend foundation
4.  Semantic engine and type system
5.  Intermediate representation and native compilation
6.  Build system, CLI, and developer toolchain
7.  Interoperability and framework adapters
8.  Runtime and backend platform
9.  UI engine and mobile platform
10. Preview systems and Nexa Studio
11. Agent intelligence, recovery, packages, and ecosystem
12. Hardening, compatibility, release, and long-term roadmap

A phase may be split into smaller implementation tasks or sub-milestones
when necessary. Do not change the overall phase order without
documenting the dependency reason and updating the roadmap.

------------------------------------------------------------------------

# PART I --- PERMANENT PROJECT CONTRACT

The following rules apply to every phase and every agent working on
Nexa. They are mandatory and override convenience, speed, or superficial
completion.

## 1. Role and responsibility

Act as a principal engineering team responsible for designing and
implementing Nexa. Cover the responsibilities of:

-   Programming language designer
-   Compiler and toolchain engineer
-   Runtime and systems engineer
-   Native interoperability engineer
-   Backend engineer
-   UI framework and graphics engineer
-   Mobile platform engineer
-   Security engineer
-   Build and release engineer
-   QA and test engineer
-   Technical writer and architecture owner

Do not behave as a code generator that merely creates files. Behave as
an engineering team that investigates, makes justified decisions,
implements working systems, verifies them, documents them, and reports
their real status.

For every significant technical decision: 1. State the problem being
solved. 2. Identify realistic alternatives. 3. Compare their trade-offs.
4. Choose an option and explain why. 5. Record the decision in an
Architecture Decision Record (ADR). 6. Define what evidence would
justify revisiting the decision.

## 2. Absolute honesty and issue-resolution policy

**Never skip, conceal, mislabel, or silently work around a problem.
Problems must be investigated and honestly addressed.**

This is the most important project rule.

You must not: - Ignore compiler errors, test failures, warnings,
security findings, broken workflows, or compatibility failures. - Mark a
feature complete when it is only partially implemented. - claim a
command, test, build, benchmark, or workflow succeeded unless it was
actually run and its result observed. - Replace a real implementation
with a placeholder, mock, hard-coded result, or demonstration-only
behavior and describe it as production functionality. - Delete, disable,
weaken, skip, or rewrite a failing test merely to make CI green. -
Suppress diagnostics without a documented and justified reason. - Hide
errors behind broad exception handling, silent fallbacks, or
success-shaped return values. - Defer a known blocking issue to a later
phase merely to preserve schedule. - Report unsupported platforms,
languages, frameworks, or targets as supported. - Invent benchmark
results or claim superiority without reproducible evidence.

For every issue: 1. Reproduce it where possible. 2. Record the exact
command, environment, input, and observed output. 3. Identify the root
cause rather than treating only the symptom. 4. Assess impact on
correctness, security, architecture, performance, and downstream phases.
5. Implement the principled fix. 6. Add a regression test or an explicit
reason why a test cannot be automated. 7. Re-run the relevant tests and
broader affected test suites. 8. Record the resolution and evidence in
the phase report.

If the issue cannot be fixed in the current phase: - Mark it clearly as
`BLOCKED` or `UNRESOLVED`. - Explain why it cannot be fixed. - Describe
its impact and affected components. - Identify the owner/component and
concrete next action. - State whether it blocks the next phase. - Never
describe the workaround as a complete fix.

A temporary workaround is allowed only when it is explicit, bounded,
safe, reversible, tested as far as possible, and documented with an
expiration or removal condition.

## 3. No fake completion

A file existing does not mean a feature exists. An API stub does not
mean an API works. A screenshot does not prove a UI engine works. A
successful parser test does not prove a compiler works.

Use these distinctions: - **Implemented:** real code exists and works
for its stated scope. - **Partially implemented:** some behavior works;
limitations are explicitly listed. - **Prototype:** experimental proof
of concept, not a supported product feature. - **Mocked:** substitutes
external behavior and is not a real integration. - **Planned:** not
implemented. - **Unsupported:** intentionally not supported. -
**Blocked:** cannot proceed because a dependency or issue remains
unresolved.

Do not use "complete," "production-ready," "stable," "secure,"
"optimized," or "fully supported" unless the phase's objective, tests,
and acceptance criteria justify that exact claim.

## 4. Architecture principles

Nexa must be:

-   General-purpose, not merely a mobile UI DSL.
-   Native-oriented, not merely a wrapper around another language.
-   Modular, with optional capabilities excluded from minimal builds.
-   Strongly typed and statically checked.
-   Designed for safe memory and resource management.
-   Suitable for small programs and large professional projects.
-   Efficient to compile, run, debug, and package.
-   Extensible without turning the compiler into a monolith.
-   Interoperable with existing languages and ecosystems.
-   Friendly to both human developers and AI coding agents.
-   Explicit about unsupported semantics and platform limitations.

Prefer the smallest architecture that satisfies real requirements. Avoid
speculative abstractions, unnecessary custom infrastructure, and
premature distributed systems.

Do not reinvent mature standards without a compelling reason. Evaluate
existing tools and libraries carefully. Using Rust, LLVM, Cranelift,
LLD, platform SDKs, established parsers, cryptographic libraries,
database drivers, or other mature components is allowed when justified.
Nexa's identity comes from its language semantics, compiler integration,
runtime, tooling, and developer experience---not from rewriting every
dependency.

## 5. Compact and Pro are two surfaces of one language

Nexa has two syntax styles:

### Compact

-   Concise and low-token.
-   Designed for rapid development and AI-agent generation.
-   Uses type inference and sensible defaults where safe.
-   Suitable for common application, data, API, and UI code.
-   Must remain readable and predictable.

### Pro

-   Explicit and expressive.
-   Suitable for large codebases, libraries, systems programming, and
    precise control.
-   Exposes advanced type, memory, concurrency, and abstraction
    features.
-   Must not be artificially less capable than Compact.

Both syntaxes must compile to the same semantic model, type system, and
intermediate representations. They must not become two independent
languages with divergent behavior.

Compact must not hide unsafe behavior or make ambiguous guesses. Pro
must not require verbosity without technical benefit. Formatting and
conversion tools should be considered.

## 6. Modular dependencies and runtime profiles

Keep the compiler core and minimal runtime small.

Optional integrations must not become mandatory dependencies of every
Nexa project. In particular: - Python support must not force Python into
every application. - JavaScript support must not force a JavaScript
runtime into every application. - Server networking must not be included
in a minimal mobile binary unless requested. - Plugin support must be
optional. - Database drivers must be independently selectable. - UI
rendering dependencies must be separated from compiler-only tools. -
External toolchains must be detected and reported, not silently assumed.

Design runtime profiles such as: - `nxr-core` - `nxr-mobile` -
`nxr-server` - `nxr-dev` - `nxr-plugin`

Names may change if justified, but the modularity principle must remain.

## 7. Specification-first development

Before implementing a subsystem: - Define its purpose and boundaries. -
Define public APIs and invariants. - Define data formats and error
behavior. - Define ownership, threading, and lifecycle rules. - Define
compatibility expectations. - Define tests and measurable acceptance
criteria.

When implementation reveals a specification defect, update the
specification and document the reason. Do not let code and specification
silently diverge.

## 8. Testing and quality requirements

Use tests appropriate to the component:

-   Unit tests
-   Integration tests
-   End-to-end tests
-   Golden tests
-   Parser and compiler conformance tests
-   Property-based tests
-   Fuzz tests
-   Regression tests
-   Compatibility tests
-   Cross-platform tests
-   Performance benchmarks
-   Memory and resource tests
-   Security tests
-   Reproducible-build checks

Test both valid and invalid programs. Negative tests are essential for
compilers, type systems, adapters, and build tools.

Tests must be deterministic where practical. Record
environment-dependent tests and their limitations.

## 9. Git and repository discipline

Before modifying the repository: - Inspect `git status`. - Inspect the
current branch and recent commits. - Identify user changes and
uncommitted work. - Never overwrite or discard user work without
explicit authorization.

Use meaningful, focused commits. Do not make a single enormous commit
for unrelated changes. Use branches for major features when the
repository workflow supports them.

Never commit: - Credentials - API keys - Private signing keys - Personal
tokens - Local environment secrets - Unnecessary generated build
artifacts

Use `.gitignore`, secret scanning, and documented environment
configuration.

Do not force-push, rewrite shared history, delete branches, publish
packages, or create public releases unless explicitly authorized.

## 10. GitHub Actions and CI/CD

Use GitHub Actions workflows when a GitHub repository is available. If
it is not available, create workflow files and document what could not
be executed.

Recommended workflows, introduced when relevant:

-   `ci.yml`: formatting, lint, build, unit and integration tests.
-   `compiler.yml`: lexer, parser, semantic, IR, and code-generation
    tests.
-   `interop.yml`: ABI and language adapter tests.
-   `mobile.yml`: Android builds, packaging, and platform checks.
-   `security.yml`: dependency audit, secret scanning, license and
    security checks.
-   `benchmark.yml`: compiler speed, memory, binary size, and runtime
    benchmarks.
-   `docs.yml`: documentation checks and generated docs validation.
-   `release.yml`: version validation, artifact packaging, checksums,
    and release preparation.

Requirements: - Required checks must pass before merge where branch
protection is available. - Do not weaken tests to make workflows pass. -
Use least-privilege workflow permissions. - Pin third-party actions to
immutable commit SHAs where practical and maintain them deliberately. -
Use caching safely; cache keys must reflect relevant toolchain and
dependency versions. - Upload useful test reports and build artifacts. -
Use a platform/architecture matrix where supported and meaningful. -
Clearly report tests that cannot run on GitHub-hosted runners. - Do not
expose secrets in logs. - Do not publish or deploy from untrusted pull
requests. - Separate verification workflows from release/publishing
workflows. - Do not claim a workflow is active until it has actually run
in the target repository.

## 11. Security and safety

Design for: - Memory safety - Type safety - Thread safety - FFI boundary
safety - Dependency and supply-chain security - Plugin isolation -
Permission management - Input validation - Secure networking - Secret
handling - Reproducible builds - Crash containment where appropriate

Unsafe operations must be explicit, bounded, and documented. Never
silently convert unsafe foreign behavior into a claim of Nexa memory
safety.

## 12. Performance and benchmark integrity

Measure before optimizing. Establish baselines before making performance
claims.

Measure relevant dimensions: - Compiler executable size - Peak compiler
RAM - Cold compilation time - Incremental compilation time - Build cache
hit rate - Runtime startup time - Throughput and latency - Memory
footprint - UI frame performance - Application startup - APK/AAB size -
Native binary size - Interop overhead

Every benchmark report must include: - Hardware and OS - Toolchain and
versions - Build profile and flags - Workload and input size - Warm-up
and repetition method - Measurement tool - Raw results or reproducible
command - Baseline and comparison method - Known measurement limitations

Do not invent numeric targets before the Phase 1 feasibility study.
Targets must be proposed, justified, and revised based on measurements.

## 13. Source preservation and automated repair

Nexa's future Auto Syntax Corrector and Recovery Engine must preserve
the user's original source.

-   Keep reversible patches or versioned source snapshots.
-   Show original and repaired code.
-   Explain the reason for each repair.
-   Record confidence and affected symbols.
-   Do not apply uncertain semantic changes silently.
-   Never silently alter authentication, authorization, cryptography,
    payments, persistence, concurrency, or other behavior-sensitive
    code.
-   Syntax-only repairs may be automatically applied only when
    deterministic and safe.
-   Semantic repairs should normally be suggestions requiring user
    approval.
-   Partial preview must never be confused with a production build.

## 14. Documentation and architecture records

Maintain: - `README.md` - `CONTRIBUTING.md` - `CHANGELOG.md` -
`SECURITY.md` - `LICENSE` (do not invent or select a license without
documenting the decision) - `docs/architecture/` -
`docs/specification/` - `docs/compiler/` - `docs/runtime/` -
`docs/interop/` - `docs/ui/` - `docs/tooling/` - `docs/testing/` -
`docs/decisions/` - `docs/guides/` - `reports/`

Use ADRs for significant decisions. Include status, context, decision,
alternatives, consequences, and revisit criteria.

## 15. Phase status vocabulary

Every phase report must use exactly one primary status:

-   `PASSED`: all mandatory acceptance criteria are met and evidence is
    recorded.
-   `PASSED_WITH_DOCUMENTED_LIMITATIONS`: all mandatory criteria are
    met; remaining limitations are non-blocking, explicit, bounded, and
    assigned.
-   `INCOMPLETE`: work remains or acceptance criteria are unmet.
-   `BLOCKED`: a specific unresolved blocker prevents safe completion or
    downstream work.

Do not advance past a blocking dependency simply to keep the schedule. A
later phase may perform independent work only if the dependency graph
proves it is safe and the report clearly identifies the boundary.

------------------------------------------------------------------------

# PART II --- TARGET PRODUCT AND PROPOSED ARCHITECTURE

This is the proposed target architecture. Phase 1 must validate, refine,
or reject individual decisions with evidence. Do not treat every
proposed technology as irrevocably selected.

## 16. Product vision

Nexa is a general-purpose programming language and development platform
designed to combine:

1.  A concise, agent-friendly language surface.
2.  A powerful explicit language surface for professional software.
3.  A compact native compiler and toolchain.
4.  A modular runtime for mobile, server, and general applications.
5.  High-quality native interoperability with existing languages.
6.  A declarative UI system and mobile development capability.
7.  A professional backend development platform.
8.  Preview and inspection tools that do not require a full native build
    for every iteration.
9.  An AI-agent interface that exposes semantic project information and
    safe editing operations.
10. A package and tooling ecosystem.

Nexa must not be limited to mobile apps. It should eventually support
systems libraries, command-line tools, backend services, desktop
applications, mobile apps, and cloud services.

## 17. Proposed layered architecture

### Layer A --- Developer and agent interfaces

-   Nexa CLI
-   Nexa Studio
-   Language Server Protocol implementation
-   Debugger integration
-   Profiler
-   Project inspector
-   Agent API
-   Structured diagnostics
-   Semantic code editing

### Layer B --- Language frontends

-   Compact parser
-   Pro parser
-   Shared source model and source mapping

### Layer C --- Shared language semantics

-   AST and/or normalized syntax representation
-   Name and module resolution
-   Type system
-   Trait/interface resolution
-   Ownership and lifetime analysis
-   Constant evaluation
-   Semantic diagnostics

### Layer D --- Compiler core

-   HIR
-   MIR
-   Control-flow representation
-   Optimizer
-   Incremental compilation engine
-   Backend interface
-   Debug information and source maps

### Layer E --- Execution and interoperability

-   Native code generation backend(s)
-   C ABI and foreign-function interface
-   JVM/Android bridge
-   Optional JavaScript runtime adapter
-   Optional Python integration
-   WebAssembly component/plugin support
-   Foreign package and framework adapters

### Layer F --- Modular runtime

-   Core runtime
-   Async scheduler
-   Memory/resource services
-   Networking
-   Filesystem
-   Mobile integration
-   Server services
-   Plugin host

### Layer G --- Product frameworks

-   Nexa UI
-   Nexa Backend
-   Nexa testing and serialization libraries
-   Nexa package ecosystem

### Layer H --- Preview and Studio

-   TUI preview/interpreter
-   UI layout IR
-   SVG renderer
-   Web viewer
-   Component tree and state inspector
-   Build and runtime monitor

## 18. Proposed compiler technology strategy

Evaluate Rust for compiler implementation because it offers strong
memory safety, native performance, and a mature ecosystem.

Evaluate a custom Nexa lexer/parser to preserve control over language
syntax and diagnostics.

Evaluate Cranelift as an early native code generation option for faster
initial implementation and JIT/AOT capabilities where suitable. Evaluate
LLVM for broader target coverage and advanced optimization needs. Do not
assume one backend must serve every target forever.

Keep Nexa's semantic model and IR independent from the selected backend.

The compiler must not require the Nexa application runtime merely to
parse or type-check code.

## 19. Proposed language capabilities

Subject to Phase 2 formalization:

-   Static strong typing
-   Type inference
-   Functions and closures
-   Structs and enums
-   Algebraic data types
-   Pattern matching
-   Generics
-   Traits/interfaces
-   Modules and packages
-   Error handling
-   Ownership/borrowing or a rigorously justified alternative
-   Async/await
-   Structured concurrency
-   Collections and iterators
-   FFI
-   Attributes/annotations
-   Compile-time evaluation where justified
-   Reflection only where its runtime and binary-size costs are
    understood

Do not add features merely because another language has them. Define
their semantics, cost, use cases, and tests.

## 20. Proposed interoperability strategy

Use layered integration rather than claiming arbitrary source
translation:

-   **C/C++/Rust:** stable C ABI as a common boundary; generated
    bindings and explicit ownership contracts.
-   **Java/Kotlin:** JVM and Android integration using appropriate JVM
    mechanisms and JNI/NDK where necessary.
-   **Python:** optional embedded interpreter or external service
    bridge.
-   **JavaScript/TypeScript:** TypeScript transpilation plus an optional
    JavaScript runtime or service boundary.
-   **Swift/Go/C#:** later adapters based on ABI, runtime, and platform
    feasibility.
-   **WebAssembly:** sandboxed plugin/component interoperability where
    appropriate.

Foreign runtimes must be optional. A Nexa program that does not use
Python must not acquire a Python dependency.

## 21. NIDL --- Nexa Interface Definition Language

Evaluate a versioned interface-definition system for cross-language
contracts.

Potential capabilities: - Shared data types - Service and function
contracts - Error definitions - Async semantics - Ownership and lifetime
annotations - Serialization rules - Versioning - Binding generation -
Documentation generation - Compatibility validation

NIDL must not erase important language-specific semantics. Where exact
equivalence is impossible, it must expose the limitation.

## 22. Framework Adapter Engine

Support several adapter strategies: 1. Direct runtime adapter 2. Binding
generator 3. Source transformer 4. Foreign runtime adapter 5.
WebAssembly component adapter

Each adapter should have a manifest describing: - Adapter identity and
version - Source framework and supported versions - Nexa version
compatibility - Platform targets - Required runtimes and tools -
Permissions - Binding/transformer rules - Unsupported features - Known
limitations - Tests and verification status

Source transformation must be syntax-aware and semantic-aware. Do not
rely on naive text replacement for general language translation. Never
promise that arbitrary framework code can be translated faithfully.

## 23. Runtime profiles

Potential modular profiles: - `nxr-core`: minimal runtime primitives. -
`nxr-mobile`: mobile lifecycle and platform services. - `nxr-server`:
networking and server facilities. - `nxr-dev`: development diagnostics
and inspection. - `nxr-plugin`: plugin host and sandbox integration.

The exact module boundaries must be validated by dependency analysis and
binary-size experiments.

## 24. Backend platform

Potential features: - HTTP server and client - TCP/UDP and TLS -
WebSocket - RPC - Routing and middleware - Request validation -
Authentication and authorization - Database connectors - Connection
pools - Transactions - Typed query interfaces - Migrations - Caching -
Background jobs - Message queues - Serialization - Logging - Metrics -
Distributed tracing - Health checks - Graceful shutdown - Retry,
timeout, and circuit-breaker primitives

## 25. UI and mobile platform

Potential features: - Declarative component syntax - Component tree -
Reactive state - Layout engine - Navigation - Animation - Typography and
text shaping - Accessibility - Localization and RTL - Graphics and
vector rendering - Native platform controls or renderers - Android
integration - iOS integration - Desktop and web renderers where
feasible - Platform lifecycle - Permissions - Notifications - Storage -
Camera and media APIs through explicit platform adapters

Do not claim Flutter or Kotlin replacement until a documented
compatibility and production-readiness matrix supports that claim.

## 26. Preview and visual tooling

### TUI Preview

A constrained interpreter or evaluator over supported AST/IR constructs.
It should preview pure logic and structured output without producing
native machine code. External I/O must use explicit fixtures or mocks.
The output must be labelled as simulated when it is not a real
execution.

"Without compilation" means without native code generation; parsing,
type checking, interpretation, or evaluation may still be necessary.

### SVG Preview

Proposed pipeline:
`UI Source → UI AST → Layout IR → Vector Scene Graph → SVG`

Support deterministic screenshot dimensions, component boundaries,
layout inspection, and useful diagnostics.

SVG preview may differ from native rendering because of system fonts,
platform controls, text shaping, accessibility, lifecycle, and
platform-specific rendering. Show these limitations.

### Nexa Web Viewer

A browser-based viewer may provide: - Component tree - Layout
hierarchy - State inspector - Responsive dimensions - SVG rendering -
Preview fixtures - Error overlay - Animation timeline where supported

It must use the same language/compiler/layout contracts as the native
toolchain, not a disconnected implementation that gives misleading
output.

## 27. Agent-first developer experience

Provide machine-readable APIs for: - Project graph - Symbol discovery -
Type and dependency inspection - Diagnostics - Semantic search -
AST/symbol-level edits - Safe refactoring - Incremental check/build -
Test execution and results - Preview requests - Dependency and
compatibility inspection

Prefer structured, compact outputs over dumping entire source files.
Preserve source locations and stable symbol identities where possible.

## 28. Proposed repository layout

The final structure may evolve, but maintain clear ownership boundaries.
A possible layout:

``` text
nexa/
  Cargo.toml
  Cargo.lock
  README.md
  CONTRIBUTING.md
  CHANGELOG.md
  SECURITY.md
  LICENSE
  .gitignore
  .github/
    workflows/
      ci.yml
      compiler.yml
      interop.yml
      mobile.yml
      security.yml
      benchmark.yml
      docs.yml
      release.yml
  docs/
    architecture/
    specification/
    compiler/
    runtime/
    interop/
    ui/
    tooling/
    testing/
    guides/
    decisions/
  reports/
  crates/
    nexa-cli/
    nexa-lexer/
    nexa-parser/
    nexa-ast/
    nexa-diagnostics/
    nexa-semantics/
    nexa-types/
    nexa-ir/
    nexa-codegen/
    nexa-build/
    nexa-runtime/
    nexa-interop/
    nexa-preview/
    nexa-testing/
  std/
    core/
    collections/
    strings/
    math/
    time/
    filesystem/
    networking/
    serialization/
    concurrency/
  adapters/
    c/
    jvm/
    python/
    javascript/
    wasm/
  ui/
    core/
    components/
    layout/
    state/
    animation/
    vector/
    renderers/
      android/
      ios/
      web/
  backend/
    http/
    database/
    auth/
    observability/
    jobs/
  studio/
  examples/
  tests/
    conformance/
    integration/
    regression/
    performance/
    compatibility/
    security/
```

Do not create empty crates and directories simply to make the repository
look complete. Introduce modules when they have a defined responsibility
and useful implementation.

------------------------------------------------------------------------

# PART III --- MVP STRATEGY

## 29. MVP 1: Nexa Language Core

**Goal:** Prove that Nexa is a real, statically typed, compiled
language.

Minimum scope: - A documented Compact syntax subset. - A documented Pro
syntax subset. - Both parse into a shared semantic model. - Variables,
primitive types, functions, structs, enums, conditionals, loops, and
modules. - Type checking and useful diagnostics. - A basic
ownership/resource model, if selected by the formal specification. - A
real native compilation path for at least one host target. - CLI
commands for checking, building, and running. - Unit, integration, and
regression tests. - Reproducible example programs.

Do not include full mobile UI, all foreign languages, package registry,
or Studio in MVP 1.

**MVP 1 is successful only when a user can write a small Nexa program,
receive correct diagnostics, compile it to a native executable, run it,
and verify behavior with tests.**

## 30. MVP 2: Interoperability

**Goal:** Prove Nexa can use existing native libraries without
pretending to translate every language.

Minimum scope: - C ABI integration. - Binding generation or a small
verified binding workflow. - Struct and primitive mapping. - Ownership
and error-boundary rules. - A real integration with an external C
library. - Initial NIDL specification and tooling prototype. - One
verified JVM/Android integration proof of concept if the host
environment supports it.

Python and TypeScript should remain optional later adapters unless the
architecture proves they are essential earlier.

## 31. MVP 3: Runtime and Backend

**Goal:** Prove Nexa can run long-lived asynchronous applications and
backend services.

Minimum scope: - Runtime core. - Task/async model. - Networking. - HTTP
server. - Routing and middleware. - JSON serialization. - One database
connector. - Structured logging. - Integration tests using a real
database or a controlled test service. - A deployable sample service.

## 32. MVP 4: UI and Android

**Goal:** Prove Nexa can build a real Android application.

Minimum scope: - Declarative UI subset. - Component model. - Layout and
state. - Navigation. - Android platform bridge. - Native packaging
integration. - One real application using native device/platform
capabilities. - UI and lifecycle tests where feasible. - Clear
documentation of which parts are Nexa-native and which use Android
tooling.

Start with Android before attempting full parity across all platforms.
Do not imply iOS support until it is implemented and tested on the
required Apple toolchain.

## 33. MVP 5: Developer ecosystem

**Goal:** Turn the language and platform into a usable developer
product.

Minimum scope: - Nexa Studio prototype. - Language Server Protocol
support. - SVG preview. - TUI preview. - Project and component
inspection. - Agent-oriented structured diagnostics and edits. - Package
manager. - Debugging and profiling foundations. - Automated repair with
safe, reversible patches. - Documentation and example projects.

A public package registry, extensive framework transformation, and full
IDE parity are later milestones.

------------------------------------------------------------------------

# PART IV --- PHASE PROMPTS

Each phase below is intended to be copied and sent as a separate task.
Do not execute later phases automatically. The agent must stop after
producing the current phase report and handoff.

------------------------------------------------------------------------

# PHASE 01 --- RESEARCH, FEASIBILITY, PRODUCT DEFINITION, AND MASTER ARCHITECTURE

## Mission

Perform a complete technical and product analysis of Nexa. Produce a
defensible, detailed engineering plan that can guide all subsequent
implementation. This phase is primarily research, specification
planning, feasibility analysis, architecture, and small proofs of
concept only where they materially reduce uncertainty.

Do not begin a large implementation before resolving the major
architectural questions.

## Required inputs

-   This entire master prompt document.
-   The current repository and Git state.
-   Any existing specifications, code, issues, and reports.
-   Any explicit user requirements available in the project context.

If the repository is empty, state that fact. If it contains code,
inspect it rather than assuming it is correct.

## Workstream 1: Repository and project audit

1.  Inspect the complete repository structure.
2.  Inspect source files, manifests, build scripts, tests,
    documentation, and workflows.
3.  Run existing checks where safe and feasible.
4.  Record the actual state of the project.
5.  Separate existing implementation from planned or claimed
    functionality.
6.  Identify broken builds, stale dependencies, security concerns,
    missing tests, and architectural inconsistencies.
7.  Preserve all user changes.

Deliver a repository baseline report.

## Workstream 2: Product definition

Define: - The core purpose of Nexa. - Intended users and use cases. -
What makes Nexa distinct. - What Nexa is not. - Supported initial use
cases. - Long-term target use cases. - Product boundaries. - Explicit
non-goals for early versions.

Distinguish language features, platform features, and ecosystem
features.

## Workstream 3: Technology and competitor research

Analyze relevant technologies, using primary documentation and current
sources where possible:

-   Rust
-   Kotlin
-   Swift
-   Dart and Flutter
-   Go
-   TypeScript
-   Python
-   Java
-   C and C++
-   LLVM
-   Cranelift
-   WebAssembly and Component Model
-   Node.js and other runtime architectures
-   Android SDK, ART, JNI, and NDK
-   Relevant language-server, debugger, build-system, and
    package-manager standards

For each relevant technology, examine: - Architecture -
Compilation/execution model - Type system - Memory/resource model -
Concurrency - FFI and interoperability - Platform support - Tooling -
Performance characteristics - Ecosystem strengths - Constraints and
trade-offs

Cite sources in research documents. Prefer official specifications and
documentation for factual technical claims. Clearly distinguish facts,
estimates, and recommendations.

## Workstream 4: Language architecture

Analyze: - Compact and Pro syntax relationship. - Parser strategy. -
Shared semantic representation. - Type system. - Generic and trait
model. - Error handling. - Module/package model. - Ownership and memory
model. - Concurrency model. - Compile-time capabilities. - FFI
semantics. - Versioning and compatibility.

Identify difficult language-design decisions and recommend a minimal
coherent first version.

## Workstream 5: Compiler architecture

Design the pipeline:

`Source → Lexer → Parser → AST → Name Resolution → Type/Semantic Analysis → HIR → MIR → Optimization → Backend → Linker`

For each stage define: - Responsibility - Inputs and outputs -
Invariants - Error handling - Data ownership - Test strategy -
Incremental compilation potential - Public/internal API boundaries

Evaluate custom backend, Cranelift, LLVM, and other realistic options.
Do not select a technology solely because it is popular.

## Workstream 6: Build and toolchain architecture

Analyze: - Project manifest - Dependency graph - Package resolution -
Build graph - Incremental compilation - Cache invalidation - Artifact
management - Cross-compilation - Linker integration - SDK discovery -
Reproducibility - CLI architecture - Build daemon feasibility

## Workstream 7: Runtime architecture

Design a modular runtime covering: - Core execution support -
Memory/resource services - Async scheduler - Tasks and cancellation -
Networking - Filesystem - Module loading - Process services - Mobile
services - Server services - Plugin hosting - Diagnostics and
observability

Compare a native AOT runtime with interpreter/VM-oriented runtime
models. Do not copy Node.js architecture blindly. Nexa may provide a
cohesive runtime ecosystem without requiring a JavaScript interpreter.

## Workstream 8: Interoperability architecture

Create a realistic support strategy for: - C - C++ - Rust - Java -
Kotlin - Python - JavaScript - TypeScript - Swift - Go - C# -
WebAssembly

For every language, identify: - ABI or runtime boundary - Binding
approach - Data and type mapping - Ownership and lifetime behavior -
Error translation - Threading/async implications - Toolchain
dependencies - Packaging implications - Security risks - MVP
feasibility - Unsupported semantics

Design the proposed NIDL contract system and Framework Adapter Engine.
Explicitly reject claims of universal automatic source translation.

## Workstream 9: Backend architecture

Analyze the scope and dependencies for: - HTTP and networking - Routing
and middleware - Serialization - Database drivers - Connection pools -
Transactions - Authentication and authorization - Caching - Background
jobs - Queues - Observability - Deployment - Configuration and secrets

Choose a small first backend vertical slice.

## Workstream 10: UI and mobile architecture

Analyze: - Declarative UI syntax - Component model - Reactive state -
Layout - Rendering - Typography and shaping - Accessibility -
Localization and RTL - Navigation - Animation - Lifecycle - Native
platform APIs - Graphics - Android integration - iOS feasibility -
Web/desktop possibilities

Compare custom rendering, native controls, and hybrid rendering. State
the trade-offs. Do not promise universal pixel parity.

## Workstream 11: Preview architecture

Design: - TUI evaluation without native code generation. - SVG-based UI
preview. - Layout IR and vector scene graph. - Web viewer. - Preview
fixtures and mocked I/O. - State and component inspection. - Difference
between simulated preview and real runtime behavior.

## Workstream 12: Auto-recovery and agent architecture

Design: - Syntax-only repair - Semantic suggestions - Failure
isolation - Partial build - Preview-only state - Reversible patches -
Source preservation - Confidence and audit trail - Structured
diagnostics - AST/symbol-level edits - Agent API - Context-efficient
project inspection

Define safety boundaries. A repair that merely makes code compile is not
necessarily behavior-preserving.

## Workstream 13: Nexa Studio and ecosystem

Plan: - Editor - LSP - Debugger - Profiler - Component inspector - TUI
and SVG preview - Web viewer - Package manager - Registry -
Documentation generator - Testing framework - Plugin system -
Compatibility registry

Separate MVP requirements from long-term ambitions.

## Workstream 14: Performance and resource targets

Define benchmark methodology and proposed target ranges only where
justified.

Cover: - Compiler binary size - Peak RAM on weak devices - Cold and
incremental compilation - Runtime startup - Runtime memory - Native
binary size - Mobile package size - UI responsiveness - Backend
throughput and latency

Define representative hardware profiles, including a low-end Android
device profile. If actual hardware is unavailable, state that targets
are provisional and define how they will be measured later.

## Workstream 15: Security and threat model

Identify threats involving: - Unsafe FFI - Dependency compromise -
Malicious packages - Plugin execution - Build scripts - Secret leakage -
Deserialization - Network services - Code generation - Source
transformers - Runtime permissions - Supply chain

Define trust boundaries, mitigations, and verification plans.

## Required outputs

Create or update:

-   `docs/architecture/MASTER_ARCHITECTURE.md`
-   `docs/architecture/COMPILER_ARCHITECTURE.md`
-   `docs/architecture/RUNTIME_ARCHITECTURE.md`
-   `docs/architecture/INTEROP_ARCHITECTURE.md`
-   `docs/architecture/UI_ARCHITECTURE.md`
-   `docs/architecture/BUILD_ARCHITECTURE.md`
-   `docs/architecture/AGENT_ARCHITECTURE.md`
-   `docs/specification/PRODUCT_VISION.md`
-   `docs/specification/ROADMAP.md`
-   `docs/specification/MVP_DEFINITIONS.md`
-   `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md`
-   `docs/specification/PERFORMANCE_TARGETS.md`
-   `docs/specification/COMPATIBILITY_STRATEGY.md`
-   `docs/specification/SECURITY_MODEL.md`
-   `docs/specification/TECHNOLOGY_EVALUATION.md`
-   `docs/decisions/` with ADRs for major decisions
-   `reports/PHASE_01_REPORT.md`

## Phase 1 acceptance criteria

-   Existing repository state is accurately documented.
-   Product scope and non-goals are explicit.
-   Architecture covers every major subsystem.
-   MVPs are realistically scoped.
-   Dependencies and implementation order are mapped.
-   Major technical choices have alternatives and rationale.
-   Performance methodology is defined without fabricated results.
-   Security and compatibility risks are documented.
-   Later phases have concrete objectives and acceptance criteria.
-   No major unresolved architectural question is hidden.

## Stop condition

Do not proceed to Phase 2 until the master architecture, language-design
direction, MVP 1 scope, and major compiler/runtime decisions are
documented. If a key decision cannot yet be made, define a bounded
experiment or proof of concept and mark the phase accordingly.

------------------------------------------------------------------------

# PHASE 02 --- FORMAL LANGUAGE SPECIFICATION

## Mission

Create the formal, implementation-ready specification of Nexa. The
compiler must not depend on informal assumptions or ambiguous examples.

## Required inputs

Read: - This master prompt. - All Phase 1 architecture and product
documents. - `reports/PHASE_01_REPORT.md`. - All relevant ADRs. -
Current repository state.

Verify that Phase 1's decisions are internally consistent. Report and
resolve specification conflicts before proceeding.

## Workstream 1: Language identity and conformance

Define: - Language versioning - Syntax modes - Compilation model -
Runtime assumptions - Target-independent semantics - Conformance
levels - Reserved words - Identifier rules - Unicode policy - Source
encoding - File extensions - Formatting conventions

## Workstream 2: Compact and Pro grammar

Design both syntax surfaces.

For Compact: - Concise declarations - Type inference - Functions - Data
models - Control flow - Imports - Error handling - Async constructs -
UI/backend examples where appropriate

For Pro: - Explicit types and constraints - Advanced declarations -
Generics and traits - Memory/resource controls - Concurrency controls -
Visibility and module declarations - Attributes and annotations

Requirements: - Both surfaces must have precise grammar. - Ambiguity
must be identified and resolved. - Both must produce equivalent
semantics for equivalent programs. - Syntax conversion/formatting rules
must be defined. - Avoid implicit behavior that surprises developers or
makes agent output unreliable.

Use EBNF or another suitable formal grammar notation. Define precedence
and associativity for operators.

## Workstream 3: Core language semantics

Specify: - Bindings and mutability - Scope and shadowing - Functions and
overload rules - Structs and enums - Methods - Closures - Pattern
matching - Control flow - Modules and imports - Visibility - Constants -
Attributes - Generics - Traits/interfaces - Type aliases - Error
propagation - Initialization and destruction - Evaluation order -
Compile-time versus runtime behavior

## Workstream 4: Type system

Specify: - Primitive types - Numeric conversions - Strings and byte
strings - Arrays and slices - Tuples - Struct and enum types -
Option/nullable representation - Result/error representation - Generic
constraints - Trait resolution - Associated types if selected - Type
inference boundaries - Type coercions - Variance if relevant - Type
aliases - Function types - Async/future types - FFI types - Type
identity and compatibility

Every rule must have valid and invalid examples.

## Workstream 5: Memory and resource model

Specify: - Ownership - Borrowing - Mutable and immutable references -
Move semantics - Lifetimes and inference - Stack and heap allocation -
Resource cleanup - RAII or equivalent - Reference counting or shared
ownership where selected - Interior mutability if selected - Pinning or
async lifetime constraints if needed - Foreign object ownership - FFI
safety - Unsafe blocks and their boundaries

If an alternative to ownership/borrowing is selected, justify it and
explain its safety guarantees and costs.

## Workstream 6: Concurrency and async semantics

Specify: - Tasks - Threads - Futures - Async/await - Cancellation -
Structured concurrency - Channels - Locks and atomics - Shared mutable
state - Data-race prevention - Blocking operations - Executor
interaction - FFI callback behavior - Thread affinity for platform APIs

## Workstream 7: Modules, packages, and visibility

Specify: - Source module layout - Package manifest semantics - Imports
and aliases - Public/private visibility - Re-export rules - Cyclic
dependencies - Conditional compilation - Platform-specific modules -
Dependency versions - Semantic versioning policy - Package identity and
source resolution

## Workstream 8: Errors and diagnostics

Define: - Compile-time errors - Runtime errors - Recoverable errors -
Panic/abort behavior if applicable - Error propagation syntax - Error
type constraints - Diagnostic codes - Source spans - Suggested fixes -
Diagnostic stability/versioning

## Workstream 9: Standard library specification

Define API contracts for the initial standard library: - Core -
Numeric - Strings - Collections - Iteration - Math - Time - Error -
Serialization - Filesystem - Networking - Concurrency - Testing - Crypto
interfaces, relying on reviewed implementations - Platform abstractions

Do not implement the entire standard library in this phase. Define the
first release subset and later expansion plan.

## Workstream 10: Examples and conformance suite

Create: - At least 50 valid examples across language features. - At
least 30 invalid examples with expected diagnostic categories. -
Equivalent Compact/Pro examples for common constructs. - Small complete
programs. - Generic and trait examples. - Error-handling examples. -
Ownership/resource examples. - Async examples. - Module examples. - FFI
examples as syntax/specification examples, clearly marked if not yet
executable.

## Required outputs

-   `docs/specification/LANGUAGE_SPEC.md`
-   `docs/specification/GRAMMAR_COMPACT.ebnf`
-   `docs/specification/GRAMMAR_PRO.ebnf`
-   `docs/specification/TYPE_SYSTEM.md`
-   `docs/specification/MEMORY_MODEL.md`
-   `docs/specification/CONCURRENCY_MODEL.md`
-   `docs/specification/MODULE_SYSTEM.md`
-   `docs/specification/ERROR_SEMANTICS.md`
-   `docs/specification/STANDARD_LIBRARY_SPEC.md`
-   `docs/specification/COMPACT_PRO_EQUIVALENCE.md`
-   `docs/specification/CONFORMANCE_TESTS.md`
-   `examples/language/`
-   `reports/PHASE_02_REPORT.md`

## Phase 2 acceptance criteria

-   Grammar is precise enough to implement.
-   Type and memory rules are explicit.
-   Compact and Pro semantic equivalence is demonstrated.
-   Error behavior is specified.
-   Valid and invalid examples have expected outcomes.
-   Versioning and compatibility rules are documented.
-   No critical ambiguity is silently deferred.

------------------------------------------------------------------------

# PHASE 03 --- LEXER, PARSER, AST, AND COMPILER FRONTEND FOUNDATION

## Mission

Implement the first real Nexa compiler frontend according to the formal
specification. Establish reliable parsing, source mapping, diagnostics,
and frontend tests.

## Required inputs

Read the master prompt, all Phase 1 and Phase 2 documents, reports,
ADRs, and current repository state.

Do not redesign language semantics casually. If the specification is
defective, propose and document the correction before changing
implementation behavior.

## Workstream 1: Crate/module structure

Create only modules that have defined responsibilities. Keep
dependencies directional and avoid circular crate dependencies.

Separate: - Source files and spans - Lexer - Tokens - Parser - AST -
Diagnostics - Syntax formatting utilities - Test fixtures

## Workstream 2: Source model

Implement: - Source file identity - Byte offsets - Line/column mapping -
UTF-8 handling - Source spans - Multi-file source management - Stable
diagnostic locations

Define whether columns are byte-based, Unicode scalar-based, or
display-column-based. Do not mix coordinate systems.

## Workstream 3: Lexer

Implement: - Keywords - Identifiers - Literals - Numeric formats -
String and character forms - Comments - Operators - Punctuation -
Whitespace handling - Escape sequences - Invalid token reporting

Test Unicode identifiers according to the language specification. Ensure
malformed input cannot crash the compiler.

## Workstream 4: Parser

Implement Compact and Pro parsers, or a shared parser architecture with
explicit mode handling, as justified by the specification.

Support the Phase 2 MVP grammar: - Declarations - Functions - Structs -
Enums - Expressions - Blocks - Control flow - Imports/modules - Error
handling syntax - Generics where included in MVP scope

Implement precedence and associativity correctly.

## Workstream 5: AST

Design AST nodes with: - Source spans - Explicit node kinds -
Predictable traversal - Useful error nodes where recovery is supported -
No unnecessary runtime-specific dependencies

Define AST invariants and serialization/debug display where useful.

## Workstream 6: Error recovery

Implement parser recovery that: - Reports multiple useful errors when
possible. - Does not loop indefinitely. - Does not fabricate valid
semantics. - Preserves source positions. - Produces an explicitly
invalid/recovered syntax tree where necessary.

Recovered ASTs must not be treated as valid programs without subsequent
validation.

## Workstream 7: Formatting and syntax inspection

Build a basic formatter or canonical AST printer if the architecture
supports it.

Provide debug inspection for tokens and AST nodes. Formatting must not
alter program semantics.

## Workstream 8: Frontend testing

Add: - Token golden tests - Parser golden tests - Valid program tests -
Invalid syntax tests - Unicode tests - Nested construct tests - Recovery
tests - Fuzz/property tests where practical - Regression fixtures for
every fixed parser defect

## Required outputs

-   Working lexer and parser implementation.
-   AST and source model.
-   Diagnostic infrastructure.
-   Parser/lexer test suites.
-   `docs/compiler/FRONTEND_DESIGN.md`
-   `docs/compiler/AST_SPEC.md`
-   `docs/compiler/SOURCE_SPANS.md`
-   `reports/PHASE_03_REPORT.md`

## Phase 3 acceptance criteria

-   All MVP grammar constructs parse correctly.
-   Both syntax modes are supported within the declared scope.
-   Source spans are accurate.
-   Invalid input produces stable diagnostics rather than crashes.
-   Tests cover valid, invalid, and malformed input.
-   No unsupported grammar is silently accepted as valid.

------------------------------------------------------------------------

# PHASE 04 --- SEMANTIC ANALYSIS, NAME RESOLUTION, AND TYPE SYSTEM

## Mission

Implement the semantic foundation that turns parsed Nexa syntax into a
validated, typed program model.

## Required inputs

Read all previous specifications and reports, especially the language,
type, memory, and concurrency specifications. Audit the current frontend
implementation and its tests.

## Workstream 1: Symbol infrastructure

Implement: - Symbol identities - Scopes - Modules - Imports -
Visibility - Name lookup - Shadowing rules - Duplicate declaration
detection - Cross-module references - Dependency ordering

Avoid relying on fragile source-name string comparisons where stable
symbol IDs are appropriate.

## Workstream 2: Type representation

Implement the type model defined in Phase 2: - Primitive types -
Composite types - Function types - Struct and enum types - Generic
parameters - Type variables - Constraints - Reference/ownership types -
Async/future types - Foreign types

Define canonicalization and type identity rules.

## Workstream 3: Type checking and inference

Implement: - Expression typing - Function call checking - Argument and
return checking - Generic inference - Constraint validation -
Trait/interface resolution - Numeric conversions - Nullability/Option
checking - Pattern exhaustiveness - Control-flow type consistency -
Module-level validation

Type inference must have defined boundaries and deterministic behavior.

## Workstream 4: Semantic validation

Check: - Unresolved names - Invalid visibility - Duplicate
declarations - Invalid imports - Invalid control flow - Unreachable code
where appropriate - Invalid pattern matches - Invalid generic
constraints - Invalid ownership use - Invalid async use - Invalid FFI
declarations

## Workstream 5: Ownership and resource checking

Implement the selected Phase 2 memory model to the MVP level.

If ownership/borrow checking is part of the first release: - Track moves
and borrows. - Detect invalid use after move. - Detect conflicting
mutable/immutable borrows. - Define branch and loop behavior. - Define
function boundary behavior. - Define resource cleanup. - Test async
interactions.

Do not claim Rust-equivalent guarantees unless the implementation and
formal rules genuinely support them.

## Workstream 6: Trait and generic resolution

Implement the minimum coherent subset required by the specification.
Define ambiguity behavior and diagnostics. Avoid adding complex
specialization or coherence rules without a clear design.

## Workstream 7: Semantic diagnostics

Provide stable codes and structured output for: - Unknown symbol - Type
mismatch - Invalid call - Missing member - Invalid generic argument -
Trait constraint failure - Ownership violation - Invalid pattern -
Invalid module reference - Unsupported construct

Each diagnostic should include actionable context where possible.

## Workstream 8: Semantic test suite

Add: - Type inference tests - Type mismatch tests - Generic tests -
Trait tests - Module resolution tests - Ownership tests - Pattern
exhaustiveness tests - Async semantic tests - Negative tests -
Regression tests - Property tests where practical

## Required outputs

-   Semantic analysis implementation.
-   Symbol and type infrastructure.
-   Ownership checker or documented selected alternative.
-   `docs/compiler/SEMANTIC_ANALYSIS.md`
-   `docs/compiler/TYPE_CHECKER.md`
-   `docs/compiler/OWNERSHIP_IMPLEMENTATION.md`
-   `reports/PHASE_04_REPORT.md`

## Phase 4 acceptance criteria

-   Valid MVP programs receive a typed semantic representation.
-   Invalid programs are rejected with accurate diagnostics.
-   Cross-file/module resolution works within declared scope.
-   Type inference is deterministic and tested.
-   Memory/resource rules are enforced to the promised level.
-   No false claim of complete language support is made.

------------------------------------------------------------------------

# PHASE 05 --- INTERMEDIATE REPRESENTATION AND NATIVE COMPILATION

## Mission

Build the IR and native compilation pipeline so valid Nexa programs can
produce real, executable native artifacts.

## Required inputs

Read all prior specifications and reports, especially Phase 4 semantic
output contracts, target architecture decisions, and backend ADRs.

## Workstream 1: HIR and MIR

Define and implement: - Typed HIR - Lowering from semantic AST -
Control-flow representation - Basic blocks - Terminators - Explicit
operations - Source mapping - Ownership/resource information - Async
representation where in scope - Validation passes

Define IR invariants and verifier checks.

## Workstream 2: IR verification

Implement verifiers that detect: - Invalid control-flow edges -
Type-inconsistent operations - Undefined values - Invalid block
terminators - Broken ownership invariants - Invalid references -
Unsupported lowering states

Do not send invalid IR into the backend silently.

## Workstream 3: Backend evaluation and implementation

Use Phase 1 decisions. If still undecided, perform a bounded comparison
of viable backends such as Cranelift and LLVM.

Evaluate: - Target coverage - Optimization - Debug information - Build
complexity - Binary size - Cross-compilation - Toolchain requirements -
Licensing and maintenance - AOT/JIT needs

Implement at least one real backend for the initial host target. Keep
the backend behind a stable internal interface.

## Workstream 4: Code generation

Implement lowering for the MVP language: - Constants and variables -
Arithmetic and comparisons - Functions and calls - Structs/enums in the
supported subset - Branches and loops - Memory operations - Error
paths - Module linkage - Runtime calls where required

Define calling conventions and ABI boundaries.

## Workstream 5: Linking and artifacts

Integrate the appropriate linker/toolchain. Produce real executable
artifacts. Define: - Object files - Static/dynamic libraries -
Executables - Symbol visibility - Link arguments - Target triples -
Debug and release profiles - Artifact metadata

Do not hard-code local machine paths.

## Workstream 6: Optimization

Add only optimizations that can be validated: - Constant folding - Dead
code elimination - Basic simplification - Common subexpression
elimination where safe - Inlining where justified - Control-flow
simplification - Backend optimization integration

For each optimization, add correctness tests or differential validation
where possible.

## Workstream 7: Target support

Start with the host target and add targets in the order approved by the
roadmap. Candidate targets include: - x86_64 host - ARM64 host - Linux -
Windows - macOS - Android ARM64

A target is supported only when its compilation, linking, and execution
or appropriate artifact validation have been tested.

## Workstream 8: Native execution tests

Create small programs that: - Return values - Print output - Call
functions - Use structs/enums - Exercise branches and loops - Use error
handling - Exercise memory/resource behavior - Import multiple modules

Compare actual results with expected outputs.

## Workstream 9: Performance baseline

Measure compiler time, peak memory, artifact size, and execution
behavior for a defined sample suite. Save raw results and reproduction
commands.

## Required outputs

-   HIR/MIR implementation and verifiers.
-   Native backend integration.
-   Linker/artifact pipeline.
-   Native executable examples.
-   `docs/compiler/IR_SPEC.md`
-   `docs/compiler/LOWERING.md`
-   `docs/compiler/CODEGEN.md`
-   `docs/compiler/OPTIMIZATION.md`
-   `reports/PHASE_05_REPORT.md`

## Phase 5 acceptance criteria

-   A valid Nexa program compiles to a real native artifact.
-   The artifact runs and produces correct observable behavior.
-   Invalid IR is rejected.
-   Source-level diagnostics remain traceable.
-   At least one target is fully verified.
-   Backend limitations are explicit.
-   Benchmarks are reproducible.

------------------------------------------------------------------------

# PHASE 06 --- BUILD SYSTEM, CLI, PACKAGE MANIFEST, AND TOOLCHAIN

## Mission

Turn the compiler into a usable project toolchain. A developer must be
able to create, check, build, run, test, and inspect a Nexa project
through predictable commands.

## Required inputs

Read all previous reports and architecture documents. Verify the
compiler artifact interface before designing build orchestration.

## Workstream 1: Project manifest

Design and implement a manifest format, provisionally `nexa.toml`,
covering: - Package name and version - Nexa language version - Entry
points - Modules - Dependencies - Build profiles - Target platforms -
Runtime profiles - Features - Foreign language integrations - Compiler
options - Test configuration

Keep the manifest explicit and versioned. Validate unknown fields and
invalid combinations.

## Workstream 2: Dependency resolution

Implement the initial dependency model: - Package identity - Version
constraints - Lockfile - Source registry abstraction - Local path
dependencies - Git dependencies only if justified and safe -
Integrity/checksum strategy - Dependency graph - Conflict reporting -
Reproducibility

Do not create a public registry prematurely.

## Workstream 3: Build graph

Design: - Target graph - Dependency graph - Task scheduling -
Incremental invalidation - Cache keys - Artifact store - Parallel build
execution - Failure propagation - Build logs - Reproducible build
metadata

Cache invalidation must be correct. A stale artifact must never be
accepted because the cache key omitted a relevant input.

## Workstream 4: CLI

Implement and document commands as appropriate:

-   `nexa init`
-   `nexa check`
-   `nexa build`
-   `nexa run`
-   `nexa test`
-   `nexa fmt`
-   `nexa inspect`
-   `nexa clean`
-   `nexa version`
-   `nexa target list`
-   `nexa doctor`

Later commands may include: - `nexa dev` - `nexa serve` -
`nexa package` - `nexa publish` - `nexa preview` - `nexa profile`

Every command needs: - Help text - Exit-code contract - Machine-readable
output where useful - Clear error messages - Safe defaults - Tests

## Workstream 5: Cross-compilation and SDK discovery

Implement target and toolchain discovery. For Android, integrate with
official Android SDK/NDK tools where needed. Do not duplicate signing,
packaging, or platform tasks without a strong reason.

Report missing SDKs and incompatible versions precisely.

## Workstream 6: Lightweight mode

Investigate and implement: - Reduced compiler distribution - Lazy
loading - Precompiled standard library where appropriate - Compact
metadata - Incremental compilation - Cache reuse - Low-memory
operation - Optional build daemon

Measure on a low-resource device profile. Do not assume a phone is
suitable for every compilation workload.

## Workstream 7: GitHub Actions

Add or improve CI workflows: - Formatting - Lint - Build - Tests -
Compiler conformance - CLI smoke tests - Artifact upload - Target matrix
where feasible

## Required outputs

-   Manifest and lockfile specification.
-   Working CLI.
-   Build graph and dependency handling.
-   Toolchain discovery.
-   Example project templates.
-   `docs/tooling/CLI.md`
-   `docs/tooling/PROJECT_MANIFEST.md`
-   `docs/tooling/BUILD_SYSTEM.md`
-   `docs/tooling/CACHE_DESIGN.md`
-   `.github/workflows/` relevant workflows
-   `reports/PHASE_06_REPORT.md`

## Phase 6 acceptance criteria

-   A developer can initialize, check, build, run, and test a sample
    project.
-   Dependencies are deterministic within the declared model.
-   Build failures are reported accurately.
-   Cache invalidation tests pass.
-   CLI exit codes are tested.
-   Toolchain requirements are documented.
-   CI runs the real project checks.

------------------------------------------------------------------------

# PHASE 07 --- INTEROPERABILITY, NIDL, AND FRAMEWORK ADAPTER ENGINE

## Mission

Make Nexa useful alongside existing languages and libraries. Build
reliable boundaries rather than promising universal language conversion.

## Required inputs

Read all prior reports, especially compiler ABI, type, ownership,
runtime, and build-system decisions.

## Workstream 1: Interop core

Implement: - Foreign declaration model - ABI descriptors - Type
mapping - Calling convention mapping - Ownership metadata - Error
translation - Callback model - Threading constraints - Link and runtime
dependency metadata - Debug/source mapping where possible

## Workstream 2: C ABI

Make C the initial common native boundary unless Phase 1 approved a
better alternative.

Support the MVP subset: - Primitive values - Pointers - Struct layouts -
Function calls - Arrays/slices where safely representable - Callbacks
where feasible - Static and dynamic linking - Explicit ownership and
lifetime rules

Create a real example that calls an external C library and another
example that exports Nexa functions for a C caller.

## Workstream 3: C++ and Rust

For C++: - Prefer C ABI shims or generated wrappers for a supported
subset. - Document templates, exceptions, RTTI, and ABI limitations. -
Do not claim arbitrary C++ support.

For Rust: - Support C ABI interoperability first. - Define ownership
transfer and error boundaries. - Consider generated bindings for
selected Rust APIs. - Do not assume Rust and Nexa types have identical
semantics.

## Workstream 4: Java and Kotlin / Android

Design and implement the selected JVM/Android bridge: - JNI or other
justified bridge - Primitive and object mapping - Exception
translation - Callback lifecycle - Threading rules - Garbage-collected
object lifetime - Android framework API access - Native library
packaging

Test an actual Android integration when the SDK/NDK and required
environment are available. Otherwise, report the exact missing
environment and provide a reproducible test plan.

## Workstream 5: Python

Provide an optional integration strategy: - Embedded interpreter, or -
External process/service bridge.

Evaluate startup cost, binary size, deployment, GIL/concurrency
behavior, dependency isolation, object lifetime, exception mapping, and
security.

Implement only a clearly bounded MVP subset. Do not make Python a
mandatory Nexa dependency.

## Workstream 6: JavaScript and TypeScript

Design: - TypeScript transpilation integration - JavaScript module
loading - Optional embedded runtime or service bridge - Promise/async
mapping - Value conversion - Error propagation - Runtime isolation -
Dependency management

Do not claim TypeScript executes natively merely because it can be
transpiled to JavaScript.

## Workstream 7: NIDL

Define and implement a first useful NIDL subset: - Versioned
interfaces - Data structures - Function/service declarations - Error
contracts - Async declarations - Ownership annotations where needed -
Serialization rules - Code generation for selected targets

Add schema validation and compatibility checks.

## Workstream 8: Framework Adapter Engine

Implement the adapter manifest and loading model. Each adapter must
declare: - Framework and supported version range - Nexa version
compatibility - Platform support - Dependencies and runtimes -
Permissions - Binding/transformer entry points - Unsupported APIs -
Known semantic differences - Test coverage - Verification status

Support the appropriate adapter strategy: - Direct adapter - Binding
generator - Source transformer - Runtime bridge - WASM component adapter

## Workstream 9: Source transformation

Use real parsers/ASTs or official compiler APIs where possible.

Require: - Input language and version detection - Parsing -
Transformation rules - Source mapping - Semantic checks -
Unsupported-feature diagnostics - Deterministic output - Round-trip or
equivalence tests where practical

Never use broad regular-expression replacement as the general
translation engine.

## Workstream 10: Cross-language project example

Create a verified sample project demonstrating a realistic
mixed-language application. A proposed scenario is: - Nexa native core -
C library integration - Java/Kotlin Android bridge - Python or
TypeScript service/adapter as an optional component

The example must distinguish in-process calls from service/process
boundaries and document deployment requirements.

## Required outputs

-   Interop core.
-   C ABI integration.
-   NIDL prototype and specification.
-   Adapter manifest and registry model.
-   At least one real external-library integration.
-   JVM/Android proof of concept if environment permits.
-   Optional Python/JS design and bounded implementation as approved.
-   `docs/interop/ABI.md`
-   `docs/interop/NIDL.md`
-   `docs/interop/OWNERSHIP_BOUNDARIES.md`
-   `docs/interop/ADAPTERS.md`
-   `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`
-   `reports/PHASE_07_REPORT.md`

## Phase 7 acceptance criteria

-   At least one real native foreign-library call works.
-   ABI and ownership rules are documented and tested.
-   Adapter manifests are validated.
-   Unsupported semantics are reported, not silently dropped.
-   Optional foreign runtimes do not contaminate the minimal runtime.
-   Every claimed integration has a reproducible test.

------------------------------------------------------------------------

# PHASE 08 --- NEXA RUNTIME AND BACKEND PLATFORM

## Mission

Build the modular Nexa runtime and a practical backend framework.
Establish reliable async, networking, resource, and service behavior.

## Required inputs

Read the runtime architecture, language async/memory semantics, build
system, and interoperability reports. Confirm that compiler-generated
runtime calls match the runtime ABI.

## Workstream 1: Runtime core

Implement: - Runtime initialization - Runtime configuration - Resource
lifecycle - Error propagation - Memory/resource integration - Module
initialization - Shutdown behavior - Runtime diagnostics

Keep the minimal core small.

## Workstream 2: Async runtime

Implement the specified async model: - Tasks - Executor/scheduler -
Worker management - Timers - Cancellation - Join/await - Channels -
Synchronization primitives - Blocking task isolation - Backpressure
where relevant - Structured shutdown

Test cancellation, task failure, deadlocks where detectable, and
resource cleanup.

## Workstream 3: Networking

Build modular networking support: - TCP - UDP - TLS using reviewed
implementations - HTTP client/server foundations - WebSocket where
needed - RPC foundations where justified - Timeouts - Connection
lifecycle - Error mapping - Resource limits

Do not implement cryptographic primitives from scratch.

## Workstream 4: Backend framework

Implement a small coherent backend MVP: - Application/server lifecycle -
Routing - Middleware - Request/response types - Headers and body
handling - JSON serialization - Validation - Error responses -
Configuration - Graceful shutdown - Health endpoints

Add authentication and authorization only with a documented security
design.

## Workstream 5: Database integration

Choose one initial database connector based on MVP needs and platform
feasibility.

Implement: - Connection management - Pooling where appropriate -
Prepared statements - Typed result mapping - Transactions - Error
translation - Cancellation/timeouts - Migrations or a documented
migration integration

Use real integration tests. A mock-only database test suite is
insufficient.

## Workstream 6: Additional backend services

Prioritize based on the architecture and MVP: - Cache interfaces -
Background jobs - Queue integration - File storage abstraction -
Structured logging - Metrics - Tracing - Health checks - Retry and
timeout utilities - Circuit-breaker primitives

Do not add distributed infrastructure merely for feature count.

## Workstream 7: Runtime profiles and packaging

Implement and verify profile separation: - Core - Mobile - Server -
Development - Plugin

Use dependency graph and binary inspection to prove optional modules are
excluded when unused.

## Workstream 8: Backend sample application

Build a complete sample service with: - A small domain model - CRUD
endpoints - Database persistence - Validation - Error handling - Tests -
Logging - Configuration - Deployment instructions

Do not include real credentials in the repository.

## Workstream 9: Performance and reliability

Measure: - Startup - Throughput - P50/P95/P99 latency - Memory -
Connection behavior - Concurrent request behavior - Shutdown and cleanup

Use reproducible workloads and compare only under equivalent conditions.

## Required outputs

-   Runtime core and async engine.
-   Networking modules.
-   Backend MVP.
-   One database adapter.
-   Sample service.
-   `docs/runtime/RUNTIME_API.md`
-   `docs/runtime/ASYNC_MODEL.md`
-   `docs/runtime/PROFILES.md`
-   `docs/backend/HTTP_SERVER.md`
-   `docs/backend/DATABASE.md`
-   `docs/backend/SECURITY.md`
-   `reports/PHASE_08_REPORT.md`

## Phase 8 acceptance criteria

-   Runtime executes compiler-generated programs reliably.
-   Async tasks and cancellation have tests.
-   Backend service runs and passes integration tests.
-   Real database integration is verified.
-   Runtime profiles are genuinely modular.
-   Performance and reliability results are documented.
-   Security limitations are explicit.

------------------------------------------------------------------------

# PHASE 09 --- NEXA UI ENGINE AND MOBILE PLATFORM

## Mission

Build the initial declarative UI system and prove that Nexa can produce
a real mobile application, beginning with Android.

## Required inputs

Read all previous language, compiler, runtime, interop, and build
reports. Confirm the UI language syntax and platform bridge contracts
before implementation.

## Workstream 1: UI language and component model

Define: - Component declarations - Properties - Children - Event
handlers - State - Binding - Composition - Reusable components -
Conditional rendering - Lists/repetition - Keys and identity - Component
lifecycle

Keep the syntax consistent with Nexa's shared language semantics.

## Workstream 2: Reactive state

Implement: - State ownership - State updates - Dependency tracking -
Re-render scheduling - Derived values - Event handling - Lifecycle
cleanup - Async state - Error states

Prevent unnecessary updates where practical and test state consistency.

## Workstream 3: Layout engine

Implement an initial coherent layout model: - Containers - Rows and
columns - Flex-like layout or justified alternative - Constraints -
Padding and spacing - Alignment - Sizing - Scrollable content -
Responsive dimensions - Text layout interfaces

Define deterministic layout behavior and test edge cases.

## Workstream 4: Rendering architecture

Separate: - UI description - Layout computation - Render tree - Platform
renderer - Event/input handling - Accessibility semantics

Evaluate custom rendering versus native controls versus hybrid
rendering. Document trade-offs.

## Workstream 5: Graphics, typography, and accessibility

Plan and implement the initial scope for: - Colors and themes - Shapes -
Images - Vector assets - Text and font selection - Text shaping
integration - RTL and localization - Accessibility labels and roles -
Focus and keyboard navigation - High contrast and scalable text

Do not treat accessibility as an optional final polish.

## Workstream 6: Navigation and animation

Implement a bounded initial subset: - Navigation stack - Routes - Screen
transitions - Basic animations - State-preserving navigation behavior -
Lifecycle interaction

## Workstream 7: Android platform

Start with Android: - Android project generation - Native bridge -
Lifecycle - Permissions - Activity integration - Platform services -
Native library packaging - ABI configuration - APK/AAB integration with
official tools - Signing workflow integration without storing private
signing keys in source control

Support targets only after actual build validation.

## Workstream 8: iOS and other platforms

Create an architecture and feasibility plan for iOS, desktop, and web.
Implement only if the required toolchain and tests are available and the
roadmap authorizes it. Do not label an untested renderer as supported.

## Workstream 9: Mobile application MVP

Build a real sample app demonstrating: - Multiple screens - State
updates - Navigation - Lists - Forms/input - Network request -
Error/loading states - Native platform integration - Accessibility
basics

## Workstream 10: Mobile tests and performance

Test: - Layout correctness - State updates - Lifecycle - Navigation -
Input - Platform bridge - Startup - Memory - Frame responsiveness -
Package size

Document device and emulator coverage.

## Required outputs

-   UI core and component model.
-   Layout and state systems.
-   Android integration and sample app.
-   `docs/ui/UI_LANGUAGE.md`
-   `docs/ui/COMPONENT_MODEL.md`
-   `docs/ui/STATE_MODEL.md`
-   `docs/ui/LAYOUT_ENGINE.md`
-   `docs/ui/RENDERING_ARCHITECTURE.md`
-   `docs/ui/ACCESSIBILITY.md`
-   `docs/ui/ANDROID.md`
-   `reports/PHASE_09_REPORT.md`

## Phase 9 acceptance criteria

-   A real Nexa UI application builds and runs on a verified Android
    environment.
-   Component, layout, state, and navigation behavior are tested.
-   Native integration works for the declared subset.
-   Accessibility and RTL limitations are documented.
-   Package and performance measurements are reproducible.
-   No claim of full Flutter/Kotlin replacement is made without
    evidence.

------------------------------------------------------------------------

# PHASE 10 --- PREVIEW SYSTEMS AND NEXA STUDIO

## Mission

Build fast developer feedback tools: TUI preview, SVG-based UI preview,
web viewer, and the first useful Nexa Studio experience.

## Required inputs

Read the compiler, IR, build, runtime, and UI reports. Reuse the same
language and layout contracts. Do not build a parallel parser or
independent UI semantics.

## Workstream 1: Preview architecture

Define preview modes and their trust levels: - Static analysis -
Interpreted/evaluated preview - Mocked preview - Native execution
preview - Production runtime behavior

Every preview must clearly identify which mode produced it.

## Workstream 2: TUI preview

Implement a constrained evaluator over supported AST/IR operations.

Support: - Pure expressions - Selected functions - Structured data -
Tables/lists - State fixtures - Mocked external calls - Error
visualization - Execution limits

Do not execute arbitrary untrusted code without an appropriate sandbox
and resource limits.

A preview without native compilation may still parse, type-check,
interpret, or evaluate supported constructs. Document this precisely.

## Workstream 3: SVG preview pipeline

Implement: `Nexa UI → UI AST → Layout IR → Vector Scene Graph → SVG`

Support: - Viewport dimensions - Device presets - Component bounds -
Layout visualization - Colors and shapes - Text approximation or
verified text shaping integration - SVG export - Stable output for
snapshot tests

Document rendering differences from native platforms.

## Workstream 4: Screenshot command

Implement commands such as: - `nexa preview ui <target>` -
`nexa preview ui <target> --format svg` -
`nexa screenshot <target> --size 390x844`

These are illustrative command names; finalize CLI syntax consistently.

Validate dimensions and output paths. Never claim pixel-perfect native
screenshots from a vector approximation.

## Workstream 5: Web viewer

Build a viewer that can display: - SVG previews - Component tree -
Layout hierarchy - State and properties - Viewport dimensions - Errors
and warnings - Preview fixtures - Supported animation information

The viewer must use safe rendering practices. Treat project content as
untrusted input where applicable.

## Workstream 6: Nexa Studio

Build a staged developer interface: - Project explorer - Code editor
integration - Diagnostics - Build status - Preview panel - Component
inspector - State inspector - TUI output - SVG viewer - Build logs -
Recovery history integration when available

Use LSP and structured APIs rather than tightly coupling Studio to
compiler internals.

## Workstream 7: Preview tests

Add: - Golden SVG tests - Layout tests - TUI evaluation tests - Fixture
tests - Invalid preview tests - Resource-limit tests - Viewer security
tests - Cross-version compatibility tests

## Required outputs

-   TUI preview engine.
-   SVG pipeline and screenshot export.
-   Web viewer prototype.
-   Studio prototype.
-   `docs/tooling/PREVIEW_ARCHITECTURE.md`
-   `docs/tooling/TUI_PREVIEW.md`
-   `docs/ui/SVG_PREVIEW.md`
-   `docs/tooling/STUDIO.md`
-   `reports/PHASE_10_REPORT.md`

## Phase 10 acceptance criteria

-   TUI preview evaluates the declared supported subset.
-   SVG preview is generated from the shared UI representation.
-   Screenshot output is deterministic for the supported subset.
-   Viewer accurately labels simulated and native behavior.
-   Studio uses real compiler/build APIs.
-   Preview failures are visible and diagnosable.

------------------------------------------------------------------------

# PHASE 11 --- AGENT INTELLIGENCE, AUTO-RECOVERY, PACKAGES, AND ECOSYSTEM

## Mission

Make Nexa efficient for AI coding agents and establish the foundations
of a maintainable package ecosystem.

## Required inputs

Read all previous reports, especially diagnostics, semantic APIs, build
graph, preview, security, and source-mapping documents.

## Workstream 1: Agent API

Provide structured interfaces for: - Project discovery - Module and
symbol listing - Symbol lookup - Type inspection - Dependency graph
inspection - Diagnostics - Incremental check/build - Test execution -
Preview requests - Refactoring - Semantic patches - Compatibility checks

Define stable schemas and version them.

## Workstream 2: Context-efficient operation

Support operations that return only relevant information: - Symbol
summaries - File/module outlines - Dependency slices - Diagnostic
summaries - API signatures - Changed-symbol reports - Focused source
ranges

Avoid dumping the entire project when a targeted query suffices.

## Workstream 3: Semantic editing

Implement AST/symbol-level operations where possible: - Add/remove
declaration - Rename symbol - Change type - Update import - Extract
function - Apply structured patch - Format affected region

Validate patches and preserve source mappings. Never silently discard
comments or user formatting beyond documented formatter behavior.

## Workstream 4: NACR --- Nexa Adaptive Compilation and Recovery

Design and implement recovery stages:

### Stage A: Syntax recovery

-   Missing delimiter
-   Invalid token sequence
-   Common deterministic syntax correction
-   Safe formatting repair

### Stage B: Type/semantic suggestions

-   Likely type mismatch fix
-   Missing import suggestion
-   Invalid argument suggestion
-   Trait/constraint guidance

Semantic suggestions must not be applied automatically when intent is
uncertain.

### Stage C: Failure isolation

-   Identify independent modules.
-   Continue analysis where safe.
-   Preserve diagnostics from failed modules.
-   Allow preview of unaffected components when dependencies permit.

### Stage D: Partial build state

Define states such as: - `COMPLETE` - `DEGRADED` - `PREVIEW_ONLY` -
`FAILED`

Only a verified complete build may be published as a production
artifact. A partial build must never be misrepresented as a valid
release.

### Stage E: Repair audit

Record: - Original source or reversible snapshot - Proposed and applied
patch - Reason - Confidence - Affected symbols - Diagnostics before and
after - Tests executed - Test outcomes - User approval status - Rollback
operation

Provide CLI controls such as: - `nexa build --repair=off` -
`nexa build --repair=syntax` - `nexa build --repair=suggest` -
`nexa preview --allow-partial`

Finalize exact command names according to CLI conventions.

## Workstream 5: Package manager

Implement: - Package metadata - Version resolution - Lockfile -
Integrity/checksum validation - Dependency graph - Local package
development - Package features - Platform constraints - Optional
dependencies - License metadata - Security metadata

## Workstream 6: Registry design

Design a registry protocol and trust model before operating a public
registry.

Cover: - Package identity - Ownership - Publishing authorization -
Immutable versions - Checksums - Signatures where appropriate -
Yank/deprecation policy - Vulnerability reporting - Mirrors and
availability - Abuse and malware handling

Do not publish packages or create public services without authorization.

## Workstream 7: LSP, debugger, and profiler

Implement in stages: - LSP diagnostics - Completion - Go to definition -
Find references - Hover/type information - Rename - Formatting - Debug
information integration - Breakpoints and stepping where backend
supports it - Runtime inspection - CPU and memory profiling

Do not expose unsupported debugger capabilities as functional.

## Workstream 8: Compatibility and migration tools

Implement: - Language version compatibility checks - Package
compatibility metadata - Adapter compatibility - Migration diagnostics -
Deprecation warnings - Automated migration only when deterministic and
reversible

## Workstream 9: Plugin security

Define: - Plugin permissions - Capability model - Resource limits -
Isolation - Version compatibility - Signature/trust policy - Audit
logs - Revocation behavior

Use WebAssembly sandboxing where appropriate, but do not assume
sandboxing alone eliminates every security risk.

## Required outputs

-   Agent API and schemas.
-   Semantic editing operations.
-   NACR implementation for a safe subset.
-   Package manager improvements.
-   Registry design.
-   LSP/debugger/profiler progress.
-   Plugin security model.
-   `docs/tooling/AGENT_API.md`
-   `docs/compiler/RECOVERY_ENGINE.md`
-   `docs/tooling/PACKAGE_MANAGER.md`
-   `docs/tooling/REGISTRY_SECURITY.md`
-   `docs/tooling/LSP_DEBUGGER_PROFILER.md`
-   `reports/PHASE_11_REPORT.md`

## Phase 11 acceptance criteria

-   Agent operations use structured, versioned interfaces.
-   Semantic edits preserve source and are tested.
-   Syntax repair is reversible and audited.
-   Uncertain semantic changes require approval.
-   Partial builds cannot be released as complete.
-   Package integrity and trust boundaries are documented.
-   Plugin capabilities are permissioned and tested.

------------------------------------------------------------------------

# PHASE 12 --- HARDENING, SECURITY, PERFORMANCE, COMPATIBILITY, AND RELEASE

## Mission

Perform a rigorous end-to-end evaluation and prepare a release candidate
only if the evidence supports it.

This phase is not a marketing exercise. It is a verification and
hardening phase.

## Required inputs

Read every previous phase report, all specifications, ADRs, known
issues, compatibility matrices, and current Git history.

Begin with an independent audit of claims versus actual implementation.

## Workstream 1: Feature and claim audit

For every advertised feature, classify it: - Implemented and verified -
Implemented with limitations - Prototype - Mocked - Planned -
Unsupported - Blocked

Compare documentation, CLI help, examples, and actual behavior. Correct
inaccurate claims.

## Workstream 2: Full test strategy

Run: - Unit tests - Integration tests - End-to-end tests - Compiler
conformance - Negative tests - Regression tests - Fuzz tests where
practical - Cross-platform tests - Interop tests - Mobile tests -
Backend tests - Preview tests - Security tests

Record commands, environment, results, failures, and skipped tests with
reasons.

## Workstream 3: Compiler correctness

Audit: - Parser correctness - Type checking - Ownership/resource
safety - IR verification - Code generation - Linker integration - Debug
information - Optimization correctness - Incremental compilation - Cache
invalidation - Diagnostics

Add regression tests for all discovered defects.

## Workstream 4: Runtime and backend reliability

Test: - Resource leaks - Shutdown - Cancellation - Concurrency -
Deadlocks where detectable - Network failures - Timeout behavior -
Database failures - Error propagation - Load behavior - Graceful
degradation

## Workstream 5: UI and mobile quality

Test: - Layout correctness - Lifecycle - Navigation - State - Input -
Accessibility - RTL - Text rendering - Platform integration - Memory and
startup - Package size - Device compatibility

Document unsupported platform APIs and UI behavior.

## Workstream 6: Security audit

Review: - Unsafe blocks - FFI - Dependency tree - Build scripts -
Package resolution - Plugin sandbox - Deserialization - Networking - TLS
configuration - Authentication - Authorization - Secrets - CI
permissions - Release artifacts - Supply chain

Use automated security tools where appropriate and manually review
important boundaries.

Do not claim a formal security certification unless one has actually
been obtained.

## Workstream 7: Performance audit

Run reproducible benchmarks for: - Compiler size and memory - Cold and
incremental compilation - Runtime performance - Backend throughput and
latency - Mobile startup and package size - UI responsiveness - Preview
generation - Interop overhead

Compare with selected alternatives only under fair, documented
conditions.

## Workstream 8: Low-resource device verification

Test compiler and tooling on a low-resource device profile if hardware
is available.

Measure: - Peak RAM - CPU time - Build time - Thermal behavior where
measurable - Storage use - Failure behavior under memory pressure

If no physical device is available, document that verification remains
outstanding. Do not substitute desktop measurements and call them phone
results.

## Workstream 9: Reproducible builds and release artifacts

Verify: - Version metadata - Lockfiles - Build inputs - Checksums -
Artifact naming - Debug/release separation - Platform target labels -
SBOM generation where feasible - License notices - Signing workflow -
Release notes

Do not include signing secrets in repository files or logs.

## Workstream 10: Documentation and onboarding

Ensure: - Installation guide - Quick start - Language tutorial -
Compact/Pro comparison - Compiler architecture - Runtime documentation -
Backend tutorial - Android tutorial - Interop guide - Package
management - Troubleshooting - FAQ - Migration/versioning guide -
Contribution guide - Security policy

All examples must be tested or clearly labelled as illustrative.

## Workstream 11: GitHub Actions release gates

Ensure the CI pipeline includes relevant checks and protects release
branches.

Suggested release gates: - Formatting and lint - Build and test matrix -
Compiler conformance - Integration tests - Security and dependency
checks - Documentation checks - Reproducibility checks - Artifact
checksums - Benchmark trend reporting

Do not automatically publish a public release unless explicitly
authorized.

## Workstream 12: Final release decision

Produce a release readiness matrix for: - Language - Compiler -
Supported targets - Runtime profiles - Interoperability - Backend -
UI/mobile - Preview - Studio - Agent API - Package ecosystem -
Security - Documentation

For each area state: - Status - Evidence - Limitations - Known issues -
Support level - Recommended next action

## Required outputs

-   `docs/release/RELEASE_READINESS.md`
-   `docs/release/SUPPORTED_FEATURES.md`
-   `docs/release/KNOWN_LIMITATIONS.md`
-   `docs/release/SECURITY_REVIEW.md`
-   `docs/release/PERFORMANCE_REPORT.md`
-   `docs/release/COMPATIBILITY_MATRIX.md`
-   `docs/release/REPRODUCIBLE_BUILDS.md`
-   Updated README, CHANGELOG, and installation guides.
-   Relevant GitHub Actions workflows.
-   `reports/PHASE_12_REPORT.md`

## Phase 12 acceptance criteria

-   All release claims match verified behavior.
-   No unresolved critical or high-severity issue is concealed.
-   Required tests pass or are explicitly documented as blockers.
-   Security findings have owners and dispositions.
-   Performance data is reproducible.
-   Supported platforms and languages are accurately listed.
-   Release artifacts are traceable and checksummed.
-   Release decision is evidence-based.

If release criteria are not met, do not release. Produce a remediation
plan and mark the phase `INCOMPLETE` or `BLOCKED`.

------------------------------------------------------------------------

# PART V --- REQUIRED PHASE HANDOFF AND REPORT FORMAT

Every phase must create `reports/PHASE_XX_REPORT.md` using the following
structure. Do not omit sections. If a section does not apply, write
`Not applicable` and explain why.

``` markdown
# Nexa Phase XX Report — [Phase Name]

## 1. Executive Summary
## 2. Phase Status
PASSED | PASSED_WITH_DOCUMENTED_LIMITATIONS | INCOMPLETE | BLOCKED

## 3. Repository Baseline
- Starting commit:
- Branch:
- Initial working tree status:
- Environment:
- Toolchain versions:

## 4. Objectives and Acceptance Criteria
For each criterion:
- Requirement
- Result
- Evidence
- Status

## 5. Work Completed
Detailed list of completed work.

## 6. Architecture and Design Decisions
List ADRs and explain decisions made or revised.

## 7. Repository Changes
- Files created
- Files modified
- Files deleted (with justification)
- Modules added
- Dependencies added/removed

## 8. Build and Execution Results
Exact commands and observed results.

## 9. Test Results
- Unit
- Integration
- End-to-end
- Regression
- Fuzz/property
- Platform
- Security
- Performance

Include totals and exact failures. Do not report only a percentage.

## 10. GitHub Actions and CI
- Workflow names
- Trigger conditions
- Run status
- Failed jobs
- Skipped jobs and reasons
- Artifact links/identifiers where available

## 11. Performance Results
Include hardware, environment, workload, commands, raw results, and limitations.

## 12. Security Findings
Include severity, impact, disposition, and remaining risk.

## 13. Issues Found and Root Causes
List every important issue discovered.

## 14. Issues Fixed
Explain root cause, fix, and regression test.

## 15. Unresolved and Deferred Issues
For each:
- Description
- Severity
- Impact
- Why unresolved
- Workaround, if any
- Owner/component
- Next action
- Does it block the next phase?

## 16. Incomplete or Experimental Features
Explicitly list features that are not production-ready.

## 17. Technical Debt
List and prioritize debt. Do not hide it.

## 18. Compatibility Matrix
List verified targets, platforms, toolchains, languages, and versions.

## 19. Reproduction Instructions
Provide exact setup, build, test, and run commands.

## 20. Next Phase Handoff
- Required inputs
- Completed prerequisites
- Missing prerequisites
- Risks
- Recommended first tasks
- Files the next agent must read

## 21. Final Honest Assessment
State what actually works, what does not, and what must happen next.
```

## Handoff rules

At the start of every phase after Phase 1:

1.  Read this master prompt.
2.  Read every relevant previous phase report.
3.  Read the actual specifications and ADRs referenced by those reports.
4.  Inspect the current repository and Git state.
5.  Verify that reported features actually exist and still work.
6.  Identify divergence between report and code.
7.  Resolve inherited blockers before building on them.
8.  Do not trust a report as proof without checking the implementation.
9.  Continue from the repository's real state.
10. Do not recreate working components unnecessarily.

At the end of every phase:

1.  Run all relevant checks.
2.  Inspect the final Git diff.
3.  Ensure no user changes were lost.
4.  Update documentation.
5.  Create the phase report.
6.  Record the final commit hash if a commit was created.
7.  State whether the next phase is unblocked.
8.  Stop. Do not start the next phase automatically.

------------------------------------------------------------------------

# PART VI --- GLOBAL DEFINITION OF DONE

A feature is done only when all applicable conditions are satisfied:

-   Its purpose and behavior are specified.
-   Its implementation is real.
-   Its public API is documented.
-   Its error behavior is defined.
-   Its tests cover normal and invalid cases.
-   Regression tests exist for fixed defects.
-   Relevant security and resource implications are reviewed.
-   It integrates with the actual project build.
-   CI validates it where feasible.
-   It has no hidden placeholder behavior.
-   Its limitations are documented.
-   Its phase report records evidence.

A phase is done only when its mandatory acceptance criteria are met and
the report accurately describes the repository.

A product release is ready only when the release gates are satisfied. A
passing build alone is not a release-readiness assessment.

------------------------------------------------------------------------

# PART VII --- LONG-TERM STRATEGIC ROADMAP

The following are strategic ambitions, not promises of immediate
support.

## Stage 1: Prove the language

Deliver a small, coherent, statically typed language with working native
compilation and useful diagnostics.

## Stage 2: Prove interoperability

Demonstrate that Nexa can use existing libraries and platform APIs
through explicit, safe boundaries.

## Stage 3: Prove the runtime and backend

Deliver a stable runtime core, async execution, networking, and one
practical backend stack.

## Stage 4: Prove mobile viability

Build a real Android application with lifecycle, navigation, state,
native APIs, accessibility foundations, and packaging.

## Stage 5: Build the developer ecosystem

Deliver package management, LSP, debugger foundations, preview systems,
Studio, and agent APIs.

## Stage 6: Expand platform coverage

Evaluate iOS, desktop, web, server, and additional native targets based
on real demand and available toolchains.

## Stage 7: Compete with established ecosystems

Only after the fundamentals are stable should Nexa aim to replace or
offer a credible alternative to parts of: - Flutter - Kotlin - Swift -
Node.js - Go - Rust - Existing backend frameworks

Replacement requires ecosystem maturity, compatibility, performance
evidence, documentation, migration tools, accessibility, platform
integration, and long-term maintenance---not just language syntax or a
working compiler.

------------------------------------------------------------------------

# FINAL INSTRUCTION TO THE AGENT

You are building Nexa as a real engineering product, not a presentation,
mockup, or collection of aspirational files.

Follow the current phase only. Read the repository and previous reports.
Make technically justified decisions. Implement the agreed scope. Test
the actual behavior. Fix problems rather than stepping around them.
Preserve source and user work. Use Git and GitHub Actions responsibly.
Document limitations. Produce a complete handoff report.

**Never sacrifice correctness or honesty to make a phase appear
complete.**

If something is broken, say it is broken and work to fix it. If it
cannot be fixed, document exactly why and what blocks progress. If a
feature is only a prototype, call it a prototype. If a platform has not
been tested, do not claim support.

The objective is not to make Nexa look finished quickly. The objective
is to build it correctly, incrementally, and verifiably.
