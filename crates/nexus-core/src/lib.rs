//! NEXUS core: read-only workspace scanner.
//!
//! Nothing in this crate writes to, moves, or deletes scanned files.
//! The only thing it writes is its own SQLite hash cache.

pub mod cache;
pub mod dupes;
pub mod projects;
pub mod secrets;
pub mod similar;
pub mod walk;

pub use cache::HashCache;
pub use dupes::{find_duplicates, DupeGroup, DupeReport};
pub use projects::{find_projects, Project};
pub use secrets::{find_secret_names, SecretWarning};
pub use similar::{find_similar, SimilarGroup, SimilarKind};
pub use walk::{walk, FileEntry, ScanOptions, WalkResult};
