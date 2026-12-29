// Read-only report. Only fixed labels and numbers from Actions reach the summary or annotations.
import { appendFileSync } from "node:fs";

const limit = 10;
const native = ["check-linux", "check-windows", "check-macos"];
const seconds = item => (Date.parse(item.completed_at) - Date.parse(item.started_at)) / 1000;

export function compare(current, history) {
  const sample = history.slice(0, limit).sort((a, b) => a - b);
  const count = sample.length;
  if (count < 3) return { count, slow: false };
  const mid = Math.floor(count / 2);
  const median = count % 2 ? sample[mid] : (sample[mid - 1] + sample[mid]) / 2;
  return { count, median, slow: current >= median * 1.3 && current - median >= 30 };
}

export function measurements(job, log = "") {
  const rows = [];
  if (job.conclusion !== "success") return rows;
  const steps = job.steps.filter(step => step.conclusion === "success");
  const add = (phase, time, cache = "") => {
    if (!Number.isFinite(time) || time < 0) return;
    const key = [job.name, ...job.labels, phase, cache].join("|");
    rows.push({ key, job: job.name, id: job.id, phase, cache, time });
  };
  const step = (name, phase, cache) => {
    const found = steps.find(s => s.name === name || s.name.startsWith(name + " "));
    if (found) add(phase, seconds(found), cache);
  };
  if (job.name === "web") {
    const build = job.steps.find(s => s.name === "Run npm exec -- vite build");
    add(build?.conclusion === "success" ? "Total (web only)" : "Total", seconds(job));
    step("Run npm ci", "Install");
    step("Run npm run check", "Type and project checks");
    step("Run npm exec -- vite build", "Frontend build");
    step("Run npm run test:web", "Web tests");
    step("Run npm run site:build", "Site");
  } else if (job.name === "audit") {
    add("Total", seconds(job));
  } else if (native.includes(job.name)) {
    const cache = /Restored from cache key "v0-rust-.*" full match: true/.test(log) ? "warm"
      : /No cache found\.|Restored from cache key "v0-rust-.*" full match: false/.test(log) ? "cold" : "unknown";
    // Only setup and Clippy pay for building the helpers on a miss. Tests reuse them either way.
    const setupCache = job.name === "check-macos" && cache !== "unknown" && /Cache hit for: macos-binaries-/.test(log)
      ? `${cache} + helpers` : cache;
    add("Total", seconds(job), setupCache);
    step("Run ./.github/actions/macos-build", "Setup", setupCache);
    step("Run npm ci", "Install");
    step("Run npm exec -- vite build", "Frontend build");
    step("Run cargo clippy", "Clippy", setupCache);
    step("Run cargo check", "Release verifier", cache);
    step("Run ./.github/actions/linux-deps", "Ubuntu dependencies", /Cache hit for: apt-/.test(log) ? "warm" : log ? "cold" : "unknown");
    const builds = [...log.matchAll(/Finished `test` profile [^\n]* in (?:(\d+)m )?([\d.]+)s/g)];
    if (builds.length) add("Compile", builds.reduce((sum, m) => sum + Number(m[1] || 0) * 60 + Number(m[2]), 0), cache);
    const tests = [...log.matchAll(/test result: ok\.[^\n]*finished in ([\d.]+)s/g)];
    if (tests.length) add("Rust tests", tests.reduce((sum, match) => sum + Number(match[1]), 0));
  }
  return rows;
}

async function report() {
  const { GITHUB_REPOSITORY: repo, GH_TOKEN: token, RUN_ID: id, GITHUB_STEP_SUMMARY: summary } = process.env;
  if (!/^\d+$/.test(id) || !repo || !token) throw new Error("Missing repository, token or numeric Check run ID.");
  const base = `https://github.com/${repo}/actions/runs`;
  async function get(path, log = false) {
    const response = await fetch(`https://api.github.com/repos/${repo}/actions/${path}`, {
      headers: { Authorization: `Bearer ${token}` }, signal: AbortSignal.timeout(15000),
    });
    if (!response.ok) throw new Error(`GitHub Actions returned ${response.status}`);
    if (!log) return response.json();
    // A PR can print arbitrarily large logs. Bound the read and never copy log text into the report.
    const chunks = [];
    let bytes = 0;
    for await (const chunk of response.body) {
      bytes += chunk.length;
      if (bytes > 8 * 1024 * 1024) return "";
      chunks.push(chunk);
    }
    return Buffer.concat(chunks).toString();
  }
  const run = await get("runs/" + id);
  if (run.path !== ".github/workflows/check.yml" || run.status !== "completed") throw new Error("Expected a completed Check run.");

  async function read(runId, wanted) {
    const { jobs } = await get(`runs/${runId}/jobs?per_page=100`);
    const selected = jobs.filter(job => job.conclusion === "success" && wanted.has(job.name));
    const rows = await Promise.all(selected.map(async job => {
      const log = native.includes(job.name) ? await get(`jobs/${job.id}/logs`, true).catch(() => "") : "";
      return measurements(job, log);
    }));
    return rows.flat();
  }

  const current = await read(id, new Set(["web", "audit", ...native]));
  const history = new Map(current.map(row => [row.key, []]));
  const { workflow_runs: runs } = await get(`workflows/check.yml/runs?status=success&per_page=30&created=${encodeURIComponent("<" + run.created_at)}`);
  for (const previous of runs) {
    const wanted = new Set(current.filter(row => row.cache !== "unknown" && history.get(row.key).length < limit).map(row => row.job));
    if (!wanted.size) break;
    const rows = await read(previous.id, wanted);
    for (const row of rows) {
      if (row.cache !== "unknown") history.get(row.key)?.push(row.time);
    }
  }

  const format = n => Math.round(n * 10) / 10 + " s";
  const lines = [`## [Check #${run.run_number}](${base}/${id})`, "", "Only successful jobs are measured.", "",
    "| Job | Phase | Cache | Current | Median | Samples | Result |",
    "| --- | --- | --- | ---: | ---: | ---: | --- |"];
  for (const row of current) {
    const { job, phase, cache, time } = row;
    const { median, count, slow } = compare(time, history.get(row.key));
    const url = `${base}/${id}/job/${row.id}`;
    const status = slow ? "Slow" : cache === "unknown" ? "No cache data" : count < 3 ? "Insufficient history" : "OK";
    lines.push(`| [${job}](${url}) | ${phase} | ${cache || "—"} | ${format(time)} | ${median == null ? "—" : format(median)} | ${count} | ${status} |`);
    if (slow) console.log(`::warning title=Slow ${job}::${phase} took ${format(time)}, median ${format(median)}. ${url}`);
  }
  lines.push("", "Warnings require at least three samples, a 30% increase and 30 extra seconds. Unknown cache states are excluded.", "");
  if (summary) appendFileSync(summary, lines.join("\n"));
  else console.log(lines.join("\n"));
}

if (import.meta.main) await report();
