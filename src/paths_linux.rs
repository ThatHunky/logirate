//! Where logirate keeps its files on Linux (XDG base directories).

use std::path::PathBuf;

/// `$var` if it's an absolute path, as the XDG spec asks.
fn xdg(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// `~/.config/logirate/config.toml`
pub fn config_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME")
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(std::env::temp_dir)
        .join("logirate")
        .join("config.toml")
}

/// `/run/user/<id>/logirate`, for the single-instance locks. Without one, a folder only this user
/// can write to, not the shared /tmp.
pub fn runtime_dir() -> PathBuf {
    xdg("XDG_RUNTIME_DIR")
        .or_else(|| std::env::home_dir().map(|h| h.join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("logirate")
}
