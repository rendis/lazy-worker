// The order of two versions of Lazy Worker, apart from the view so a unit test reads it.

/**
 * Compares two versions as semantic versions: the numbers first, then a release before any of its betas
 * (`1.0.0` > `1.0.0-beta.46`), and betas by their numbers (`beta.10` > `beta.9`). Negative when `a` is older.
 */
export function compareVersions(a: string, b: string): number {
  const [mainA, preA = ""] = split(a);
  const [mainB, preB = ""] = split(b);
  for (let part = 0; part < 3; part++) {
    const difference = (mainA[part] || 0) - (mainB[part] || 0);
    if (difference) return Math.sign(difference);
  }
  if (preA === preB) return 0;
  if (!preA) return 1;
  if (!preB) return -1;
  const left = preA.split(".");
  const right = preB.split(".");
  for (let part = 0; part < Math.max(left.length, right.length); part++) {
    if (left[part] === undefined) return -1;
    if (right[part] === undefined) return 1;
    const [x, y] = [Number(left[part]), Number(right[part])];
    const order = Number.isInteger(x) && Number.isInteger(y) ? x - y : left[part].localeCompare(right[part]);
    if (order) return Math.sign(order);
  }
  return 0;
}

/** The numbers of a version and what follows its first `-`, without build metadata. */
function split(version: string): [number[], string?] {
  const plain = version.trim().split("+")[0];
  const dash = plain.indexOf("-");
  const main = (dash < 0 ? plain : plain.slice(0, dash)).split(".").map(Number);
  return dash < 0 ? [main] : [main, plain.slice(dash + 1)];
}
