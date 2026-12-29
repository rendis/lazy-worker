// Only existing string values can change on the fast path. Keep keys, order and all other TypeScript verbatim.
import { execFileSync } from "node:child_process";

const messages = "src/i18n/messages.ts";
const git = (root, ...args) => execFileSync("git", args, {
  cwd: root, encoding: "utf8", maxBuffer: 8 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"],
});

function structure(root, revision) {
  return git(root, "show", revision + ":" + messages)
    .replace(/^(    \w+: )"(?:[^"\\\r\n]|\\.)*",$/gm, '$1"",');
}

export function needsNative(root, base, head = "HEAD") {
  if (!base) return true;
  try {
    const paths = git(root, "diff", "--no-renames", "--name-only", "-z", base, head, "--")
      .split("\0").filter(Boolean);
    if (paths.some(path => path !== messages && !/^(?:[^/]+\.md|docs\/.+\.md|docs\/images\/.+|src\/assets\/help\/[^/]+\.webp)$/.test(path))) return true;
    return paths.includes(messages) && structure(root, base) !== structure(root, head);
  } catch {
    // Shallow checkout, missing translation file or an unreadable diff.
    return true;
  }
}

if (import.meta.main) {
  const { BASE, GITHUB_EVENT_NAME, GITHUB_REF } = process.env;
  const full = GITHUB_EVENT_NAME === "workflow_dispatch" || GITHUB_REF.startsWith("refs/heads/ci-packages-");
  console.log("native=" + (full || needsNative(process.cwd(), BASE)));
}
