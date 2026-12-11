//! Pre-baked compile-time R8 font atlases for JetBrainsMono, Poppins, and FiraCode.

use dolphin_hud_core::FontChoice;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphMetric {
    pub ch: u32,
    pub px: u16,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub width: f32,
    pub height: f32,
    pub bearing_x: f32,
    pub bearing_y: f32,
    pub advance: f32,
}

mod baked {
    use super::GlyphMetric;
    include!(concat!(env!("OUT_DIR"), "/font_atlas.rs"));
}

/// Read-only view of a single pre-baked `R8_UNORM` font atlas.
#[derive(Debug, Clone, Copy)]
pub struct FontAtlasView {
    pub width: u32,
    pub height: u32,
    pub pixels_r8: &'static [u8],
    pub glyphs: &'static [GlyphMetric],
}

impl FontAtlasView {
    /// Returns the UV coordinates pointing to the center of the `4×4` solid white corner patch.
    #[inline]
    pub fn white_uv(&self) -> [f32; 2] {
        [2.0 / (self.width as f32), 2.0 / (self.height as f32)]
    }

    /// Chooses the baked pixel size closest to `px` (`18` or `28`).
    #[inline]
    pub const fn snap_baked_px(px: u16) -> u16 {
        if px <= 22 { 18 } else { 28 }
    }

    /// Looks up glyph metrics for `ch` at pixel size `px` (snapping to 18px or 28px).
    pub fn lookup(&self, ch: char, px: u16) -> Option<GlyphMetric> {
        let target_px = Self::snap_baked_px(px);
        let key = (target_px, ch as u32);
        self.glyphs
            .binary_search_by_key(&key, |g| (g.px, g.ch))
            .ok()
            .map(|idx| self.glyphs[idx])
    }
}

/// Returns the pre-baked `R8_UNORM` font atlas view for the selected `FontChoice`.
#[must_use]
pub const fn font_atlas_r8(font: FontChoice) -> FontAtlasView {
    match font {
        FontChoice::JetBrainsMono => FontAtlasView {
            width: baked::ATLAS_JETBRAINS_W,
            height: baked::ATLAS_JETBRAINS_H,
            pixels_r8: baked::ATLAS_JETBRAINS_PIXELS,
            glyphs: baked::ATLAS_JETBRAINS_GLYPHS,
        },
        FontChoice::Poppins => FontAtlasView {
            width: baked::ATLAS_POPPINS_W,
            height: baked::ATLAS_POPPINS_H,
            pixels_r8: baked::ATLAS_POPPINS_PIXELS,
            glyphs: baked::ATLAS_POPPINS_GLYPHS,
        },
        FontChoice::FiraCode => FontAtlasView {
            width: baked::ATLAS_FIRACODE_W,
            height: baked::ATLAS_FIRACODE_H,
            pixels_r8: baked::ATLAS_FIRACODE_PIXELS,
            glyphs: baked::ATLAS_FIRACODE_GLYPHS,
        },
    }
}
