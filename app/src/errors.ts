export type Action = "scan" | "preview" | "archive" | "undo";

// What is true about the user's files after a failure of each kind. An archive can fail
// part-way (a batch moves file by file), so it must never claim "nothing moved".
const SAFETY: Record<Action, string> = {
  scan: "Nothing was changed.",
  preview: "Nothing was moved.",
  archive: "Some files may already have moved. Open History to see what moved; every move can be undone.",
  undo: "Files that were not restored are still safe in the archive.",
};

// Backend sentences that are already written for people. Shown as they are.
const PLAIN = [
  /^Choose at least one folder/i,
  /^A scan is already running/i,
  /^Not a readable folder/i,
  /^Not a folder/i,
  /^Nothing valid to move/i,
  /^File no longer exists/i,
  /^Fix the rule problems first/i,
];

// Order matters: the first match wins, so specific causes go before generic ones
// (a "no such batch: No such file…" error must not be read as a missing user file).
const CAUSES: { test: RegExp; text: (a: Action) => string }[] = [
  {
    test: /invalid batch id|no such batch/i,
    text: () => "That History entry could not be found. It may have been removed from the archive folder.",
  },
  {
    test: /permission denied|operation not permitted|os error (1|13)\b|access is denied/i,
    text: () => "NEXUS is not allowed to read or change one of these files or folders. Check the folder's permissions (on a Mac: System Settings → Privacy & Security → Files and Folders / Full Disk Access).",
  },
  {
    test: /no such file|not found|os error 2\b|cannot find the (file|path)|file no longer exists|archived copy is missing/i,
    text: (a) => a === "undo"
      ? "A file NEXUS needs is missing: it was moved or removed outside NEXUS."
      : "A file or folder was moved or removed after the scan. Scan again to refresh the list.",
  },
  {
    test: /no space left|disk full|os error 28\b|not enough space/i,
    text: () => "The disk is full, so NEXUS could not finish copying. Free some space and try again.",
  },
  {
    test: /already exists|os error 17\b/i,
    text: () => "A file with the same name is already in that place, and NEXUS never overwrites anything.",
  },
  {
    test: /copy verification failed/i,
    text: () => "A copy did not match its original, so NEXUS kept the original where it was.",
  },
  {
    test: /read-only file system|os error 30\b/i,
    text: () => "That location is read-only, so files cannot be moved there.",
  },
];

const HEADLINE: Record<Action, string> = {
  scan: "The scan could not finish.",
  preview: "Could not prepare the preview.",
  archive: "The move could not finish.",
  undo: "The undo could not finish.",
};

/**
 * Turn whatever the backend threw into: what happened, what is safe, what to do.
 * Unknown errors keep the original text after the explanation, so nothing is hidden.
 */
export function explainError(e: unknown, action: Action): string {
  const raw = (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "").trim();
  const safety = SAFETY[action];

  if (PLAIN.some((re) => re.test(raw))) {
    return /[.!?]$/.test(raw) ? `${raw} ${safety}` : `${raw}. ${safety}`;
  }
  const cause = CAUSES.find((c) => c.test.test(raw));
  if (cause) return `${HEADLINE[action]} ${cause.text(action)} ${safety}`;

  return `${HEADLINE[action]} ${safety}${raw ? ` Details: ${raw}` : ""}`;
}
