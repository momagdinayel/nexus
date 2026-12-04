import type { DupeGroup, Project } from "./types";
import { N_ } from "./i18n";

export type KeepRule = "oldest" | "shortest" | "project";

export const KEEP_RULES: { id: KeepRule; label: string; hint: string }[] = [
  { id: "oldest", label: N_("Keep the oldest copy"), hint: N_("By modified time. Copying can reset dates, so check the preview.") },
  { id: "shortest", label: N_("Keep the shortest path"), hint: N_("Usually the copy closest to the top of a folder tree.") },
  { id: "project", label: N_("Keep the copy inside a project"), hint: N_("Only when exactly one copy sits inside a project folder.") },
];

export interface KeepContext {
  mtimes: Map<string, number>; // path -> modified time (unix seconds); missing = unknown
  projects: Project[];
}

/** The smallest number in a list, by a loop. `Math.min(...list)` throws once the list has ~100,000 entries. */
function lowest(list: number[]): number {
  let m = Infinity;
  for (const n of list) if (n < m) m = n;
  return m;
}

const insideDir = (p: string, dir: string) => p === dir || p.startsWith(dir + "/") || p.startsWith(dir + "\\");

/**
 * The one copy a rule says to keep, or null when the rule cannot name a single clear winner
 * (a tie, or missing information). NEXUS never guesses: a null group is left for the user.
 */
export function chooseKeeper(rule: KeepRule, g: DupeGroup, ctx: KeepContext): string | null {
  const only = (winners: string[]) => (winners.length === 1 ? winners[0] : null);

  if (rule === "shortest") {
    const min = lowest(g.paths.map((p) => p.length));
    return only(g.paths.filter((p) => p.length === min));
  }

  if (rule === "oldest") {
    const times = g.paths.map((p) => ctx.mtimes.get(p));
    if (times.some((t) => t === undefined)) return null; // an unknown date could be the oldest
    const min = lowest(times as number[]);
    return only(g.paths.filter((p) => ctx.mtimes.get(p) === min));
  }

  return only(g.paths.filter((p) => ctx.projects.some((pr) => insideDir(p, pr.path))));
}

export interface KeepResult {
  keepers: Map<string, string>; // group hash -> kept path
  skipped: number; // groups the rule could not decide
}

export function planKeepRule(rule: KeepRule, groups: DupeGroup[], ctx: KeepContext): KeepResult {
  const keepers = new Map<string, string>();
  let skipped = 0;
  for (const g of groups) {
    const k = chooseKeeper(rule, g, ctx);
    if (k) keepers.set(g.hash, k);
    else skipped++;
  }
  return { keepers, skipped };
}
