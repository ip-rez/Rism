/** `a` is a later version than `b` ("1.10.0" > "1.9.2"); a missing part counts as 0. A
 *  pre-release label after a "-" ranks between builds of its own core numbers and the next
 *  version ("1.1.0-beta.1" > "1.0.9", "1.1.0" > "1.1.0-beta.1"), so the beta line reads as
 *  newer than everything of the ended 1.3.4 line and a final 1.1.0 outranks its betas. */
export function versionNewer(a: string, b: string): boolean {
  const parse = (v: string) => {
    const dash = v.indexOf("-");
    return {
      core: (dash === -1 ? v : v.slice(0, dash)).split(".").map((n) => Number.parseInt(n, 10) || 0),
      pre: dash === -1 ? 1 : 0,
    };
  };
  const x = parse(a);
  const y = parse(b);
  for (let i = 0; i < Math.max(x.core.length, y.core.length); i++) {
    const d = (x.core[i] ?? 0) - (y.core[i] ?? 0);
    if (d) return d > 0;
  }
  return x.pre > y.pre;
}
