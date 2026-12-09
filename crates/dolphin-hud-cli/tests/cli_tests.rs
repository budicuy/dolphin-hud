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

    let mut out = StackString::<1024>::new();
    build_ld_preload(None, "/home/u/.local/share/dolphin-hud/libdolphin_hud.so", &mut out);
    assert_eq!(out.as_str(), "/home/u/.local/share/dolphin-hud/libdolphin_hud.so");

    build_ld_preload(
        Some("/usr/lib/libfoo.so"),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    );
    assert_eq!(
        out.as_str(),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so:/usr/lib/libfoo.so"
    );

    // Idempotent: already present -> no duplicate
    build_ld_preload(
        Some("/usr/lib/libfoo.so:/home/u/.local/share/dolphin-hud/libdolphin_hud.so"),
        "/home/u/.local/share/dolphin-hud/libdolphin_hud.so",
        &mut out,
    );
    assert_eq!(
        out.as_str(),
        "/usr/lib/libfoo.so:/home/u/.local/share/dolphin-hud/libdolphin_hud.so"
    );
}
