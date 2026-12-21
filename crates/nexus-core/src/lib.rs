//! NEXUS core.
//!
//! Scanning (walk, dupes, similar, projects, secrets) is strictly read-only.
//! The only code that touches user files is `archive`: it never deletes, only moves
//! files into an archive folder after an explicit plan, with a journal for undo.

pub mod archive;
pub mod archivecheck;
pub mod backup;
pub mod bundle;
pub mod cache;
pub mod compare;
pub mod control;
pub mod disk;
pub mod dupes;
pub mod export;
pub mod find;
pub mod folders;
pub mod history;
pub mod hub;
pub mod images;
pub mod leaks;
pub mod monitor;
pub mod noise;
pub mod oldfiles;
pub mod packs;
pub mod pins;
pub mod platform;
pub mod portable;
pub mod profiles;
pub mod projects;
pub mod protect;
pub mod rebuildable;
pub mod rules;
pub mod secrets;
pub mod settings;
pub mod similar;
pub mod snapshot;
pub mod tidy;
pub mod trial;
pub mod updates;
pub mod verify;
pub mod walk;

pub use archive::{
    archive_overview, archive_summary, execute_archive, execute_archive_labeled, list_batches, plan_archive, search_archived, undo_batch, undo_file,
    ArchivePlan, ArchiveSummary, ArchivedHit, BatchInfo, ExecResult, Journal, PlannedMove, Rejected, UndoResult, MAX_ARCHIVED_HITS,
};
pub use cache::HashCache;
pub use control::{Cancelled, Phase, Progress, ScanControl};
pub use dupes::{find_duplicates, find_duplicates_with, DupeGroup, DupeReport};
pub use folders::{find_duplicate_folders, FolderPair};
pub use monitor::{check_now, Monitor, MonitorStatus};
pub use noise::is_noise;
pub use platform::{
    busy_code, canonical_or_self, canonicalize, data_dir, default_archive_dir, default_cache_path, home_dir, home_from, is_busy_error, is_closed_pipe_message,
    is_cloud_placeholder, is_hidden_or_system, path_starts_with, path_strip_prefix, replace_file, retry_if_busy, retry_while, reveal_in_file_manager,
    strip_verbatim_str,
};
pub use projects::{find_projects, Project};
pub use rebuildable::{find_rebuildable, Kind as RebuildableKind, Rebuildable, RebuildableReport};
pub use rules::{
    example_rules, execute_rule_plan, expand_home, list_watched_files, load_rules, now_unix, parse_rules, plan_rules, rules_file_path, save_rules, Rule,
    RuleMove, RulePlan, RuleSet,
};
pub use secrets::{find_secret_names, secret_reason, SecretWarning};
pub use similar::{find_near_names, find_similar, SimilarGroup, SimilarKind, MAX_NEAR_FILES};
pub use tidy::{find_tidy, tidy_headline, TidyItem, TidyKind, TidyReport, MAX_ITEMS as MAX_TIDY_ITEMS};
pub use verify::{headline as verify_headline, verify_copy, Difference, VerifyReport, MAX_LISTED};
pub use walk::{file_identity, unlistable_reason, walk, walk_with, FileEntry, ScanOptions, Skipped, WalkResult};

#[doc(hidden)]
pub mod __testing {
    pub use crate::archive::{copy_verify_remove, copy_verify_remove_with, MoveIo};
}
pub use archivecheck::{check_archive, ArchiveCheck, CheckProblem, MAX_CHECK_LISTED};
pub use backup::{backup_check, classify as classify_backup, synced_provider, BackupFacts, BackupItem, Risk};
pub use bundle::{export_bundle, import_bundle, ImportReport, MAX_BUNDLE_BYTES, MAX_BUNDLE_RULES};
pub use compare::{compare_files, Comparison, DiffLine, SideInfo};
pub use disk::{
    biggest_folders, disk_level, disk_map, disk_menu_text, disk_status, treemap_layout, DiskLevel, DiskMap, DiskStatus, FolderSize, MapEntry, Rect,
    MAX_MAP_ENTRIES,
};
pub use export::{
    csv_cell, export_duplicates_csv, export_duplicates_csv_limited, export_folders_csv, export_large_files_csv, export_summary_text, force_extension,
    unique_export_path, write_export, Export, SummaryInput, MAX_EXPORT_ROWS,
};
pub use find::{recent_files, recent_files_in, search_files, search_projects, Hit};
pub use history::{batches_within, history_file, history_rows, load_history, record_history, HistoryRow, ScanRecord, MAX_HISTORY};
pub use hub::{
    check_changes, find_repeated_projects, hygiene_all, parse_opener, plan_open, project_last_modified, read_git_info, repo_config_is_safe, run_open,
    run_open_checked, strip_credentials, unpushed_commits, unusual_repos, Changes, GitInfo, Hygiene, OpenCommand, Opener, RepeatedProject,
};
pub use images::{find_similar_images, ImageGroup, ImageMember, ImageReport, DEFAULT_MAX_DISTANCE};
pub use leaks::{scan_project_for_secrets, Finding, LeakReport, MAX_FINDINGS};
pub use oldfiles::{find_old_large, OldFile, OldReport, MAX_OLD_LISTED};
pub use packs::{add_pack, downloads_pack_ids, list_packs, PackInfo};
pub use pins::{add_pin, load_pins, pins_file, remove_pin, save_pins, Pins, MAX_PINS};
pub use portable::{portable_root, portable_root_from, PORTABLE_MARKER};
pub use profiles::{
    delete_profile, find_profile, load_profiles, mark_scanned, next_due, profiles_file, save_profiles, summary_due, summary_text, update_profiles,
    upsert_profile, week_of, Profile, Profiles, Schedule, SummaryFacts, MAX_PROFILES,
};
pub use protect::{
    add_protected, load_protected, plan_archive_protected, plan_rules_protected, protected_file, remove_protected, save_protected, try_load_protected,
    Protected, MAX_PROTECTED,
};
pub use rules::rule_problems;
pub use settings::{load_settings, save_settings, settings_file, update_settings, SecretScanConsent, Settings, UpdateChannel};
pub use snapshot::{diff_snapshots, load_snapshot, record_scan, save_snapshot, snapshot_file, take_snapshot, ChangeReport, FolderGrowth, Snapshot};
pub use trial::try_rule;
pub use updates::{
    check_for_update, fetch_releases, install_target, interpret, interpret_releases, is_beta_tag, is_newer, manifest_matches_tag, open_releases_command,
    parse_version, release_manifest_url, UpdateInfo, RELEASES_LIST_API, RELEASES_PAGE,
};
