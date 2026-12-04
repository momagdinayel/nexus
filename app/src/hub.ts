import type { Project } from "./types";
import { t, tp } from "./i18n";

export interface ProjectCard extends Project {
  branch: string | null; detached: boolean; remote: string | null; last_modified: number | null;
}
export interface RepeatedProject { name: string; paths: string[] }
export type Opener = "vscode" | "intellij" | "terminal" | "file_manager";

/** "today", "3 days ago", "5 months ago", "unknown". `now` is in unix seconds. */
/** "changed 3 days ago" / "change date unknown": a full phrase, so a missing date reads naturally. */
export function changedLabel(modified: number | null, now: number): string {
  return modified == null ? t("change date unknown") : t("changed {when}", { when: agoLabel(modified, now) });
}

export function agoLabel(modified: number | null, now: number): string {
  if (modified == null) return t("unknown");
  const days = Math.floor((now - modified) / 86400);
  if (days < 1) return t("today"); // also covers files dated slightly in the future
  if (days === 1) return t("yesterday");
  if (days < 60) return tp("{n} day ago|{n} days ago", days);
  if (days < 730) return tp("{n} month ago|{n} months ago", Math.floor(days / 30));
  return tp("{n} year ago|{n} years ago", Math.floor(days / 365));
}

/** Most recently touched first; projects with no known date go last. Stable on ties (by name). */
export function sortProjects(list: ProjectCard[]): ProjectCard[] {
  return [...list].sort((a, b) => (b.last_modified ?? -1) - (a.last_modified ?? -1) || a.name.localeCompare(b.name));
}

/** What to show for the git state: branch, "detached HEAD", or "not under git". */
export function gitLabel(p: ProjectCard): string {
  if (!p.has_git) return t("not under git");
  if (p.branch) return p.branch;
  return p.detached ? t("detached HEAD") : t("git (branch unknown)");
}

/** Which repeated-project groups does this project belong to (by exact path)? */
export function repeatsOf(p: ProjectCard, repeated: RepeatedProject[]): RepeatedProject | undefined {
  return repeated.find((r) => r.paths.includes(p.path));
}
