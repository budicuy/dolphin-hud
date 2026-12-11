//! Zero-allocation XDG and Indonesian locale path resolvers.

use dolphin_hud_sys::StackString;
use dolphin_hud_sys::os::{get_env, read_file_to_stack, stat_is_dir};

fn env_str(key: &[u8]) -> Option<&'static str> {
    let bytes = get_env(key)?;
    let s = core::str::from_utf8(bytes).ok()?;
    if s.is_empty() { None } else { Some(s) }
}

fn join_path<const N: usize>(base: &str, suffix: &str) -> StackString<N> {
    let mut out = StackString::<N>::new();
    let trimmed = base.trim_end_matches('/');
    let _ = out.push_str(trimmed);
    if !suffix.starts_with('/') {
        let _ = out.push('/');
    }
    let _ = out.push_str(suffix);
    out
}

/// Resolves config file path given explicit `HOME` and `XDG_CONFIG_HOME` values.
/// Per XDG Base Directory spec, relative `XDG_CONFIG_HOME` values are ignored.
pub fn resolve_config_file_path(
    home: Option<&str>,
    xdg_config_home: Option<&str>,
) -> StackString<256> {
    if let Some(xdg) = xdg_config_home
        && xdg.starts_with('/')
    {
        return join_path(xdg, "dolphin-hud/config.ini");
    }
    if let Some(h) = home
        && !h.is_empty()
    {
        return join_path(h, ".config/dolphin-hud/config.ini");
    }
    StackString::from_str_trunc("/tmp/dolphin-hud/config.ini")
}

/// Returns `$XDG_CONFIG_HOME/dolphin-hud/config.ini`, `~/.config/dolphin-hud/config.ini`,
/// or `/tmp/dolphin-hud/config.ini`.
pub fn config_file_path() -> StackString<256> {
    resolve_config_file_path(env_str(b"HOME"), env_str(b"XDG_CONFIG_HOME"))
}

fn lookup_user_dirs_entry(
    home: &str,
    xdg_config_home: Option<&str>,
    key_prefix: &str,
) -> Option<StackString<256>> {
    let user_dirs_path: StackString<256> = match xdg_config_home {
        Some(xdg) if xdg.starts_with('/') => join_path(xdg, "user-dirs.dirs"),
        _ => join_path(home, ".config/user-dirs.dirs"),
    };

    let mut raw = [0u8; 4096];
    let n = read_file_to_stack(user_dirs_path.as_str(), &mut raw)?;
    let content = core::str::from_utf8(&raw[..n]).ok()?;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(key_prefix) {
            let unquoted = rest.trim().trim_matches('"');
            if let Some(rel) = unquoted.strip_prefix("$HOME/") {
                let resolved: StackString<256> = join_path(home, rel);
                return Some(join_path(resolved.as_str(), "DolphinHUD"));
            }
            if unquoted.starts_with('/') {
                return Some(join_path(unquoted, "DolphinHUD"));
            }
        }
    }
    None
}

fn resolve_media_dir(
    home: Option<&str>,
    xdg_config_home: Option<&str>,
    xdg_override: Option<&str>,
    user_dirs_key: &str,
    id_dir_name: &str,
    en_dir_name: &str,
) -> StackString<256> {
    if let Some(dir) = xdg_override
        && dir.starts_with('/')
    {
        return join_path(dir, "DolphinHUD");
    }

    if let Some(h) = home
        && !h.is_empty()
    {
        if let Some(from_user_dirs) = lookup_user_dirs_entry(h, xdg_config_home, user_dirs_key) {
            return from_user_dirs;
        }

        let en_path: StackString<256> = join_path(h, en_dir_name);
        let id_path: StackString<256> = join_path(h, id_dir_name);
        if stat_is_dir(id_path.as_str()) && !stat_is_dir(en_path.as_str()) {
            return join_path(id_path.as_str(), "DolphinHUD");
        }
        return join_path(en_path.as_str(), "DolphinHUD");
    }

    StackString::from_str_trunc("/tmp/DolphinHUD")
}

/// Resolves the screenshot directory given explicit environment overrides.
pub fn resolve_pictures_dir(
    home: Option<&str>,
    xdg_config_home: Option<&str>,
    xdg_pictures_dir: Option<&str>,
) -> StackString<256> {
    resolve_media_dir(
        home,
        xdg_config_home,
        xdg_pictures_dir,
        "XDG_PICTURES_DIR=",
        "Gambar",
        "Pictures",
    )
}

/// Resolves the video recording directory given explicit environment overrides.
pub fn resolve_videos_dir(
    home: Option<&str>,
    xdg_config_home: Option<&str>,
    xdg_videos_dir: Option<&str>,
) -> StackString<256> {
    resolve_media_dir(
        home,
        xdg_config_home,
        xdg_videos_dir,
        "XDG_VIDEOS_DIR=",
        "Video",
        "Videos",
    )
}

/// Returns the screenshot directory (`$XDG_PICTURES_DIR/DolphinHUD`, `user-dirs.dirs`,
/// Indonesian fallback `~/Gambar/DolphinHUD`, or `~/Pictures/DolphinHUD`).
pub fn pictures_dir() -> StackString<256> {
    resolve_pictures_dir(
        env_str(b"HOME"),
        env_str(b"XDG_CONFIG_HOME"),
        env_str(b"XDG_PICTURES_DIR"),
    )
}

/// Returns the video recording directory (`$XDG_VIDEOS_DIR/DolphinHUD`, `user-dirs.dirs`,
/// Indonesian fallback `~/Video/DolphinHUD`, or `~/Videos/DolphinHUD`).
pub fn videos_dir() -> StackString<256> {
    resolve_videos_dir(
        env_str(b"HOME"),
        env_str(b"XDG_CONFIG_HOME"),
        env_str(b"XDG_VIDEOS_DIR"),
    )
}
