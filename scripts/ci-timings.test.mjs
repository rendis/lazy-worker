import assert from "node:assert/strict";
import test from "node:test";
import { compare, measurements } from "./ci-timings.mjs";

test("only the ten newest comparable samples set the median", () => {
  assert.deepEqual(compare(475, [33, 34, 38, 47, 38, 35]), { count: 6, median: 36.5, slow: true });
  assert.deepEqual(compare(130, [100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 1]), { count: 10, median: 100, slow: true });
  assert.equal(compare(600, [30, 30]).slow, false);
  assert.equal(compare(59, [30, 30, 30]).slow, false);
  assert.equal(compare(240, [200, 200, 200]).slow, false);
});

const step = { conclusion: "success", started_at: "2026-01-01T01:00:00Z", completed_at: "2026-01-01T01:00:33Z" };
const linux = { ...step, name: "check-linux", labels: ["ubuntu-26.04"], steps: [{ ...step, name: "Run ./.github/actions/linux-deps" }] };

test("split compilation and tests without another build, and keep independent cache states", () => {
  const log = 'Restored from cache key "v0-rust-check-linux-key" full match: true.\n' +
    "Finished `test` profile [unoptimized] target(s) in 1m 05s\n" +
    "test result: ok. 5 passed; 0 failed; finished in 53.11s";
  const rows = measurements(linux, log);
  assert.deepEqual(rows.map(row => [row.phase, row.time, row.cache]), [
    ["Total", 33, "warm"], ["Ubuntu dependencies", 33, "cold"], ["Compile", 65, "warm"], ["Rust tests", 53.11, ""],
  ]);
  const cold = measurements(linux, "No cache found.\nCache hit for: apt-26.04-key");
  assert.notEqual(cold[0].key, rows[0].key);
  assert.notEqual(cold[1].key, rows[1].key);
  assert.equal(measurements(linux)[0].cache, "unknown");
  assert.deepEqual(measurements({ ...linux, conclusion: "skipped" }, log), []);
});

test("the web-only build has its own baseline", () => {
  const web = { ...linux, name: "web", steps: [] };
  const quick = { ...web, steps: [{ ...step, name: "Run npm exec -- vite build" }] };
  assert.notEqual(measurements(web)[0].key, measurements(quick)[0].key);
});
