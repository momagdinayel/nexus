//! NEXUS core.
//!
//! Scanning (walk, dupes, similar, projects, secrets) is strictly read-only.
//! The only code that touches user files is `archive`: it never deletes, only moves
//! files into an archive folder after an explicit plan, with a journal for undo.

pub mod archive;
pub mod cache;
pub mod control;
pub mod dupes;
pub mod folders;
pub mod backup;
pub mod compare;
pub mod disk;
pub mod find;
pub mod hub;
pub mod images;
pub mod leaks;
pub mod settings;
pub mod packs;
pub mod pins;
pub mod profiles;
pub mod snapshot;
pub mod updates;
pub mod verify;
pub mod monitor;
pub mod noise;
pub mod platform;
pub mod projects;
pub mod rebuildable;
pub mod rules;
pub mod secrets;
pub mod similar;
pub mod tidy;
pub mod walk;

pub use cache::HashCache;
pub use control::{Cancelled, Phase, Progress, ScanControl};
pub use dupes::{find_duplicates, find_duplicates_with, DupeGroup, DupeReport};
pub use projects::{find_projects, Project};
pub use secrets::{find_secret_names, secret_reason, SecretWarning};
pub use similar::{find_similar, SimilarGroup, SimilarKind};
pub use walk::{file_identity, unlistable_reason, walk, walk_with, FileEntry, ScanOptions, Skipped, WalkResult};
pub use archive::{
    archive_overview, archive_summary, search_archived, ArchivedHit, MAX_ARCHIVED_HITS, BatchInfo, execute_archive, execute_archive_labeled, ArchiveSummary, list_batches, plan_archive, undo_batch, undo_file, ArchivePlan, ExecResult, Journal,
    PlannedMove, Rejected, UndoResult,
};
pub use folders::{find_duplicate_folders, FolderPair};
pub use noise::is_noise;
pub use platform::{
    canonical_or_self, canonicalize, data_dir, home_from, default_archive_dir, default_cache_path, home_dir,
    busy_code, is_busy_error, is_cloud_placeholder, is_hidden_or_system, replace_file, retry_if_busy, retry_while, path_starts_with, path_strip_prefix, reveal_in_file_manager,
    strip_verbatim_str, is_closed_pipe_message,
};
pub use rules::{
    example_rules, execute_rule_plan, expand_home, list_watched_files, load_rules, now_unix, parse_rules, plan_rules,
    rules_file_path, save_rules, Rule, RuleMove, RulePlan, RuleSet,
};
pub use monitor::{check_now, Monitor, MonitorStatus};
pub use rebuildable::{find_rebuildable, Kind as RebuildableKind, Rebuildable, RebuildableReport};
pub use tidy::{find_tidy, tidy_headline, TidyItem, TidyKind, TidyReport, MAX_ITEMS as MAX_TIDY_ITEMS};
pub use verify::{verify_copy, headline as verify_headline, Difference, VerifyReport, MAX_LISTED};

#[doc(hidden)]
pub mod __testing {
    pub use crate::archive::{copy_verify_remove, copy_verify_remove_with, MoveIo};
}
pub use hub::{
    check_changes, hygiene_all, unpushed_commits, unusual_repos, Hygiene, find_repeated_projects, parse_opener, plan_open, project_last_modified,
    read_git_info, repo_config_is_safe, run_open, run_open_checked, strip_credentials, Changes, GitInfo, OpenCommand,
    Opener, RepeatedProject,
};
pub use compare::{compare_files, Comparison, DiffLine, SideInfo};
pub use disk::{biggest_folders, disk_map, treemap_layout, DiskMap, MapEntry, Rect, MAX_MAP_ENTRIES, disk_level, disk_menu_text, disk_status, DiskLevel, DiskStatus, FolderSize};
pub use find::{recent_files, recent_files_in, search_files, search_projects, Hit};
pub use packs::{add_pack, downloads_pack_ids, list_packs, PackInfo};
pub use pins::{add_pin, load_pins, pins_file, remove_pin, save_pins, Pins, MAX_PINS};
pub use snapshot::{diff_snapshots, load_snapshot, record_scan, save_snapshot, snapshot_file, take_snapshot, ChangeReport, FolderGrowth, Snapshot};
pub use updates::{check_for_update, interpret, open_releases_command, is_newer, parse_version, UpdateInfo, LATEST_RELEASE_API, RELEASES_PAGE};
pub use leaks::{scan_project_for_secrets, Finding, LeakReport, MAX_FINDINGS};
pub use settings::{load_settings, save_settings, update_settings, settings_file, SecretScanConsent, Settings};
pub use backup::{backup_check, classify as classify_backup, synced_provider, BackupFacts, BackupItem, Risk};
pub use images::{find_similar_images, ImageGroup, ImageMember, ImageReport, DEFAULT_MAX_DISTANCE};
pub use profiles::{delete_profile, find_profile, load_profiles, mark_scanned, next_due, profiles_file, save_profiles, update_profiles, summary_due, summary_text, upsert_profile, week_of, Profile, Profiles, Schedule, SummaryFacts, MAX_PROFILES};
