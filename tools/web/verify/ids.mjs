// NodeId serialization bridge for the 13D web verify host (13D-impl-4).
//
// The engine serializes the same committed-node identity two ways:
//   * semantics IR (`Display for NodeId`, A11Y §3.1): "context:1@0" —
//     `context:` prefix, frames `slot@key` joined by "/", frames absent
//     for the committed root ("context:root") or synthetic root
//     ("synthetic:root");
//   * scene / DisplayList (`node_id_str`): "1:0" — no prefix, frames
//     `slot:key` joined by "/", synthetic root spelled "synthetic_root".
//
// The proxy manager keys TextField native leaves by the DisplayList
// spelling (that is what the `present_native_leaf` command carries); the
// ARIA shadow layer sees only the semantics spelling. The verify host
// bridges them here so the proxy embodies the text_input semantic node.
// This is a host-side codec, not a design change — the artifact bytes are
// untouched (the semantics splice stays verbatim, ADR-0058 impl-4
// amendment item 1).
//
// Fail-closed: anything that is not exactly the expected grammar returns
// null (the caller treats that as "no proxy", never as a guess).

/** @param {unknown} id */
export function semanticsIdToSceneNodeId(id) {
  if (typeof id !== "string") return null;
  if (id === "synthetic:root") return "synthetic_root";
  if (!id.startsWith("context:")) return null;
  const rest = id.slice("context:".length);
  if (rest === "root" || rest.length === 0) return null; // empty path: unrepresentable
  const frames = rest.split("/");
  const out = [];
  for (const frame of frames) {
    const match = /^(0|[1-9][0-9]*)@(0|[1-9][0-9]*)$/.exec(frame);
    if (match === null) return null;
    out.push(`${match[1]}:${match[2]}`);
  }
  return out.join("/");
}
