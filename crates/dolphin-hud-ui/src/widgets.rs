//! Immediate-mode UI widgets, input frame types, and menu action enums.

use crate::atlas::FontAtlasView;
use crate::draw::DrawList;
use dolphin_hud_core::format::fmt_f32_1;
use dolphin_hud_core::math::{clamp_f32, round_f32};
use dolphin_hud_core::pack_rgba8;
use dolphin_hud_sys::StackString;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Tab,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeybindSlot {
    ToggleMenu,
    ToggleHud,
    Screenshot,
    Record,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiAction {
    #[default]
    None,
    SaveConfig,
    ResetConfig,
    ToggleRecord,
    TakeScreenshot,
    StartKeybindCapture(KeybindSlot),
    CancelKeybindCapture,
    CloseMenu,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UiInputFrame {
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub left_down: bool,
    pub left_pressed: bool,
    pub left_released: bool,
    pub scroll_y: f32,
    pub nav_key: Option<NavKey>,
}

#[inline]
pub fn hit_test(rect: [f32; 4], x: f32, y: f32) -> bool {
    x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
}

pub fn draw_panel(dl: &mut DrawList, rect: [f32; 4], rounding: f32, bg: u32, border: u32) {
    dl.push_rounded_rect(rect, rounding, bg);
    dl.push_border(rect, 1.0, border);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_tab_bar(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    labels: &[&str],
    active: usize,
    input: &UiInputFrame,
    accent: u32,
    text_color: u32,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let tab_w = rect[2] / (labels.len() as f32);
    let mut clicked = None;

    for (i, &label) in labels.iter().enumerate() {
        let tr = [rect[0] + (i as f32) * tab_w, rect[1], tab_w, rect[3]];
        let hovered = hit_test(tr, input.mouse_x, input.mouse_y);
        let is_active = i == active;

        let bg = if is_active {
            pack_rgba8(30, 58, 86, 235)
        } else if hovered {
            pack_rgba8(24, 34, 50, 220)
        } else {
            pack_rgba8(16, 22, 34, 210)
        };
        dl.push_rect(tr, bg);
        if is_active {
            dl.push_rect([tr[0], tr[1] + tr[3] - 2.0, tr[2], 2.0], accent);
        }

        let [tw, _] = dl.measure_text(atlas, label, 15.0);
        let tx = tr[0] + ((tr[2] - tw) * 0.5).max(4.0);
        let ty = tr[1] + (tr[3] - 15.0) * 0.5;
        let col = if is_active { accent } else { text_color };
        dl.push_text(atlas, [tx, ty], 15.0, col, label);

        if hovered && input.left_pressed {
            clicked = Some(i);
        }
    }
    clicked
}

#[allow(clippy::too_many_arguments)]
pub fn draw_checkbox(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    label: &str,
    checked: bool,
    focused: bool,
    input: &UiInputFrame,
    accent: u32,
    text_color: u32,
) -> bool {
    let hovered = hit_test(rect, input.mouse_x, input.mouse_y);
    if focused || hovered {
        dl.push_rect(rect, pack_rgba8(32, 46, 68, 170));
    }

    let box_sz = 14.0f32;
    let bx = rect[0] + 4.0;
    let by = rect[1] + (rect[3] - box_sz) * 0.5;
    let box_rect = [bx, by, box_sz, box_sz];
    dl.push_rect(
        box_rect,
        if checked {
            accent
        } else {
            pack_rgba8(20, 28, 42, 230)
        },
    );
    dl.push_border(box_rect, 1.0, if focused { accent } else { pack_rgba8(90, 110, 138, 220) });
    if checked {
        dl.push_text(
            atlas,
            [bx + 2.0, by - 1.0],
            13.0,
            pack_rgba8(10, 16, 26, 255),
            "✓",
        );
    }

    dl.push_text(
        atlas,
        [bx + box_sz + 8.0, rect[1] + (rect[3] - 15.0) * 0.5],
        15.0,
        text_color,
        label,
    );

    (hovered && input.left_pressed) || (focused && input.nav_key == Some(NavKey::Enter))
}

#[allow(clippy::too_many_arguments)]
pub fn draw_slider(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    focused: bool,
    input: &UiInputFrame,
    accent: u32,
    text_color: u32,
) -> bool {
    let hovered = hit_test(rect, input.mouse_x, input.mouse_y);
    if focused || hovered {
        dl.push_rect(rect, pack_rgba8(32, 46, 68, 160));
    }

    let label_w = rect[2] * 0.42;
    let val_w = 56.0;
    let track_x = rect[0] + label_w;
    let track_w = (rect[2] - label_w - val_w - 8.0).max(40.0);
    let track_y = rect[1] + rect[3] * 0.5 - 3.0;
    let track_rect = [track_x, track_y, track_w, 6.0];

    dl.push_text(
        atlas,
        [rect[0] + 6.0, rect[1] + (rect[3] - 15.0) * 0.5],
        15.0,
        text_color,
        label,
    );

    let old = *value;
    let span = (max - min).max(0.0001);

    if focused {
        if input.nav_key == Some(NavKey::Left) {
            *value = clamp_f32(*value - step, min, max);
        } else if input.nav_key == Some(NavKey::Right) {
            *value = clamp_f32(*value + step, min, max);
        }
    }

    let interact_rect = [track_x - 4.0, rect[1], track_w + 8.0, rect[3]];
    if hit_test(interact_rect, input.mouse_x, input.mouse_y)
        && (input.left_pressed || input.left_down)
    {
        let t = clamp_f32((input.mouse_x - track_x) / track_w, 0.0, 1.0);
        let raw = min + t * span;
        let snapped = if step > 0.0 {
            min + round_f32((raw - min) / step) * step
        } else {
            raw
        };
        *value = clamp_f32(snapped, min, max);
    }

    let norm = clamp_f32((*value - min) / span, 0.0, 1.0);
    dl.push_rect(track_rect, pack_rgba8(24, 34, 52, 240));
    dl.push_rect([track_x, track_y, track_w * norm, 6.0], accent);
    let knob_x = track_x + track_w * norm - 5.0;
    dl.push_rect([knob_x, track_y - 4.0, 10.0, 14.0], text_color);

    let mut val_str = StackString::<16>::new();
    fmt_f32_1(&mut val_str, *value);
    dl.push_text(
        atlas,
        [track_x + track_w + 8.0, rect[1] + (rect[3] - 15.0) * 0.5],
        15.0,
        accent,
        val_str.as_str(),
    );

    (*value - old).abs() > 1e-5
}

#[allow(clippy::too_many_arguments)]
pub fn draw_cycle_button(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    label: &str,
    value_text: &str,
    focused: bool,
    input: &UiInputFrame,
    accent: u32,
    text_color: u32,
) -> i8 {
    let hovered = hit_test(rect, input.mouse_x, input.mouse_y);
    if focused || hovered {
        dl.push_rect(rect, pack_rgba8(32, 46, 68, 170));
    }

    dl.push_text(
        atlas,
        [rect[0] + 6.0, rect[1] + (rect[3] - 15.0) * 0.5],
        15.0,
        text_color,
        label,
    );

    let btn_w = (rect[2] * 0.48).max(80.0);
    let btn_rect = [rect[0] + rect[2] - btn_w - 4.0, rect[1] + 2.0, btn_w, rect[3] - 4.0];
    dl.push_rect(btn_rect, pack_rgba8(20, 30, 46, 235));
    dl.push_border(
        btn_rect,
        1.0,
        if focused { accent } else { pack_rgba8(70, 90, 120, 220) },
    );

    let [tw, _] = dl.measure_text(atlas, value_text, 14.0);
    let tx = btn_rect[0] + ((btn_rect[2] - tw) * 0.5).max(4.0);
    let ty = btn_rect[1] + (btn_rect[3] - 14.0) * 0.5;
    dl.push_text(atlas, [tx, ty], 14.0, accent, value_text);

    if focused {
        if input.nav_key == Some(NavKey::Left) {
            return -1;
        }
        if input.nav_key == Some(NavKey::Right) || input.nav_key == Some(NavKey::Enter) {
            return 1;
        }
    }
    if hit_test(btn_rect, input.mouse_x, input.mouse_y) && input.left_pressed {
        return 1;
    }
    0
}

#[allow(clippy::too_many_arguments)]
pub fn draw_action_button(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    label: &str,
    focused: bool,
    input: &UiInputFrame,
    bg: u32,
    accent: u32,
    text_color: u32,
) -> bool {
    let hovered = hit_test(rect, input.mouse_x, input.mouse_y);
    dl.push_rounded_rect(
        rect,
        4.0,
        if hovered || focused {
            pack_rgba8(38, 62, 94, 240)
        } else {
            bg
        },
    );
    dl.push_border(rect, 1.0, if focused || hovered { accent } else { pack_rgba8(70, 92, 122, 220) });

    let [tw, _] = dl.measure_text(atlas, label, 15.0);
    let tx = rect[0] + ((rect[2] - tw) * 0.5).max(4.0);
    let ty = rect[1] + (rect[3] - 15.0) * 0.5;
    dl.push_text(atlas, [tx, ty], 15.0, text_color, label);

    (hovered && input.left_pressed) || (focused && input.nav_key == Some(NavKey::Enter))
}

#[allow(clippy::too_many_arguments)]
pub fn draw_keybind_row(
    dl: &mut DrawList,
    atlas: &FontAtlasView,
    rect: [f32; 4],
    label: &str,
    key_text: &str,
    capturing: bool,
    focused: bool,
    input: &UiInputFrame,
    accent: u32,
    text_color: u32,
) -> bool {
    let display = if capturing { "Press key (ESC cancel)..." } else { key_text };
    draw_cycle_button(
        dl,
        atlas,
        rect,
        label,
        display,
        focused,
        input,
        if capturing { pack_rgba8(250, 204, 21, 255) } else { accent },
        text_color,
    ) != 0
}

/// Draws a crisp software crosshair/pointer cursor when the game hides the OS cursor.
pub fn draw_soft_cursor(dl: &mut DrawList, x: f32, y: f32, accent: u32) {
    let outline = pack_rgba8(8, 12, 20, 255);
    dl.push_rect([x - 1.0, y - 1.0, 4.0, 14.0], outline);
    dl.push_rect([x - 1.0, y - 1.0, 14.0, 4.0], outline);
    dl.push_rect([x, y, 2.0, 12.0], accent);
    dl.push_rect([x, y, 12.0, 2.0], accent);
}
