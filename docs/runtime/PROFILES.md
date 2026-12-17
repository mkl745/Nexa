# Runtime profiles

ADR-0006 describes core, mobile, server, development and plugin profiles with
strict downward dependencies. The implemented native code today is the
header-oriented `runtime/nxr-core` support consumed by generated C. No Cargo
runtime packages or link-time profile feature graph exists; mobile/server/dev/
plugin are architectural targets, not selectable or verified profiles.

Do not infer modularity from the architecture diagram. The required evidence
(binary size and dependency inspection for unused optional modules) has not
been produced. Compiler runtime references are enumerated in
`docs/runtime/RUNTIME_API.md`.
