//! `#![no_std]` library backing the `dolphin-hud` CLI binary (`doctor`, `version`, `config`).

#![cfg_attr(not(test), no_std)]

pub mod args;
pub mod doctor;
pub mod json;

use args::{CliCmd, parse_cli_args};
use core::ffi::{CStr, c_char};
use doctor::{VERSION_STR, format_doctor_human, run_doctor};
use dolphin_hud_core::{HudConfig, config_file_path, save_config_to_disk};
use dolphin_hud_sys::{StackString, os};
use json::format_doctor_json;

const STDOUT_FD: os::RawFd = 1;
const STDERR_FD: os::RawFd = 2;

const HELP_TEXT: &str = "\
Dolphin HUD v0.2.0 — Pure Rust #![no_std] Gaming Overlay CLI

Usage:
  dolphin-hud <cmd> [args...]           Launch game with full HUD + input isolation (Vulkan/OpenGL)
  DOLPHIN_HUD=0 dolphin-hud <cmd> ...   Launch without HUD (pure passthrough, zero injection)
  dolphin-hud -- <cmd> [args...]        Explicit wrapper form (escape hatch for subcommand names)
  dolphin-hud run [--] <cmd> [args...]  Same as `dolphin-hud -- <cmd> [args...]`
  dolphin-hud doctor [--json]           Run 5-section system & hardware diagnostics
  dolphin-hud version                   Print version information
  dolphin-hud config --path             Print active config.ini path
  dolphin-hud config --reset            Reset config.ini to default v0.2.0 values
  dolphin-hud --help                    Show this help message
";

/// Returns `true` iff `DOLPHIN_HUD` is explicitly `"0"` (zero-injection passthrough).
#[inline]
pub fn is_wrapper_disabled(env_val: Option<&[u8]>) -> bool {
    matches!(env_val, Some(b"0"))
}

/// Prepends `lib_path` to `LD_PRELOAD` (colon-separated) idempotently without duplicating an
/// existing identical entry. Returns `false` if the resulting string does not fit in `out`.
pub fn build_ld_preload(
    existing: Option<&str>,
    lib_path: &str,
    out: &mut StackString<1024>,
) -> bool {
    out.clear();
    if let Some(prev) = existing
        && !prev.is_empty()
    {
        for entry in prev.split(':') {
            if entry == lib_path {
                return out.push_str(prev);
            }
        }
        out.push_str(lib_path) && out.push(':') && out.push_str(prev)
    } else {
        out.push_str(lib_path)
    }
}

/// Resolves the installed `libdolphin_hud.so` path in priority order:
/// 1. `DOLPHIN_HUD_LIB_PATH` env override
/// 2. Sibling of the resolved `/proc/self/exe` binary
/// 3. `$XDG_DATA_HOME/dolphin-hud/libdolphin_hud.so` or `$HOME/.local/share/dolphin-hud/libdolphin_hud.so`
pub fn resolve_hud_lib_path() -> Option<StackString<256>> {
    if let Some(raw) = os::get_env(b"DOLPHIN_HUD_LIB_PATH")
        && let Ok(s) = core::str::from_utf8(raw)
        && !s.is_empty()
        && os::stat_is_file(s)
    {
        return Some(StackString::from_str_trunc(s));
    }

    let mut exe_path = StackString::<256>::new();
    if os::readlink_path("/proc/self/exe", &mut exe_path)
        && let Some(slash) = exe_path.as_str().rfind('/')
    {
        let mut candidate = StackString::<256>::new();
        let _ = candidate.push_str(&exe_path.as_str()[..=slash]);
        let _ = candidate.push_str("libdolphin_hud.so");
        if os::stat_is_file(candidate.as_str()) {
            return Some(candidate);
        }
    }

    let mut fallback = StackString::<256>::new();
    if let Some(xdg) = os::get_env(b"XDG_DATA_HOME").and_then(|b| core::str::from_utf8(b).ok())
        && xdg.starts_with('/')
    {
        let _ = fallback.push_str(xdg.trim_end_matches('/'));
        let _ = fallback.push_str("/dolphin-hud/libdolphin_hud.so");
        if os::stat_is_file(fallback.as_str()) {
            return Some(fallback);
        }
    }
    if let Some(home) = os::get_env(b"HOME").and_then(|b| core::str::from_utf8(b).ok())
        && !home.is_empty()
    {
        fallback.clear();
        let _ = fallback.push_str(home.trim_end_matches('/'));
        let _ = fallback.push_str("/.local/share/dolphin-hud/libdolphin_hud.so");
        if os::stat_is_file(fallback.as_str()) {
            return Some(fallback);
        }
    }
    None
}

fn exec_wrapped_command(cmd_args: &[&str]) -> i32 {
    if cmd_args.is_empty() || cmd_args[0].is_empty() || cmd_args.len() > 128 {
        let _ = os::write_all_fd(STDERR_FD, b"error: invalid wrapped command arguments\n");
        return 2;
    }

    if !is_wrapper_disabled(os::get_env(b"DOLPHIN_HUD")) {
        let Some(lib_path) = resolve_hud_lib_path() else {
            let _ = os::write_all_fd(
                STDERR_FD,
                b"error: libdolphin_hud.so not found (install via ./scripts/install.sh or set DOLPHIN_HUD_LIB_PATH)\n",
            );
            return 127;
        };

        let existing_preload =
            os::get_env(b"LD_PRELOAD").and_then(|b| core::str::from_utf8(b).ok());
        let mut preload = StackString::<1024>::new();
        if !build_ld_preload(existing_preload, lib_path.as_str(), &mut preload) {
            let _ = os::write_all_fd(STDERR_FD, b"error: LD_PRELOAD value too long\n");
            return 127;
        }

        let mut preload_c = [0u8; 1025];
        let p_bytes = preload.as_bytes();
        if p_bytes.len() >= preload_c.len() {
            let _ = os::write_all_fd(STDERR_FD, b"error: LD_PRELOAD value too long\n");
            return 127;
        }
        preload_c[..p_bytes.len()].copy_from_slice(p_bytes);
        preload_c[p_bytes.len()] = 0;

        if let Ok(cval) = CStr::from_bytes_with_nul(&preload_c[..=p_bytes.len()]) {
            // SAFETY: CLI wrapper is single-threaded prior to `execvp`.
            unsafe {
                let _ = os::set_env_c(c"LD_PRELOAD", cval);
                let _ = os::set_env_c(c"DOLPHIN_HUD", c"1");
            }
        }
    }

    let mut arg_buf = [0u8; 16384];
    let mut off = 0usize;
    let mut argv_ptrs: [*const c_char; 129] = [core::ptr::null(); 129];
    for (i, &arg) in cmd_args.iter().enumerate() {
        let bytes = arg.as_bytes();
        if bytes.contains(&0) {
            let _ = os::write_all_fd(
                STDERR_FD,
                b"error: wrapped command argument contains NUL byte\n",
            );
            return 127;
        }
        if off + bytes.len() + 1 > arg_buf.len() {
            let _ = os::write_all_fd(
                STDERR_FD,
                b"error: wrapped command line exceeds 16 KiB limit\n",
            );
            return 127;
        }
        let start = off;
        arg_buf[start..start + bytes.len()].copy_from_slice(bytes);
        arg_buf[start + bytes.len()] = 0;
        off += bytes.len() + 1;
        argv_ptrs[i] = arg_buf[start..].as_ptr().cast::<c_char>();
    }
    argv_ptrs[cmd_args.len()] = core::ptr::null();

    // SAFETY: `argv_ptrs[0]` and every entry up to the trailing NULL are valid NUL-terminated C strings.
    let file_c = unsafe { CStr::from_ptr(argv_ptrs[0]) };
    let _ = unsafe { os::execvp_c(file_c, &argv_ptrs[..=cmd_args.len()]) };
    let _ = os::write_all_fd(STDERR_FD, b"error: failed to exec wrapped command\n");
    127
}

/// Executes the CLI command for the given `argv` slices and returns the POSIX exit code.
pub fn run_cli(args: &[&str]) -> i32 {
    let cmd = match parse_cli_args(args) {
        Ok(c) => c,
        Err(err) => {
            let _ = os::write_all_fd(STDERR_FD, err.message().as_bytes());
            return 2;
        }
    };

    match cmd {
        CliCmd::Help => {
            let _ = os::write_all_fd(STDOUT_FD, HELP_TEXT.as_bytes());
            0
        }
        CliCmd::Version => {
            let mut out = StackString::<64>::new();
            let _ = out.push_str("dolphin-hud ");
            let _ = out.push_str(VERSION_STR);
            let _ = out.push('\n');
            let _ = os::write_all_fd(STDOUT_FD, out.as_bytes());
            0
        }
        CliCmd::ConfigPath => {
            let mut path = config_file_path();
            let _ = path.push('\n');
            let _ = os::write_all_fd(STDOUT_FD, path.as_bytes());
            0
        }
        CliCmd::ConfigReset => {
            let cfg = HudConfig::default();
            if save_config_to_disk(&cfg) {
                let mut msg = StackString::<320>::new();
                let _ = msg.push_str("Reset config to defaults: ");
                let _ = msg.push_str(config_file_path().as_str());
                let _ = msg.push('\n');
                let _ = os::write_all_fd(STDOUT_FD, msg.as_bytes());
                0
            } else {
                let _ = os::write_all_fd(STDERR_FD, b"error: failed to write config.ini\n");
                1
            }
        }
        CliCmd::Run { cmd_start } => exec_wrapped_command(&args[cmd_start..]),
        CliCmd::Doctor { json } => {
            let report = run_doctor();
            let mut out = StackString::<8192>::new();
            if json {
                format_doctor_json(&report, &mut out);
                let _ = out.push('\n');
            } else {
                format_doctor_human(&report, &mut out);
            }
            let _ = os::write_all_fd(STDOUT_FD, out.as_bytes());
            report.exit_code()
        }
    }
}
