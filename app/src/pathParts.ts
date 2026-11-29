/** Split a path into the filename and its folder. Handles both / and \ separators. */
export function splitPath(p: string): { name: string; dir: string } {
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  if (i < 0) return { name: p, dir: "" };
  return { name: p.slice(i + 1), dir: p.slice(0, i) || p.slice(0, i + 1) };
}

/**
 * Shorten a folder path to roughly `max` characters by dropping segments from the MIDDLE,
 * never from the end: the nearest parent folders (and the root they hang from) are what tell
 * two copies apart. The full path is always available in the tooltip.
 */
export function shortenDir(dir: string, max = 56): string {
  if (dir.length <= max) return dir;
  const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
  const parts = dir.split(sep);
  if (parts.length <= 2) return dir;
  const head = parts[0] === "" && parts.length > 2 ? `${sep}${parts[1]}` : parts[0];
  const skip = parts[0] === "" && parts.length > 2 ? 2 : 1;
  const tail: string[] = [];
  let len = head.length + 2; // room for the "…" joiner
  for (let k = parts.length - 1; k >= skip; k--) {
    const add = parts[k].length + 1;
    if (tail.length > 0 && len + add > max) break;
    tail.unshift(parts[k]);
    len += add;
  }
  if (tail.length === parts.length - skip) return dir; // nothing was dropped
  return `${head}${sep}…${sep}${tail.join(sep)}`;
}
