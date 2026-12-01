/** What the backend tells the UI about itself and this computer. */
export interface AppInfo {
  version: string;
  commit: string;
  os: string; // "macos" | "windows" | "linux"
  home: string;
  archive_dir: string;
}

/** Used until the backend answers (and in a plain browser): macOS-style, like before. */
export const FALLBACK_INFO: AppInfo = { version: "", commit: "", os: "macos", home: "", archive_dir: "~/NEXUS_Archive" };

const sepOf = (p: string) => (p.includes("\\") && !p.includes("/") ? "\\" : "/");
const norm = (p: string, win: boolean) => (win ? p.replace(/\//g, "\\").toLowerCase() : p);

/**
 * Show a path the way people write it: the home folder becomes `~`. Works for `/Users/me/x`,
 * `/home/me/x` and `C:\Users\me\x` (case-insensitive and either slash on Windows, where
 * `C:\Users\Me` and `c:/users/me` are the same folder). Anything outside home is unchanged.
 */
export function tildePath(p: string, home: string): string {
  if (!home) return p.replace(/^\/Users\/[^/]+/, "~"); // before the backend answers
  const win = /^[A-Za-z]:[\\/]/.test(home);
  const h = home.replace(/[\\/]+$/, "");
  const np = norm(p, win), nh = norm(h, win);
  if (np === nh) return "~";
  const sep = win ? "\\" : "/";
  if (np.startsWith(nh + sep)) return "~" + sep + p.slice(h.length + 1).replace(/^[\\/]/, "");
  return p;
}

export function osName(os: string): string {
  return os === "windows" ? "Windows" : os === "macos" ? "macOS" : os === "linux" ? "Linux" : os;
}

/** "v0.1.0 · a5fe40b" (the commit is hidden for source builds that have no git). */
export function versionLabel(i: Pick<AppInfo, "version" | "commit">): string {
  if (!i.version) return "";
  return i.commit && i.commit !== "dev" ? `v${i.version} · ${i.commit}` : `v${i.version}`;
}

/** The file manager's name, for button hints: Finder, File Explorer, or the generic "file manager". */
export function fileManagerName(os: string): string {
  return os === "macos" ? "Finder" : os === "windows" ? "File Explorer" : "your file manager";
}
