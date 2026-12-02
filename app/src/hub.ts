import type { Project } from "./types";

export interface ProjectCard extends Project {
  branch: string | null; detached: boolean; remote: string | null; last_modified: number | null;
}
export interface RepeatedProject { name: string; paths: string[] }
export type Opener = "vscode" | "intellij" | "terminal" | "file_manager";

/** "today", "3 days ago", "5 months ago", "unknown". `now` is in unix seconds. */
/** "changed 3 days ago" / "change date unknown": a full phrase, so a missing date reads naturally. */
export function changedLabel(modified: number | null, now: number): string {
  return modified == null ? "change date unknown" : `changed ${agoLabel(modified, now)}`;
}

export function agoLabel(modified: number | null, now: number): string {
  if (modified == null) return "unknown";
  const days = Math.floor((now - modified) / 86400);
  if (days < 1) return "today"; // also covers files dated slightly in the future
  if (days === 1) return "yesterday";
  if (days < 60) return `${days} days ago`;
  if (days < 730) return `${Math.floor(days / 30)} months ago`;
  return `${Math.floor(days / 365)} years ago`;
}

/** Most recently touched first; projects with no known date go last. Stable on ties (by name). */
export function sortProjects(list: ProjectCard[]): ProjectCard[] {
  return [...list].sort((a, b) => (b.last_modified ?? -1) - (a.last_modified ?? -1) || a.name.localeCompare(b.name));
}

/** What to show for the git state: branch, "detached HEAD", or "not under git". */
export function gitLabel(p: ProjectCard): string {
  if (!p.has_git) return "not under git";
  if (p.branch) return p.branch;
  return p.detached ? "detached HEAD" : "git (branch unknown)";
}

/** Which repeated-project groups does this project belong to (by exact path)? */
export function repeatsOf(p: ProjectCard, repeated: RepeatedProject[]): RepeatedProject | undefined {
  return repeated.find((r) => r.paths.includes(p.path));
}
