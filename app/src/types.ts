export interface DupeGroup { hash: string; size: number; paths: string[]; wasted_bytes: number; noise: boolean }
export interface DupeReport {
  groups: DupeGroup[]; files_considered: number;
  partial_hashed: number; full_hashed: number; unreadable: string[];
}
export interface SimilarGroup { kind: "VersionedName" | "ArchiveBesideFolder" | "NearName"; base: string; paths: string[] }
export interface Project { name: string; path: string; stack: string[]; has_git: boolean }
export interface SecretWarning { path: string; reason: string }
export interface FolderPair {
  a: string; b: string; matched_files: number; files_a: number; files_b: number;
  similarity: number; shared_bytes: number;
}
export interface PlannedMove { from: string; to: string; size: number }
export interface Rejected { path: string; reason: string }
export interface ArchivePlan { batch_id: string; moves: PlannedMove[]; rejected: Rejected[]; total_bytes: number }
export interface ExecResult { batch_id: string; moved: number; failed: Rejected[] }
export interface UndoResult { restored: number; failed: Rejected[] }
// `moves` is what is still in the archive (it shrinks on undo); `moved` is everything the batch
// moved, kept for History. Journals from before `moved` existed do not have it.
export interface Journal { batch_id: string; created_at: number; moves: PlannedMove[]; moved?: PlannedMove[]; undone: boolean; label?: string | null }
export const journalFiles = (j: Journal): PlannedMove[] => (j.moved && j.moved.length > 0 ? j.moved : j.moves);
export interface Skipped { path: string; reason: string }
export interface ScanReport {
  duplicate_folders: FolderPair[]; roots: string[]; skipped: Skipped[];
  files_scanned: number; walk_ms: number; hash_ms: number;
  duplicates: DupeReport; similar: SimilarGroup[]; projects: import("./hub").ProjectCard[]; repeated_projects: import("./hub").RepeatedProject[];
  secret_name_warnings: SecretWarning[]; protected_left_out?: number;
  changes: import("./everyday").ChangeReport;
  biggest_folders: import("./everyday").FolderSize[];
  disk: import("./everyday").DiskStatus;
}
export type Phase = "idle" | "walking" | "hashing_quick" | "hashing_full" | "analyzing" | "done";
export interface Progress {
  phase: Phase; files_found: number; done: number; total: number;
  bytes_done: number; bytes_total: number; cancelled: boolean;
}
export interface Rule {
  name: string; enabled: boolean; watch: string;
  extensions: string[]; name_contains: string[];
  older_than_days: number | null; min_size_mb: number | null; move_to: string;
}
export interface RulesState { rules: Rule[]; error: string | null }
export interface RuleMove { rule: string; from: string; to: string; size: number }
export interface RulePlan {
  batch_id: string; moves: RuleMove[]; skipped: Rejected[]; rule_errors: string[]; total_bytes: number;
}
export interface MonitorStatus {
  pending: number; pending_bytes: number; watching: string[]; problems: string[]; checks: number;
}
