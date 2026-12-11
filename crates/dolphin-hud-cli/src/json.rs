//! Zero-allocation `#![no_std]` JSON v1 serializer for `dolphin-hud doctor --json`.

use crate::doctor::{DoctorReport, VERSION_STR};
use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_sys::StackString;

/// Appends `s` as a JSON-escaped string body (without surrounding quotes).
pub fn write_json_escaped<const N: usize>(out: &mut StackString<N>, s: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for ch in s.chars() {
        match ch {
            '"' => {
                let _ = out.push_str("\\\"");
            }
            '\\' => {
                let _ = out.push_str("\\\\");
            }
            '\n' => {
                let _ = out.push_str("\\n");
            }
            '\r' => {
                let _ = out.push_str("\\r");
            }
            '\t' => {
                let _ = out.push_str("\\t");
            }
            '\u{08}' => {
                let _ = out.push_str("\\b");
            }
            '\u{0C}' => {
                let _ = out.push_str("\\f");
            }
            c if (c as u32) < 0x20 => {
                let code = c as u32;
                let _ = out.push_str("\\u00");
                let _ = out.push(HEX[((code >> 4) & 0xF) as usize] as char);
                let _ = out.push(HEX[(code & 0xF) as usize] as char);
            }
            c => {
                let _ = out.push(c);
            }
        }
    }
}

fn push_json_str<const N: usize>(out: &mut StackString<N>, s: &str) {
    let _ = out.push('"');
    write_json_escaped(out, s);
    let _ = out.push('"');
}

/// Serializes a [`DoctorReport`] into the frozen JSON v1 schema (single-line, zero-alloc).
pub fn format_doctor_json(report: &DoctorReport, out: &mut StackString<8192>) {
    out.clear();
    let _ = out.push_str("{\"schema_version\":1,\"version\":");
    push_json_str(out, VERSION_STR);

    // summary
    let _ = out.push_str(",\"summary\":{\"ok\":");
    fmt_u32(out, report.ok_count() as u32);
    let _ = out.push_str(",\"warn\":");
    fmt_u32(out, report.warn_count() as u32);
    let _ = out.push_str(",\"fail\":");
    fmt_u32(out, report.fail_count() as u32);
    let _ = out.push_str(",\"ready\":");
    let _ = out.push_str(if report.is_ready() { "true" } else { "false" });
    let _ = out.push('}');

    // features
    let f = &report.features;
    let _ = out.push_str(",\"features\":{\"vulkan_overlay\":");
    push_json_str(out, f.vulkan_overlay.as_str());
    let _ = out.push_str(",\"opengl_overlay\":");
    push_json_str(out, f.opengl_overlay.as_str());
    let _ = out.push_str(",\"sensors\":");
    push_json_str(out, f.sensors.as_str());
    let _ = out.push_str(",\"input\":");
    push_json_str(out, f.input.as_str());
    let _ = out.push_str(",\"screenshot\":");
    push_json_str(out, f.screenshot.as_str());
    let _ = out.push_str(",\"recorder\":");
    push_json_str(out, f.recorder.as_str());
    let _ = out.push('}');

    // checks
    let _ = out.push_str(",\"checks\":[");
    for (i, check) in report.checks().iter().enumerate() {
        if i > 0 {
            let _ = out.push(',');
        }
        let _ = out.push_str("{\"id\":");
        push_json_str(out, check.id.as_str());
        let _ = out.push_str(",\"category\":");
        push_json_str(out, check.category.as_str());
        let _ = out.push_str(",\"status\":");
        push_json_str(out, check.status.as_str());
        let _ = out.push_str(",\"label\":");
        push_json_str(out, check.label.as_str());
        let _ = out.push_str(",\"detail\":");
        push_json_str(out, check.detail.as_str());
        let _ = out.push_str(",\"hint\":");
        if check.hint.is_empty() {
            let _ = out.push_str("null");
        } else {
            push_json_str(out, check.hint.as_str());
        }
        let _ = out.push('}');
    }
    let _ = out.push_str("]}");
}
