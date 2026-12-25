#!/usr/bin/env python3
"""Generate a deterministic CycloneDX SBOM from `cargo metadata` (Phase 12B).

Honest scope: components are exactly the packages Cargo resolves for this
workspace under the committed Cargo.lock (workspace members + vendored path
dependencies; the workspace has zero registry-sourced crates). License
strings are emitted verbatim as CycloneDX license expressions. Output is
sorted by package URL so two runs over the same lockfile are byte-identical.

Usage: sbom_from_metadata.py [--out PATH] [--manifest-path PATH]
Requires: cargo on PATH (run with --locked semantics via metadata; the
caller is responsible for --offline where applicable).
"""

import argparse
import json
import subprocess
import sys


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="sbom.cdx.json")
    parser.add_argument("--manifest-path", default="Cargo.toml")
    args = parser.parse_args()

    proc = subprocess.run(
        [
            "cargo",
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--manifest-path",
            args.manifest_path,
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        print("cargo metadata failed:", proc.stderr, file=sys.stderr)
        return 1
    meta = json.loads(proc.stdout)
    workspace_ids = set(meta.get("workspace_members", []))

    components = []
    for pkg in meta.get("packages", []):
        name, version = pkg["name"], pkg["version"]
        component = {
            "type": "library" if pkg["id"] in workspace_ids else "library",
            "bom-ref": f"pkg:cargo/{name}@{version}",
            "name": name,
            "version": version,
            "purl": f"pkg:cargo/{name}@{version}",
            "scope": "required",
        }
        if pkg["id"] in workspace_ids:
            component["type"] = "application"
        license_expr = (pkg.get("license") or "").strip()
        if license_expr:
            component["licenses"] = [{"expression": license_expr}]
        components.append(component)
    components.sort(key=lambda c: c["bom-ref"])

    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "tools": [{"name": "nexa-sbom-from-metadata", "version": "1"}],
            "component": {
                "type": "application",
                "bom-ref": "pkg:cargo/nexa@0.1.0",
                "name": "nexa",
                "version": "0.1.0",
            },
        },
        "components": components,
    }
    text = json.dumps(sbom, indent=2, sort_keys=True) + "\n"
    with open(args.out, "w", encoding="utf-8") as fh:
        fh.write(text)
    print(f"wrote {args.out} with {len(components)} components")
    return 0


if __name__ == "__main__":
    sys.exit(main())
