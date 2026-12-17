// Node.js integration test for the N-API addon over libmathkit.
//
// Run after `examples/interop/mathkit/run.sh build`:
//   LD_LIBRARY_PATH=build node examples/interop/mathkit/js/test_mathkit.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const addon = require(process.env.MATHKIT_ADDON ?? path.join(here, "..", "build", "mathkit.node"));

assert.equal(addon.add(2, 3), 5);

assert.throws(
    () => addon.add(2147483647, 1),
    (err) => {
        assert.equal(err.code, "overflow");
        assert.equal(err.status, 2);
        return true;
    }
);

const scaled = addon.scale({ x: 1.5, y: -2.0 }, 4.0);
assert.equal(scaled.x, 6);
assert.equal(scaled.y, -8);

assert.equal(addon.checksum(Buffer.from([1, 2, 3, 4])), 2282810);

const session = addon.sessionOpen("math");
const stats = addon.sessionStats(session);
assert.equal(stats.calls, 0);
addon.sessionClose(session);
assert.throws(() => addon.sessionStats(session), /already closed/);

console.log("node: ok");
