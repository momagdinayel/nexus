use crate::prelude::*;

/// NEXUS's own data folder (pins, scan records). Tests point this at a temp folder.
pub(crate) fn data_root() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_DATA_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    data_dir()
}

pub(crate) fn cache_path() -> PathBuf {
    // Tests keep their cache in their own temp folder, never in the real one.
    if std::env::var_os("NEXUS_DATA_DIR_FOR_TESTS").filter(|_| cfg!(test)).is_some() {
        return data_root().join("cache.db");
    }
    default_cache_path()
}

/// Where moved files go. One fixed folder, never user- or UI-supplied, so the UI
/// cannot redirect files elsewhere. It lives outside the scanned folders.
pub(crate) fn archive_root() -> PathBuf {
    // Tests point this at a temp folder so they never touch the real ~/NEXUS_Archive.
    if let Some(p) = std::env::var_os("NEXUS_ARCHIVE_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return canonical_or_self(&PathBuf::from(p));
    }
    canonical_or_self(&default_archive_dir())
}

pub(crate) fn rules_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_RULES_FILE_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    rules_file_path()
}

pub(crate) fn pins_path() -> PathBuf {
    pins_file(&data_root())
}

pub(crate) fn settings_path() -> PathBuf {
    settings_file(&data_root())
}
pub(crate) fn profiles_path() -> PathBuf {
    profiles_file(&data_root())
}

pub(crate) fn protected_path() -> PathBuf {
    protected_file(&data_root())
}
