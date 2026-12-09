//! `#![no_std]` library backing the `dolphin-hud` CLI binary (`doctor`, `version`, `config`).

#![cfg_attr(not(test), no_std)]

pub mod args;
pub mod doctor;
pub mod json;

use args::{CliCmd, parse_cli_args};
use doctor::{VERSION_STR, format_doctor_human, run_doctor};
use dolphin_hud_core::{HudConfig, config_file_path, save_config_to_disk};
use dolphin_hud_sys::{StackString, os};
use json::format_doctor_json;

const STDOUT_FD: os::RawFd = 1;
const STDERR_FD: os::RawFd = 2;

const HELP_TEXT: &str = "\
Dolphin HUD v0.2.0 — Pure Rust #![no_std] Gaming Overlay CLI

Usage:
  dolphin-hud doctor [--json]   Run 5-section system & hardware diagnostics
  dolphin-hud version           Print version information
  dolphin-hud config --path     Print active config.ini path
  dolphin-hud config --reset    Reset config.ini to default v0.2.0 values
  dolphin-hud --help            Show this help message
";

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
