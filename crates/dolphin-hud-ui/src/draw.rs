//! Fixed-capacity `#![no_std]` immediate-mode GPU `DrawList` for single-pipeline HUD & menu rendering.

use crate::atlas::FontAtlasView;
use dolphin_hud_core::math::{clamp_f32, floor_f32, round_f32};

pub const MAX_VERTICES: usize = 16_384;
pub const MAX_INDICES: usize = 24_576;
pub const MAX_DRAW_CMDS: usize = 32;

const MAX_SCISSOR_STACK: usize = 8;

/// Single 20-byte vertex format shared by Vulkan & OpenGL renderers.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: u32,
}

impl HudVertex {
    pub const ZERO: Self = Self {
        pos: [0.0, 0.0],
        uv: [0.0, 0.0],
        color: 0,
    };
}

/// Scissored indexed draw call batch emitted by `DrawList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawCmd {
    pub index_offset: u32,
    pub index_count: u32,
    pub scissor: [i32; 4],
}

impl DrawCmd {
    pub const EMPTY: Self = Self {
        index_offset: 0,
        index_count: 0,
        scissor: [0, 0, 0, 0],
    };
}

/// Zero-allocation static vertex/index/command list. Overflow clips safely without panicking.
pub struct DrawList {
    vertices: [HudVertex; MAX_VERTICES],
    vertex_len: usize,
    indices: [u32; MAX_INDICES],
    index_len: usize,
    cmds: [DrawCmd; MAX_DRAW_CMDS],
    cmd_len: usize,
    scissor_stack: [[i32; 4]; MAX_SCISSOR_STACK],
    scissor_depth: usize,
    white_uv: [f32; 2],
}

impl Default for DrawList {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawList {
    /// Zero-initialized `DrawList` so `static DRAW_LIST` resides in `.bss` (0 bytes on disk).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            vertices: [HudVertex::ZERO; MAX_VERTICES],
            vertex_len: 0,
            indices: [0; MAX_INDICES],
            index_len: 0,
            cmds: [DrawCmd::EMPTY; MAX_DRAW_CMDS],
            cmd_len: 0,
            scissor_stack: [[0; 4]; MAX_SCISSOR_STACK],
            scissor_depth: 0,
            white_uv: [0.0, 0.0],
        }
    }

    pub fn clear(&mut self) {
        self.vertex_len = 0;
        self.index_len = 0;
        self.cmd_len = 0;
        if self.scissor_depth > 1 {
            self.scissor_depth = 1;
        }
    }

    /// Sets the default full-screen scissor rectangle and resets the scissor stack.
    pub fn set_viewport(&mut self, width: i32, height: i32) {
        self.scissor_stack[0] = [0, 0, width.max(0), height.max(0)];
        self.scissor_depth = 1;
    }

    /// Updates the UV coordinate used for solid untextured primitives.
    #[inline]
    pub fn set_white_uv(&mut self, uv: [f32; 2]) {
        self.white_uv = uv;
    }

    #[inline]
    pub fn vertices(&self) -> &[HudVertex] {
        &self.vertices[..self.vertex_len]
    }

    #[inline]
    pub fn indices(&self) -> &[u32] {
        &self.indices[..self.index_len]
    }

    #[inline]
    pub fn cmds(&self) -> &[DrawCmd] {
        &self.cmds[..self.cmd_len]
    }

    #[inline]
    fn current_scissor(&self) -> [i32; 4] {
        if self.scissor_depth == 0 {
            [0, 0, 16_384, 16_384]
        } else {
            self.scissor_stack[self.scissor_depth - 1]
        }
    }

    /// Pushes a scissor rect `[x, y, w, h]` intersected with the current scissor.
    pub fn push_scissor(&mut self, rect: [i32; 4]) {
        if self.scissor_depth == 0 {
            self.scissor_stack[0] = [0, 0, 16_384, 16_384];
            self.scissor_depth = 1;
        }
        if self.scissor_depth >= MAX_SCISSOR_STACK {
            return;
        }
        let cur = self.current_scissor();
        let x0 = cur[0].max(rect[0]);
        let y0 = cur[1].max(rect[1]);
        let x1 = (cur[0].saturating_add(cur[2])).min(rect[0].saturating_add(rect[2]));
        let y1 = (cur[1].saturating_add(cur[3])).min(rect[1].saturating_add(rect[3]));
        let clipped = [
            x0,
            y0,
            x1.saturating_sub(x0).max(0),
            y1.saturating_sub(y0).max(0),
        ];
        self.scissor_stack[self.scissor_depth] = clipped;
        self.scissor_depth += 1;
    }

    pub fn pop_scissor(&mut self) {
        if self.scissor_depth > 1 {
            self.scissor_depth -= 1;
        }
    }

    fn ensure_cmd_for_current_scissor(&mut self) -> Option<usize> {
        let sc = self.current_scissor();
        if self.cmd_len > 0 && self.cmds[self.cmd_len - 1].scissor == sc {
            return Some(self.cmd_len - 1);
        }
        if self.cmd_len >= MAX_DRAW_CMDS {
            return None;
        }
        let idx = self.cmd_len;
        self.cmds[idx] = DrawCmd {
            index_offset: self.index_len as u32,
            index_count: 0,
            scissor: sc,
        };
        self.cmd_len += 1;
        Some(idx)
    }

    /// Pushes a textured or solid quad (`rect = [x, y, w, h]`, `uv = [u0, v0, u1, v1]`).
    /// Clips silently if vertex, index, or command buffers are full.
    pub fn push_quad(&mut self, rect: [f32; 4], uv: [f32; 4], color: u32) {
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        if self.vertex_len + 4 > MAX_VERTICES || self.index_len + 6 > MAX_INDICES {
            return;
        }
        let Some(cmd_idx) = self.ensure_cmd_for_current_scissor() else {
            return;
        };

        let base = self.vertex_len as u32;
        let x0 = rect[0];
        let y0 = rect[1];
        let x1 = x0 + rect[2];
        let y1 = y0 + rect[3];

        self.vertices[self.vertex_len] = HudVertex {
            pos: [x0, y0],
            uv: [uv[0], uv[1]],
            color,
        };
        self.vertices[self.vertex_len + 1] = HudVertex {
            pos: [x1, y0],
            uv: [uv[2], uv[1]],
            color,
        };
        self.vertices[self.vertex_len + 2] = HudVertex {
            pos: [x1, y1],
            uv: [uv[2], uv[3]],
            color,
        };
        self.vertices[self.vertex_len + 3] = HudVertex {
            pos: [x0, y1],
            uv: [uv[0], uv[3]],
            color,
        };
        self.vertex_len += 4;

        self.indices[self.index_len] = base;
        self.indices[self.index_len + 1] = base + 1;
        self.indices[self.index_len + 2] = base + 2;
        self.indices[self.index_len + 3] = base;
        self.indices[self.index_len + 4] = base + 2;
        self.indices[self.index_len + 5] = base + 3;
        self.index_len += 6;

        self.cmds[cmd_idx].index_count += 6;
    }

    /// Pushes a solid colored rectangle `[x, y, w, h]`.
    #[inline]
    pub fn push_rect(&mut self, rect: [f32; 4], color: u32) {
        let [u, v] = if self.white_uv == [0.0, 0.0] {
            [2.0 / 512.0, 2.0 / 512.0]
        } else {
            self.white_uv
        };
        self.push_quad(rect, [u, v, u, v], color);
    }

    /// Pushes a chamfered/rounded rectangle `[x, y, w, h]` using 3 horizontal bands.
    pub fn push_rounded_rect(&mut self, rect: [f32; 4], radius: f32, color: u32) {
        let r = clamp_f32(radius, 0.0, (rect[2] * 0.5).min(rect[3] * 0.5));
        if r < 1.0 {
            self.push_rect(rect, color);
            return;
        }
        let [x, y, w, h] = rect;
        let inset = floor_f32(r * 0.65).max(1.0);
        // Top band
        self.push_rect([x + inset, y, w - 2.0 * inset, inset], color);
        // Center body
        self.push_rect([x, y + inset, w, h - 2.0 * inset], color);
        // Bottom band
        self.push_rect([x + inset, y + h - inset, w - 2.0 * inset, inset], color);
    }

    /// Pushes a 1px+ outline border around `[x, y, w, h]`.
    pub fn push_border(&mut self, rect: [f32; 4], thickness: f32, color: u32) {
        let t = thickness.max(1.0);
        let [x, y, w, h] = rect;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.push_rect([x, y, w, t], color);
        self.push_rect([x, y + h - t, w, t], color);
        self.push_rect([x, y + t, t, (h - 2.0 * t).max(0.0)], color);
        self.push_rect([x + w - t, y + t, t, (h - 2.0 * t).max(0.0)], color);
    }

    /// Measures `[width, height]` of `text` rendered at `px` using `atlas`.
    #[must_use]
    pub fn measure_text(&self, atlas: &FontAtlasView, text: &str, px: f32) -> [f32; 2] {
        let target_px = FontAtlasView::snap_baked_px(round_f32(px).max(8.0) as u16);
        let scale = px / (target_px as f32);
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(g) = atlas.lookup(ch, target_px) {
                width += g.advance * scale;
            } else {
                width += px * 0.55;
            }
        }
        [width, px * 1.2]
    }

    /// Renders `text` at top-left `pos = [x, y]` with pixel size `px`, returning advance width.
    pub fn push_text(
        &mut self,
        atlas: &FontAtlasView,
        pos: [f32; 2],
        px: f32,
        color: u32,
        text: &str,
    ) -> f32 {
        let target_px = FontAtlasView::snap_baked_px(round_f32(px).max(8.0) as u16);
        let scale = px / (target_px as f32);
        let baseline_y = pos[1] + px * 0.85;
        let mut cursor_x = pos[0];

        for ch in text.chars() {
            if let Some(g) = atlas.lookup(ch, target_px) {
                if g.width > 0.0 && g.height > 0.0 {
                    let gx = floor_f32(cursor_x + g.bearing_x * scale);
                    let gy = floor_f32(baseline_y - g.bearing_y * scale);
                    let gw = g.width * scale;
                    let gh = g.height * scale;
                    self.push_quad([gx, gy, gw, gh], [g.u0, g.v0, g.u1, g.v1], color);
                }
                cursor_x += g.advance * scale;
            } else {
                cursor_x += px * 0.55;
            }
        }
        cursor_x - pos[0]
    }

    /// Draws a compact frametime sparkline bar graph inside `rect = [x, y, w, h]`.
    pub fn push_sparkline(
        &mut self,
        rect: [f32; 4],
        samples: &[f32],
        min_val: f32,
        max_val: f32,
        bar_color: u32,
        bg_color: u32,
    ) {
        self.push_rect(rect, bg_color);
        if samples.is_empty() || rect[2] <= 2.0 || rect[3] <= 2.0 {
            return;
        }
        let span = (max_val - min_val).max(0.001);
        let inner_x = rect[0] + 1.0;
        let inner_y = rect[1] + 1.0;
        let inner_w = rect[2] - 2.0;
        let inner_h = rect[3] - 2.0;
        let bar_w = (inner_w / (samples.len() as f32)).max(1.0);

        for (i, &v) in samples.iter().enumerate() {
            let norm = clamp_f32((v - min_val) / span, 0.05, 1.0);
            let bh = inner_h * norm;
            let bx = inner_x + (i as f32) * bar_w;
            if bx >= inner_x + inner_w {
                break;
            }
            let w_clamped = bar_w.min(inner_x + inner_w - bx);
            self.push_rect([bx, inner_y + (inner_h - bh), w_clamped, bh], bar_color);
        }
    }
}
