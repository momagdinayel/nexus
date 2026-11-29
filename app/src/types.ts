export interface DupeGroup { hash: string; size: number; paths: string[]; wasted_bytes: number; noise: boolean }
export interface DupeReport {
  groups: DupeGroup[]; files_considered: number;
  partial_hashed: number; full_hashed: number; unreadable: string[];
}
export interface SimilarGroup { kind: "VersionedName" | "ArchiveBesideFolder"; base: string; paths: string[] }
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
export interface Journal { batch_id: string; created_at: number; moves: PlannedMove[]; undone: boolean }
export interface ScanReport {
  duplicate_folders: FolderPair[]; roots: string[];
  files_scanned: number; walk_ms: number; hash_ms: number;
  duplicates: DupeReport; similar: SimilarGroup[]; projects: Project[];
  secret_name_warnings: SecretWarning[];
}
export type Phase = "idle" | "walking" | "hashing_quick" | "hashing_full" | "analyzing" | "done";
export interface Progress {
  phase: Phase; files_found: number; done: number; total: number;
  bytes_done: number; bytes_total: number; cancelled: boolean;
}
