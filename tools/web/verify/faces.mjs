// Face loading for the 13D web renderer (13D-impl-2, ADR-0060 amendment §1).
//
// The frame artifact ships the bundled faces (base64) and their SHA-256.
// Before the painter draws any text, this module:
//   1. decodes every face's bytes;
//   2. byte-verifies each with Web Crypto (`subtle.digest("SHA-256", …)`)
//      against the manifest digest the engine emitted;
//   3. registers one `FontFace` per face with `document.fonts`;
//   4. reports the count for CI observability (`window.__nxa_faces_loaded`).
//
// ANY failure (malformed manifest, digest mismatch, decode failure, load
// failure) is a hard diagnostic and the frame is refused (10.5i posture) —
// never a per-node substitution, never a fallback to system fonts.

const hex = (buffer) =>
  Array.from(new Uint8Array(buffer))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");

function base64ToBytes(base64) {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export function parseFacesManifest(artifact) {
  const faces = artifact?.faces;
  if (!Array.isArray(faces) || faces.length !== 10) {
    throw new Error("[structural-error] artifact faces manifest is missing or not 10 entries");
  }
  for (let index = 0; index < faces.length; index++) {
    const entry = faces[index];
    if (
      typeof entry !== "object" ||
      entry === null ||
      entry.index !== index ||
      typeof entry.slot !== "string" ||
      typeof entry.weight !== "number" ||
      typeof entry.sha256 !== "string" ||
      !/^[0-9a-f]{64}$/.test(entry.sha256) ||
      typeof entry.family !== "string" ||
      entry.family.length === 0 ||
      typeof entry.bytes !== "string" ||
      entry.bytes.length === 0
    ) {
      throw new Error(`[structural-error] faces[${index}] is malformed`);
    }
  }
  if (typeof artifact.faces_license !== "string" || artifact.faces_license.length === 0) {
    throw new Error("[structural-error] artifact carries no faces_license");
  }
  return faces;
}

/**
 * Load and verify every face in the artifact; returns the count registered.
 * Throws [faces] diagnostics on any failure — the caller refuses the frame.
 */
export async function loadArtifactFaces(artifact) {
  const faces = parseFacesManifest(artifact);
  if (typeof document === "undefined" || !document.fonts) {
    throw new Error("[faces] document.fonts is unavailable in this host");
  }
  const subtle = globalThis.crypto?.subtle;
  if (!subtle) {
    throw new Error("[faces] Web Crypto (crypto.subtle) is unavailable in this host");
  }
  let loaded = 0;
  for (const entry of faces) {
    let bytes;
    try {
      bytes = base64ToBytes(entry.bytes);
    } catch {
      throw new Error(`[faces] faces[${entry.index}] is not decodable base64`);
    }
    const digest = hex(await subtle.digest("SHA-256", bytes));
    if (digest !== entry.sha256) {
      throw new Error(
        `[faces] faces[${entry.index}] SHA-256 mismatch (manifest ${entry.sha256.slice(0, 12)}…, computed ${digest.slice(0, 12)}…)`,
      );
    }
    try {
      const face = new FontFace(entry.family, bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength), {
        weight: String(entry.weight),
        style: "normal",
        display: "block",
      });
      document.fonts.add(face);
      await face.load();
    } catch (error) {
      throw new Error(`[faces] faces[${entry.index}] failed to load: ${error && error.message ? error.message : error}`);
    }
    loaded += 1;
  }
  return loaded;
}
