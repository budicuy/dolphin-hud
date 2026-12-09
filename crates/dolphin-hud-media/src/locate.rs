//! Host `ffmpeg` binary discovery, sandbox detection, and child process environment sanitization.

use dolphin_hud_sys::os::{get_env, iter_env, stat_is_dir, stat_is_exec, stat_is_file};
use dolphin_hud_sys::{StackString, StackVec};

const FALLBACK_FFMPEG_PATHS: &[&str] = &["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"];

/// Environment keys preserved with highest priority when host `environ` exceeds 127 entries.
const PRIORITY_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "TZ",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_VIDEOS_DIR",
    "XDG_PICTURES_DIR",
    "XDG_SESSION_TYPE",
    "PULSE_SERVER",
    "PULSE_RUNTIME_PATH",
    "PIPEWIRE_RUNTIME_DIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "LD_LIBRARY_PATH",
    "VK_INSTANCE_LAYERS",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "LIBVA_DRIVER_NAME",
    "LIBVA_DRIVERS_PATH",
    "VDPAU_DRIVER",
    "NVIDIA_DRIVER_CAPABILITIES",
    "__NV_PRIME_RENDER_OFFLOAD",
    "DRI_PRIME",
];

/// Returns `true` if the current process appears to be running inside a container/sandbox
/// (Steam Pressure Vessel `/run/host` or Flatpak `/.flatpak-info`).
pub fn is_sandboxed_env() -> bool {
    stat_is_dir("/run/host") || stat_is_file("/.flatpak-info")
}

/// Locates the host `ffmpeg` executable using explicit override and `PATH` values.
///
/// Priority: `override_path` (`DOLPHIN_HUD_FFMPEG_PATH`) -> `$PATH` -> `/usr/bin/ffmpeg` -> `/usr/local/bin/ffmpeg`.
pub fn locate_host_ffmpeg_with(
    override_path: Option<&str>,
    path_env: Option<&str>,
) -> Option<StackString<256>> {
    if let Some(p) = override_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() && stat_is_exec(trimmed) {
            return Some(StackString::from_str_trunc(trimmed));
        }
    }

    if let Some(paths) = path_env {
        for dir in paths.split(':') {
            if dir.is_empty() {
                continue;
            }
            let mut candidate = StackString::<256>::new();
            let clean = dir.trim_end_matches('/');
            if clean.is_empty() {
                let _ = candidate.push_str("/ffmpeg");
            } else {
                let _ = candidate.push_str(clean);
                let _ = candidate.push_str("/ffmpeg");
            }
            if stat_is_exec(candidate.as_str()) {
                return Some(candidate);
            }
        }
    }

    for &fallback in FALLBACK_FFMPEG_PATHS {
        if stat_is_exec(fallback) {
            return Some(StackString::from_str_trunc(fallback));
        }
    }

    None
}

/// Locates the host `ffmpeg` executable from process environment variables and standard paths.
pub fn locate_host_ffmpeg() -> Option<StackString<256>> {
    let override_path =
        get_env(b"DOLPHIN_HUD_FFMPEG_PATH").and_then(|b| core::str::from_utf8(b).ok());
    let path_env = get_env(b"PATH").and_then(|b| core::str::from_utf8(b).ok());
    locate_host_ffmpeg_with(override_path, path_env)
}

fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    let mut i = 0usize;
    while i + nb.len() <= hb.len() {
        let mut matched = true;
        let mut j = 0usize;
        while j < nb.len() {
            if hb[i + j].to_ascii_lowercase() != nb[j] {
                matched = false;
                break;
            }
            j += 1;
        }
        if matched {
            return true;
        }
        i += 1;
    }
    false
}

fn is_steam_runtime_lib_segment(seg: &str) -> bool {
    contains_ascii_ci(seg, "steamlinuxruntime")
        || contains_ascii_ci(seg, "steam-runtime")
        || contains_ascii_ci(seg, "pressure-vessel")
        || contains_ascii_ci(seg, "ubuntu12_32")
        || contains_ascii_ci(seg, "ubuntu12_64")
        || contains_ascii_ci(seg, "/overrides/lib")
}

fn is_stripped_env_key(k: &str) -> bool {
    k.is_empty()
        || k == "LD_PRELOAD"
        || k == "DOLPHIN_HUD"
        || k == "DISABLE_DOLPHIN_HUD"
        || k == "ENABLE_DOLPHIN_HUD"
        || k == "VK_LAYER_DOLPHIN_HUD_overlay"
}

fn is_priority_env_key(k: &str) -> bool {
    PRIORITY_ENV_KEYS.contains(&k)
}

fn push_env_kv(out: &mut StackVec<StackString<512>, 128>, key: &str, val: &str) {
    // Reserve the final slot (index 127) for `DISABLE_DOLPHIN_HUD=1`.
    if out.len() >= 127 {
        return;
    }
    if key.len() + 1 + val.len() > 511 {
        return;
    }
    let mut entry = StackString::<512>::new();
    let _ = entry.push_str(key);
    let _ = entry.push('=');
    let _ = entry.push_str(val);
    let _ = out.push(entry);
}

fn filter_colon_list<F: Fn(&str) -> bool>(val: &str, keep: F) -> StackString<512> {
    let mut filtered = StackString::<512>::new();
    let mut first = true;
    for seg in val.split(':') {
        if seg.is_empty() || !keep(seg) {
            continue;
        }
        if !first {
            let _ = filtered.push(':');
        }
        let _ = filtered.push_str(seg);
        first = false;
    }
    filtered
}

fn truncate_colon_list(val: &str, max_bytes: usize) -> &str {
    if val.len() <= max_bytes {
        return val;
    }
    let mut cut = max_bytes;
    while cut > 0 && !val.is_char_boundary(cut) {
        cut -= 1;
    }
    if let Some(colon) = val[..cut].rfind(':') {
        &val[..colon]
    } else {
        &val[..cut]
    }
}

fn emit_sanitized_entry(out: &mut StackVec<StackString<512>, 128>, k: &str, v: &str) {
    if is_stripped_env_key(k) {
        return;
    }

    if k == "PATH" {
        let max_val = 511usize.saturating_sub(k.len() + 1);
        let truncated = truncate_colon_list(v, max_val);
        if !truncated.is_empty() {
            push_env_kv(out, k, truncated);
        }
        return;
    }

    if k == "VK_INSTANCE_LAYERS" {
        let cleaned = filter_colon_list(v, |seg| seg != "VK_LAYER_DOLPHIN_HUD_overlay");
        if !cleaned.is_empty() {
            push_env_kv(out, k, cleaned.as_str());
        }
        return;
    }

    if k == "LD_LIBRARY_PATH" {
        let cleaned = filter_colon_list(v, |seg| !is_steam_runtime_lib_segment(seg));
        if !cleaned.is_empty() {
            push_env_kv(out, k, cleaned.as_str());
        }
        return;
    }

    push_env_kv(out, k, v);
}

/// Sanitizes an arbitrary iterator of `(key, value)` environment pairs for child `ffmpeg` processes.
pub fn sanitize_env_entries<'a, I>(entries: I, out_env: &mut StackVec<StackString<512>, 128>)
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    out_env.clear();
    for (k, v) in entries {
        emit_sanitized_entry(out_env, k, v);
    }
    let _ = out_env.push(StackString::from_str_trunc("DISABLE_DOLPHIN_HUD=1"));
}

/// Reads the host process `environ`, strips HUD injection & Steam Runtime library variables,
/// and appends `DISABLE_DOLPHIN_HUD=1` so spawned `ffmpeg` processes never recursively load the layer.
///
/// Essential runtime variables (`PATH`, `HOME`, `XDG_RUNTIME_DIR`, `PULSE_SERVER`, `LD_LIBRARY_PATH`,
/// `VK_INSTANCE_LAYERS`, etc.) are collected in a priority pass so they are never truncated even
/// when the host process has more than 127 environment variables.
pub fn sanitize_child_env(out_env: &mut StackVec<StackString<512>, 128>) {
    out_env.clear();

    // Pass 1: priority runtime keys.
    iter_env(|k_bytes, v_bytes| {
        if let (Ok(k), Ok(v)) = (core::str::from_utf8(k_bytes), core::str::from_utf8(v_bytes))
            && is_priority_env_key(k)
        {
            emit_sanitized_entry(out_env, k, v);
        }
    });

    // Pass 2: remaining host keys up to capacity (leaving 1 slot for `DISABLE_DOLPHIN_HUD=1`).
    iter_env(|k_bytes, v_bytes| {
        if out_env.len() >= 127 {
            return;
        }
        if let (Ok(k), Ok(v)) = (core::str::from_utf8(k_bytes), core::str::from_utf8(v_bytes))
            && !is_priority_env_key(k)
        {
            emit_sanitized_entry(out_env, k, v);
        }
    });

    let _ = out_env.push(StackString::from_str_trunc("DISABLE_DOLPHIN_HUD=1"));
}
