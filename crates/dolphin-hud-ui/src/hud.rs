//! Immediate-mode HUD overlay renderer (Vertical & Horizontal layouts, 4 corners, sparkline, REC badge, toasts).

use crate::RecorderUiStatus;
use crate::atlas::FontAtlasView;
use crate::draw::DrawList;
use crate::toast::{ToastLevel, ToastQueue};
use dolphin_hud_core::format::{fmt_f32_0, fmt_f32_1, fmt_u32};
use dolphin_hud_core::math::clamp_f32;
use dolphin_hud_core::{
    FrameStats, HudConfig, HudOrientation, HudPosition, MetricType, pack_rgba8,
};
use dolphin_hud_sensors::TelemetrySnapshot;
use dolphin_hud_sys::StackString;

fn with_alpha(rgba: u32, alpha_01: f32) -> u32 {
    let a = (clamp_f32(alpha_01, 0.0, 1.0) * 255.0) as u32;
    (rgba & 0x00FF_FFFF) | (a << 24)
}

/// Formats any of the 31 metrics from either `FrameStats` (FPS/Frametime) or `TelemetrySnapshot`.
pub fn format_metric_value(
    metric: MetricType,
    snap: &TelemetrySnapshot,
    frame_stats: &FrameStats,
    out: &mut StackString<64>,
) {
    out.clear();
    match metric {
        MetricType::Fps => {
            fmt_f32_0(out, frame_stats.fps);
            let _ = out.push_str(" FPS");
        }
        MetricType::FpsAvg => {
            fmt_f32_0(out, frame_stats.fps_avg);
            let _ = out.push_str(" FPS");
        }
        MetricType::Fps1Low => {
            fmt_f32_0(out, frame_stats.fps_1pct_low);
            let _ = out.push_str(" FPS");
        }
        MetricType::Fps01Low => {
            fmt_f32_0(out, frame_stats.fps_01pct_low);
            let _ = out.push_str(" FPS");
        }
        MetricType::FrameTimes => {
            fmt_f32_1(out, frame_stats.frametime_ms);
            let _ = out.push_str(" ms");
        }
        other => snap.format_metric(other, out),
    }
}

fn metric_label_color(metric: MetricType, cfg: &HudConfig, snap: &TelemetrySnapshot) -> u32 {
    match metric {
        MetricType::Fps
        | MetricType::FpsAvg
        | MetricType::Fps1Low
        | MetricType::Fps01Low
        | MetricType::FrameTimes => cfg.colors.fps,
        MetricType::GpuTemp => {
            if snap.gpu_temp_c >= 90.0 {
                cfg.colors.critical
            } else if snap.gpu_temp_c >= 80.0 {
                cfg.colors.warn
            } else {
                cfg.colors.gpu
            }
        }
        MetricType::GpuLoad
        | MetricType::GpuClock
        | MetricType::GpuVramClock
        | MetricType::GpuVram
        | MetricType::GpuBandwidth
        | MetricType::GpuFan
        | MetricType::GpuPower
        | MetricType::GpuModel => cfg.colors.gpu,
        MetricType::CpuTemp => {
            if snap.cpu_temp_c >= 90.0 {
                cfg.colors.critical
            } else if snap.cpu_temp_c >= 80.0 {
                cfg.colors.warn
            } else {
                cfg.colors.cpu
            }
        }
        MetricType::CpuLoad
        | MetricType::CpuAllCoreLoad
        | MetricType::CpuClock
        | MetricType::CpuAllCoreClock
        | MetricType::CpuPower
        | MetricType::CpuModel => cfg.colors.cpu,
        MetricType::Ram | MetricType::GameRam | MetricType::SwapRam | MetricType::MemPressure => {
            cfg.colors.ram
        }
        MetricType::DiskTemp => {
            if snap.nvme_temp_c >= 75.0 {
                cfg.colors.critical
            } else if snap.nvme_temp_c >= 65.0 {
                cfg.colors.warn
            } else {
                cfg.colors.accent
            }
        }
        _ => cfg.colors.accent,
    }
}

fn format_rec_badge(rec: &RecorderUiStatus, out: &mut StackString<32>) {
    out.clear();
    let _ = out.push_str("● REC ");
    let mins = rec.elapsed_sec / 60;
    let secs = rec.elapsed_sec % 60;
    if mins < 10 {
        let _ = out.push('0');
    }
    fmt_u32(out, mins);
    let _ = out.push(':');
    if secs < 10 {
        let _ = out.push('0');
    }
    fmt_u32(out, secs);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    cfg: &HudConfig,
    snap: &TelemetrySnapshot,
    frame_stats: &FrameStats,
    ft_hist: &[f32],
    rec_status: &RecorderUiStatus,
    toasts: &ToastQueue,
    viewport: [f32; 2],
) {
    let font_px = clamp_f32(16.0 * cfg.font_scale, 12.0, 32.0);
    let line_h = font_px * 1.32;
    let pad = 10.0;
    let bg_color = with_alpha(cfg.colors.bg, cfg.bg_alpha);
    let border_color = with_alpha(cfg.colors.accent, (cfg.bg_alpha * 0.55).min(0.65));

    let show_graph = cfg.is_metric_enabled(MetricType::FrameTimes) && !ft_hist.is_empty();
    let show_rec = rec_status.recording;

    match cfg.orientation {
        HudOrientation::Vertical => {
            let mut row_count = 0usize;
            let mut max_label_w = 0.0f32;
            let mut max_val_w = 0.0f32;
            let mut val_buf = StackString::<64>::new();

            for &m in MetricType::ALL {
                if !cfg.is_metric_enabled(m) {
                    continue;
                }
                row_count += 1;
                let [lw, _] = dl.measure_text(atlas, m.display_name(), font_px);
                if lw > max_label_w {
                    max_label_w = lw;
                }
                format_metric_value(m, snap, frame_stats, &mut val_buf);
                let [vw, _] = dl.measure_text(atlas, val_buf.as_str(), font_px);
                if vw > max_val_w {
                    max_val_w = vw;
                }
            }

            if row_count == 0 && !show_rec {
                draw_toasts(dl, atlas, cfg, toasts, viewport, font_px);
                return;
            }

            let col_gap = 12.0;
            let panel_w = (max_label_w + col_gap + max_val_w + pad * 2.0).max(160.0);
            let graph_h = if show_graph { 28.0 + 6.0 } else { 0.0 };
            let rec_h = if show_rec { line_h + 4.0 } else { 0.0 };
            let panel_h = (row_count as f32) * line_h + graph_h + rec_h + pad * 2.0;

            let [ox, oy] = anchor_origin(cfg, viewport, panel_w, panel_h);
            dl.push_rounded_rect([ox, oy, panel_w, panel_h], cfg.rounding, bg_color);
            if cfg.bg_alpha > 0.05 {
                dl.push_border([ox, oy, panel_w, panel_h], 1.0, border_color);
            }

            let mut cy = oy + pad;
            for &m in MetricType::ALL {
                if !cfg.is_metric_enabled(m) {
                    continue;
                }
                let lcol = metric_label_color(m, cfg, snap);
                dl.push_text(atlas, [ox + pad, cy], font_px, lcol, m.display_name());
                format_metric_value(m, snap, frame_stats, &mut val_buf);
                dl.push_text(
                    atlas,
                    [ox + pad + max_label_w + col_gap, cy],
                    font_px,
                    cfg.colors.text,
                    val_buf.as_str(),
                );
                cy += line_h;
            }

            if show_graph {
                cy += 4.0;
                dl.push_sparkline(
                    [ox + pad, cy, panel_w - pad * 2.0, 26.0],
                    ft_hist,
                    0.0,
                    33.3,
                    cfg.colors.fps,
                    pack_rgba8(8, 12, 20, 180),
                );
                cy += 30.0;
            }

            if show_rec {
                let mut badge = StackString::<32>::new();
                format_rec_badge(rec_status, &mut badge);
                let blink_on = (rec_status.elapsed_sec & 1) == 0;
                let badge_col = if blink_on {
                    cfg.colors.critical
                } else {
                    pack_rgba8(180, 50, 50, 255)
                };
                dl.push_text(atlas, [ox + pad, cy + 2.0], font_px, badge_col, badge.as_str());
            }
        }
        HudOrientation::Horizontal => {
            let mut total_w = pad * 2.0;
            let mut item_count = 0usize;
            let mut val_buf = StackString::<64>::new();
            let sep_w = 14.0;

            for &m in MetricType::ALL {
                if !cfg.is_metric_enabled(m) {
                    continue;
                }
                item_count += 1;
                let [lw, _] = dl.measure_text(atlas, m.display_name(), font_px);
                format_metric_value(m, snap, frame_stats, &mut val_buf);
                let [vw, _] = dl.measure_text(atlas, val_buf.as_str(), font_px);
                total_w += lw + 6.0 + vw + sep_w;
            }

            if show_rec {
                total_w += 110.0;
            }

            if item_count == 0 && !show_rec {
                draw_toasts(dl, atlas, cfg, toasts, viewport, font_px);
                return;
            }

            let panel_w = total_w.min((viewport[0] - 16.0).max(160.0));
            let panel_h = line_h + pad * 1.4;
            let [ox, oy] = anchor_origin(cfg, viewport, panel_w, panel_h);

            dl.push_rounded_rect([ox, oy, panel_w, panel_h], cfg.rounding, bg_color);
            if cfg.bg_alpha > 0.05 {
                dl.push_border([ox, oy, panel_w, panel_h], 1.0, border_color);
            }

            dl.push_scissor([ox as i32, oy as i32, panel_w as i32, panel_h as i32]);

            let mut cx = ox + pad;
            let cy = oy + pad * 0.7;
            let max_x = ox + panel_w - pad;

            for &m in MetricType::ALL {
                if !cfg.is_metric_enabled(m) {
                    continue;
                }
                let lcol = metric_label_color(m, cfg, snap);
                let lw = dl.push_text(atlas, [cx, cy], font_px, lcol, m.display_name());
                cx += lw + 6.0;
                format_metric_value(m, snap, frame_stats, &mut val_buf);
                let vw = dl.push_text(atlas, [cx, cy], font_px, cfg.colors.text, val_buf.as_str());
                cx += vw + sep_w;
                if cx >= max_x {
                    break;
                }
            }

            if show_rec && cx < max_x {
                let mut badge = StackString::<32>::new();
                format_rec_badge(rec_status, &mut badge);
                dl.push_text(atlas, [cx, cy], font_px, cfg.colors.critical, badge.as_str());
            }

            dl.pop_scissor();
        }
    }

    draw_toasts(dl, atlas, cfg, toasts, viewport, font_px);
}

fn anchor_origin(cfg: &HudConfig, viewport: [f32; 2], panel_w: f32, panel_h: f32) -> [f32; 2] {
    let off_x = cfg.offset_x as f32;
    let off_y = cfg.offset_y as f32;
    let vw = viewport[0].max(panel_w);
    let vh = viewport[1].max(panel_h);
    match cfg.position {
        HudPosition::TopLeft => [off_x, off_y],
        HudPosition::TopRight => [(vw - panel_w - off_x).max(0.0), off_y],
        HudPosition::BottomLeft => [off_x, (vh - panel_h - off_y).max(0.0)],
        HudPosition::BottomRight => [
            (vw - panel_w - off_x).max(0.0),
            (vh - panel_h - off_y).max(0.0),
        ],
    }
}

fn draw_toasts(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    cfg: &HudConfig,
    toasts: &ToastQueue,
    viewport: [f32; 2],
    font_px: f32,
) {
    if toasts.is_empty() {
        return;
    }
    let toast_h = font_px * 1.9;
    let mut y = (viewport[1] - 20.0 - toast_h).max(16.0);
    for item in toasts.active().iter().rev() {
        let [tw, _] = dl.measure_text(atlas, item.text.as_str(), font_px * 0.9);
        let box_w = (tw + 28.0).clamp(180.0, (viewport[0] - 32.0).max(180.0));
        let x = (viewport[0] - box_w - 16.0).max(16.0);
        let bar_col = match item.level {
            ToastLevel::Info => cfg.colors.accent,
            ToastLevel::Success => cfg.colors.gpu,
            ToastLevel::Warn => cfg.colors.warn,
            ToastLevel::Error => cfg.colors.critical,
        };
        dl.push_rounded_rect([x, y, box_w, toast_h], 4.0, pack_rgba8(14, 20, 32, 235));
        dl.push_rect([x, y, 4.0, toast_h], bar_col);
        dl.push_text(
            atlas,
            [x + 12.0, y + (toast_h - font_px * 0.9) * 0.5],
            font_px * 0.9,
            cfg.colors.text,
            item.text.as_str(),
        );
        y -= toast_h + 6.0;
        if y < 16.0 {
            break;
        }
    }
}
