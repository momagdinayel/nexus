use crate::walk::FileEntry;
use serde::Serialize;
use std::path::PathBuf;

/// Name-only warning. File contents are NEVER opened by this module.
/// This is a hint, not a security guarantee: it will miss secrets in
/// ordinarily-named files and may flag harmless ones.
#[derive(Debug, Clone, Serialize)]
pub struct SecretWarning {
    pub path: PathBuf,
    pub reason: &'static str,
}

const NAME_HINTS: &[(&str, &str)] = &[
    ("credential", "name contains 'credential'"),
    ("secret", "name contains 'secret'"),
    ("password", "name contains 'password'"),
    ("passwd", "name contains 'passwd'"),
    ("private", "name contains 'private'"),
    ("token", "name contains 'token'"),
    ("apikey", "name contains 'apikey'"),
    ("api_key", "name contains 'api_key'"),
    ("auth.json", "auth.json file"),
    (".vpn", "VPN config"),
    ("vault-radar", "vault tooling file"),
];

const EXTENSIONS: &[(&str, &str)] = &[
    ("pem", "private key / certificate extension"),
    ("key", "key file extension"),
    ("p12", "key store extension"),
    ("pfx", "key store extension"),
    ("ovpn", "VPN config extension"),
];

/// Why a file NAME looks sensitive, or None. The single place that decides it, so the scan list
/// and every feature that would show a file's contents agree.
pub fn secret_reason(path: &std::path::Path) -> Option<&'static str> {
    let name = path.file_name().and_then(|n| n.to_str())?;
    let lower = name.to_lowercase();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        Some("environment file")
    } else {
        NAME_HINTS
            .iter()
            .find(|(h, _)| lower.contains(h))
            .map(|(_, r)| *r)
            .or_else(|| EXTENSIONS.iter().find(|(e, _)| *e == ext).map(|(_, r)| *r))
    }
}

pub fn find_secret_names(files: &[FileEntry]) -> Vec<SecretWarning> {
    let mut out: Vec<SecretWarning> = files
        .iter()
        .filter_map(|f| secret_reason(&f.path).map(|reason| SecretWarning { path: f.path.clone(), reason }))
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
