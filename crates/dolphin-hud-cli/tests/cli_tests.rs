use dolphin_hud_cli::args::{CliCmd, parse_cli_args};
use dolphin_hud_cli::doctor::{DoctorReport, format_doctor_human, run_doctor};
use dolphin_hud_cli::json::format_doctor_json;
use dolphin_hud_sys::StackString;

#[test]
fn test_doctor_json_v1_schema_and_escaping() {
    let report = DoctorReport::sample_with_quotes_and_newlines();
    let mut out = StackString::<8192>::new();
    format_doctor_json(&report, &mut out);
    let s = out.as_str();
    assert!(s.contains("\"schema_version\":1"), "missing schema_version: {s}");
    assert!(s.contains("\"version\":\"0.2.0\""), "missing version: {s}");
    assert!(s.contains("\"summary\":{\"ok\":"), "missing summary: {s}");
    assert!(
        s.contains("\"features\":{\"vulkan_overlay\":"),
        "missing features: {s}"
    );
    assert!(s.contains("\"checks\":["), "missing checks: {s}");
    assert!(!s.contains('\n'), "raw newline leaked into JSON: {s}");
    assert!(!s.contains('\r'), "raw CR leaked into JSON: {s}");
    assert!(s.contains("\\\""), "expected escaped quote in JSON: {s}");
    assert!(s.contains("\\n"), "expected escaped newline in JSON: {s}");
    assert!(s.contains("\\\\"), "expected escaped backslash in JSON: {s}");
}

#[test]
fn test_doctor_exit_code_reflects_fail_count() {
    assert_eq!(DoctorReport::ok_with_warns(2).exit_code(), 0);
    assert_eq!(DoctorReport::with_fail(1).exit_code(), 1);
}

#[test]
fn test_cli_arg_parser_rejects_unknown_flag() {
    assert!(parse_cli_args(&["dolphin-hud", "--bad-arg"]).is_err());
    assert!(parse_cli_args(&["dolphin-hud", "doctor", "--unknown"]).is_err());
    assert!(parse_cli_args(&["dolphin-hud", "config"]).is_err());
    assert!(parse_cli_args(&["dolphin-hud", "config", "--bogus"]).is_err());
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "doctor", "--json"]),
        Ok(CliCmd::Doctor { json: true })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "doctor"]),
        Ok(CliCmd::Doctor { json: false })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "version"]),
        Ok(CliCmd::Version)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "config", "--path"]),
        Ok(CliCmd::ConfigPath)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "config", "--reset"]),
        Ok(CliCmd::ConfigReset)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--help"]),
        Ok(CliCmd::Help)
    );
}

#[test]
fn test_live_doctor_report_human_and_json_format() {
    let report = run_doctor();
    assert!(!report.checks().is_empty());

    let mut human = StackString::<8192>::new();
    format_doctor_human(&report, &mut human);
    let h = human.as_str();
    assert!(h.contains("Dolphin HUD v0.2.0"));
    assert!(h.contains("[1/5]"));
    assert!(h.contains("[2/5]"));
    assert!(h.contains("[3/5]"));
    assert!(h.contains("[4/5]"));
    assert!(h.contains("[5/5]"));
    assert!(h.contains("Summary:"));

    let mut json = StackString::<8192>::new();
    format_doctor_json(&report, &mut json);
    let j = json.as_str();
    assert!(j.starts_with('{') && j.ends_with('}'));
    assert!(!j.contains('\n'));
    assert!(j.contains("\"schema_version\":1"));
}

#[test]
fn test_cli_run_wrapper_args_and_ld_preload_builder() {
    use dolphin_hud_cli::args::ArgError;
    use dolphin_hud_cli::build_ld_preload;

    // Direct 1-word wrapper (`dolphin-hud %command%`)
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "vkcube", "--c", "60"]),
        Ok(CliCmd::Run { cmd_start: 1 })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "/usr/bin/env", "FOO=1", "./game"]),
        Ok(CliCmd::Run { cmd_start: 1 })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "./my-game", "--flag"]),
        Ok(CliCmd::Run { cmd_start: 1 })
    );

    // Explicit `run` and `--` forms + escape hatch for subcommand names
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run", "vkcube", "--c", "60"]),
        Ok(CliCmd::Run { cmd_start: 2 })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run", "--", "vkcube", "--c", "60"]),
        Ok(CliCmd::Run { cmd_start: 3 })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--", "vkcube", "--c", "60"]),
        Ok(CliCmd::Run { cmd_start: 2 })
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--", "doctor"]),
        Ok(CliCmd::Run { cmd_start: 2 })
    );

    // Missing or empty command arguments
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run"]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run", "--"]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--"]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", ""]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--", ""]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run", ""]),
        Err(ArgError::MissingRunCommand)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "run", "--", ""]),
        Err(ArgError::MissingRunCommand)
    );

    // Unknown flags on argv[1]
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "-x"]),
        Err(ArgError::UnknownFlag)
    );
    assert_eq!(
        parse_cli_args(&["dolphin-hud", "--bad-arg"]),
        Err(ArgError::UnknownFlag)
    );

    let mut out = StackString::<1024>::new();
    assert!(build_ld_preload(
        None,
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    ));
    assert_eq!(
        out.as_str(),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so"
    );

    assert!(build_ld_preload(
        Some("/usr/lib/libfoo.so"),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    ));
    assert_eq!(
        out.as_str(),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so:/usr/lib/libfoo.so"
    );

    // Idempotent: already present -> no duplicate
    assert!(build_ld_preload(
        Some("/usr/lib/libfoo.so:/home/u/.local/share/dolphin-hud/libdolphin_hud.so"),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    ));
    assert_eq!(
        out.as_str(),
        "/usr/lib/libfoo.so:/home/u/.local/share/dolphin-hud/libdolphin_hud.so"
    );

    // Overflow (> 1023 bytes) must return false instead of silently truncating
    let long_existing = "a".repeat(1010);
    assert!(!build_ld_preload(
        Some(&long_existing),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    ));
}

#[test]
fn test_wrapper_disabled_and_path_contains_dir() {
    use dolphin_hud_cli::doctor::path_contains_dir;
    use dolphin_hud_cli::is_wrapper_disabled;

    assert!(is_wrapper_disabled(Some(b"0")));
    assert!(!is_wrapper_disabled(Some(b"1")));
    assert!(!is_wrapper_disabled(None));
    assert!(!is_wrapper_disabled(Some(b"")));

    assert!(path_contains_dir(
        Some("/usr/bin:/home/u/.local/bin:/bin"),
        "/home/u/.local/bin"
    ));
    assert!(path_contains_dir(
        Some("/usr/bin:/home/u/.local/bin/:/bin"),
        "/home/u/.local/bin"
    ));
    assert!(path_contains_dir(
        Some("/usr/bin:/home/u/.local/bin"),
        "/home/u/.local/bin/"
    ));
    assert!(!path_contains_dir(
        Some("/usr/bin:/home/u/.local/bin2:/bin"),
        "/home/u/.local/bin"
    ));
    assert!(!path_contains_dir(Some("/usr/bin:/bin"), "/home/u/.local/bin"));
    assert!(!path_contains_dir(None, "/home/u/.local/bin"));
    assert!(!path_contains_dir(Some("/usr/bin::/bin"), ""));
}
