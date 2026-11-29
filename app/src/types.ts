export interface DupeGroup { hash: string; size: number; paths: string[]; wasted_bytes: number }
export interface DupeReport {
  groups: DupeGroup[]; files_considered: number;
  partial_hashed: number; full_hashed: number; unreadable: string[];
}
export interface SimilarGroup { kind: "VersionedName" | "ArchiveBesideFolder"; base: string; paths: string[] }
export interface Project { name: string; path: string; stack: string[]; has_git: boolean }
export interface SecretWarning { path: string; reason: string }
export interface ScanReport {
  files_scanned: number; walk_ms: number; hash_ms: number;
  duplicates: DupeReport; similar: SimilarGroup[]; projects: Project[];
  secret_name_warnings: SecretWarning[];
}
