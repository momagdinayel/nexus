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
pub mod hub;
pub mod monitor;
pub mod noise;
pub mod platform;
pub mod projects;
pub mod rules;
pub mod secrets;
pub mod similar;
pub mod walk;

pub use cache::HashCache;
pub use control::{Cancelled, Phase, Progress, ScanControl};
pub use dupes::{find_duplicates, find_duplicates_with, DupeGroup, DupeReport};
pub use projects::{find_projects, Project};
pub use secrets::{find_secret_names, SecretWarning};
pub use similar::{find_similar, SimilarGroup, SimilarKind};
pub use walk::{file_identity, unlistable_reason, walk, walk_with, FileEntry, ScanOptions, Skipped, WalkResult};
pub use archive::{
    archive_summary, execute_archive, execute_archive_labeled, ArchiveSummary, list_batches, plan_archive, undo_batch, ArchivePlan, ExecResult, Journal,
    PlannedMove, Rejected, UndoResult,
};
pub use folders::{find_duplicate_folders, FolderPair};
pub use noise::is_noise;
pub use platform::{
    canonical_or_self, canonicalize, data_dir, home_from, default_archive_dir, default_cache_path, home_dir,
    busy_code, is_busy_error, is_cloud_placeholder, is_hidden_or_system, replace_file, retry_if_busy, retry_while, path_starts_with, path_strip_prefix, reveal_in_file_manager,
    strip_verbatim_str,
};
pub use rules::{
    example_rules, execute_rule_plan, expand_home, list_watched_files, load_rules, now_unix, parse_rules, plan_rules,
    rules_file_path, save_rules, Rule, RuleMove, RulePlan, RuleSet,
};
pub use monitor::{check_now, Monitor, MonitorStatus};

#[doc(hidden)]
pub mod __testing {
    pub use crate::archive::{copy_verify_remove, copy_verify_remove_with, MoveIo};
}
pub use hub::{
    check_changes, find_repeated_projects, parse_opener, plan_open, project_last_modified,
    read_git_info, repo_config_is_safe, run_open, run_open_checked, strip_credentials, Changes, GitInfo, OpenCommand,
    Opener, RepeatedProject,
};
