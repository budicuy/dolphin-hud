use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;

const ATLAS_WIDTH: usize = 512;
const ATLAS_MAX_HEIGHT: usize = 512;
const SIZES: &[u16] = &[18, 28];

const EXTRA_CHARS: &[char] = &[
    '°', 'µ', '–', '•', '▲', '▼', '◀', '▶', '✓', '✕', '●', '■',
];

struct BakedGlyph {
    ch: u32,
    px: u16,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    width: f32,
    height: f32,
    bearing_x: f32,
    bearing_y: f32,
    advance: f32,
}

struct Rasterized {
    width: usize,
    height: usize,
    bearing_x: f32,
    bearing_y: f32,
    advance: f32,
    pixels: Vec<u8>,
}

fn collect_charset() -> Vec<char> {
    let mut chars = Vec::with_capacity(128);
    for c in 0x20u8..=0x7Eu8 {
        chars.push(c as char);
    }
    for &ch in EXTRA_CHARS {
        if !chars.contains(&ch) {
            chars.push(ch);
        }
    }
    chars.sort_unstable();
    chars
}

/// Deterministic geometric fallback for UI symbols missing from a specific TTF.
fn synthesize_symbol(ch: char, px: u16) -> Option<Rasterized> {
    let sz = (px as usize).clamp(10, 32);
    let side = (sz * 3) / 4;
    let side = side.max(8);
    let mut buf = vec![0u8; side * side];
    let fside = side as f32;
    let cx = (fside - 1.0) * 0.5;
    let cy = (fside - 1.0) * 0.5;
    let r = fside * 0.42;

    match ch {
        '●' => {
            for y in 0..side {
                for x in 0..side {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let d = (dx * dx + dy * dy).sqrt();
                    let a = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                    buf[y * side + x] = a;
                }
            }
        }
        '•' => {
            let r_small = fside * 0.24;
            for y in 0..side {
                for x in 0..side {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let d = (dx * dx + dy * dy).sqrt();
                    let a = ((r_small + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                    buf[y * side + x] = a;
                }
            }
        }
        '■' => {
            let pad = (side / 6).max(1);
            for y in pad..(side - pad) {
                for x in pad..(side - pad) {
                    buf[y * side + x] = 255;
                }
            }
        }
        '°' => {
            let r_out = fside * 0.28;
            let r_in = fside * 0.14;
            let ocx = fside * 0.45;
            let ocy = fside * 0.30;
            for y in 0..side {
                for x in 0..side {
                    let dx = x as f32 - ocx;
                    let dy = y as f32 - ocy;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d <= r_out && d >= r_in {
                        buf[y * side + x] = 255;
                    }
                }
            }
        }
        '▲' | '▼' | '◀' | '▶' => {
            for y in 1..(side - 1) {
                for x in 1..(side - 1) {
                    let nx = (x as f32) / (fside - 1.0);
                    let ny = (y as f32) / (fside - 1.0);
                    let inside = match ch {
                        '▲' => (nx - 0.5).abs() <= ny * 0.48,
                        '▼' => (nx - 0.5).abs() <= (1.0 - ny) * 0.48,
                        '◀' => (ny - 0.5).abs() <= nx * 0.48,
                        '▶' => (ny - 0.5).abs() <= (1.0 - nx) * 0.48,
                        _ => false,
                    };
                    if inside {
                        buf[y * side + x] = 255;
                    }
                }
            }
        }
        '✓' => {
            let thick = (fside * 0.14).max(1.2);
            for y in 0..side {
                for x in 0..side {
                    let fx = x as f32 / fside;
                    let fy = y as f32 / fside;
                    let d1 = dist_to_segment(fx, fy, 0.16, 0.54, 0.40, 0.78) * fside;
                    let d2 = dist_to_segment(fx, fy, 0.40, 0.78, 0.84, 0.24) * fside;
                    if d1 <= thick || d2 <= thick {
                        buf[y * side + x] = 255;
                    }
                }
            }
        }
        '✕' => {
            let thick = (fside * 0.12).max(1.2);
            for y in 0..side {
                for x in 0..side {
                    let fx = x as f32 / fside;
                    let fy = y as f32 / fside;
                    let d1 = dist_to_segment(fx, fy, 0.2, 0.2, 0.8, 0.8) * fside;
                    let d2 = dist_to_segment(fx, fy, 0.8, 0.2, 0.2, 0.8) * fside;
                    if d1 <= thick || d2 <= thick {
                        buf[y * side + x] = 255;
                    }
                }
            }
        }
        '–' => {
            let y0 = side / 2;
            let y1 = (y0 + 2).min(side);
            for y in y0..y1 {
                for x in 1..(side - 1) {
                    buf[y * side + x] = 255;
                }
            }
        }
        _ => return None,
    }

    Some(Rasterized {
        width: side,
        height: side,
        bearing_x: 1.0,
        bearing_y: (side as f32) * 0.85,
        advance: (side as f32) + 2.0,
        pixels: buf,
    })
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 <= 1e-6 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
    let qx = ax + t * abx;
    let qy = ay + t * aby;
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

fn rasterize_glyph(
    ctx: &mut ScaleContext,
    font: FontRef<'_>,
    fallback_font: Option<FontRef<'_>>,
    ch: char,
    px: u16,
) -> Option<Rasterized> {
    let mut chosen_font = font;
    let mut gid = font.charmap().map(ch);
    if gid == 0
        && let Some(fb) = fallback_font
    {
        let fb_gid = fb.charmap().map(ch);
        if fb_gid != 0 {
            chosen_font = fb;
            gid = fb_gid;
        }
    }

    if gid == 0 {
        return synthesize_symbol(ch, px);
    }

    let gm = chosen_font.glyph_metrics(&[]).scale(px as f32);
    let advance = gm.advance_width(gid);

    let mut scaler = ctx.builder(chosen_font).size(px as f32).hint(true).build();
    let img = Render::new(&[Source::Outline])
        .format(Format::Alpha)
        .render(&mut scaler, gid);

    if let Some(img) = img {
        Some(Rasterized {
            width: img.placement.width as usize,
            height: img.placement.height as usize,
            bearing_x: img.placement.left as f32,
            bearing_y: img.placement.top as f32,
            advance,
            pixels: img.data,
        })
    } else {
        // Whitespace (e.g. ' ') has valid advance but empty bitmap
        Some(Rasterized {
            width: 0,
            height: 0,
            bearing_x: 0.0,
            bearing_y: 0.0,
            advance,
            pixels: Vec::new(),
        })
    }
}

struct PendingGlyph {
    ch: u32,
    px: u16,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    bearing_x: f32,
    bearing_y: f32,
    advance: f32,
}

fn bake_font(
    ttf_path: &Path,
    fallback_bytes: Option<&[u8]>,
    bin_out_path: &Path,
) -> (usize, usize, Vec<BakedGlyph>) {
    let font_bytes = fs::read(ttf_path)
        .unwrap_or_else(|e| panic!("failed to read font {}: {e}", ttf_path.display()));
    let font = FontRef::from_index(&font_bytes, 0)
        .unwrap_or_else(|| panic!("invalid TTF {}", ttf_path.display()));
    let fallback_font = fallback_bytes.and_then(|b| FontRef::from_index(b, 0));

    let chars = collect_charset();
    let mut ctx = ScaleContext::new();

    let mut pixels = vec![0u8; ATLAS_WIDTH * ATLAS_MAX_HEIGHT];
    // 4x4 solid white texel patch at (0,0) for solid quads, borders, sliders, sparklines
    for y in 0..4 {
        for x in 0..4 {
            pixels[y * ATLAS_WIDTH + x] = 255;
        }
    }

    let mut cursor_x = 6usize;
    let mut cursor_y = 1usize;
    let mut shelf_h = 5usize;

    let mut pending: Vec<PendingGlyph> = Vec::new();

    for &px in SIZES {
        for &ch in &chars {
            let Some(r) = rasterize_glyph(&mut ctx, font, fallback_font, ch, px) else {
                continue;
            };
            if r.width == 0 || r.height == 0 {
                pending.push(PendingGlyph {
                    ch: ch as u32,
                    px,
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                    bearing_x: r.bearing_x,
                    bearing_y: r.bearing_y,
                    advance: r.advance,
                });
                continue;
            }

            if cursor_x + r.width + 1 >= ATLAS_WIDTH {
                cursor_x = 1;
                cursor_y += shelf_h + 1;
                shelf_h = 0;
            }
            assert!(
                cursor_y + r.height < ATLAS_MAX_HEIGHT,
                "font atlas overflow for {} at {}px",
                ttf_path.display(),
                px
            );

            for gy in 0..r.height {
                let dst_off = (cursor_y + gy) * ATLAS_WIDTH + cursor_x;
                let src_off = gy * r.width;
                pixels[dst_off..dst_off + r.width]
                    .copy_from_slice(&r.pixels[src_off..src_off + r.width]);
            }

            pending.push(PendingGlyph {
                ch: ch as u32,
                px,
                x: cursor_x,
                y: cursor_y,
                w: r.width,
                h: r.height,
                bearing_x: r.bearing_x,
                bearing_y: r.bearing_y,
                advance: r.advance,
            });

            cursor_x += r.width + 1;
            if r.height > shelf_h {
                shelf_h = r.height;
            }
        }
    }

    let used_height = (cursor_y + shelf_h + 1).max(256);
    let atlas_height = (used_height.div_ceil(64) * 64).min(ATLAS_MAX_HEIGHT);
    pixels.truncate(ATLAS_WIDTH * atlas_height);
    fs::write(bin_out_path, &pixels).expect("write atlas bin");

    let inv_w = 1.0 / (ATLAS_WIDTH as f32);
    let inv_h = 1.0 / (atlas_height as f32);

    let mut glyphs: Vec<BakedGlyph> = pending
        .into_iter()
        .map(|g| BakedGlyph {
            ch: g.ch,
            px: g.px,
            u0: (g.x as f32) * inv_w,
            v0: (g.y as f32) * inv_h,
            u1: ((g.x + g.w) as f32) * inv_w,
            v1: ((g.y + g.h) as f32) * inv_h,
            width: g.w as f32,
            height: g.h as f32,
            bearing_x: g.bearing_x,
            bearing_y: g.bearing_y,
            advance: g.advance,
        })
        .collect();

    glyphs.sort_unstable_by_key(|g| (g.px, g.ch));
    (ATLAS_WIDTH, atlas_height, glyphs)
}

fn write_glyph_table(out: &mut String, const_name: &str, glyphs: &[BakedGlyph]) {
    use std::fmt::Write;
    writeln!(out, "pub const {const_name}: &[GlyphMetric] = &[").unwrap();
    for g in glyphs {
        writeln!(
            out,
            "    GlyphMetric {{ ch: {}, px: {}, u0: {:.6}, v0: {:.6}, u1: {:.6}, v1: {:.6}, width: {:.2}, height: {:.2}, bearing_x: {:.2}, bearing_y: {:.2}, advance: {:.2} }},",
            g.ch, g.px, g.u0, g.v0, g.u1, g.v1, g.width, g.height, g.bearing_x, g.bearing_y, g.advance
        )
        .unwrap();
    }
    writeln!(out, "];\n").unwrap();
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let fonts_dir = manifest_dir.join("../../assets/fonts");

    println!("cargo:rerun-if-changed=build.rs");

    let jb_path = fonts_dir.join("JetBrainsMono-Bold.ttf");
    let pop_path = fonts_dir.join("Poppins-Bold.ttf");
    let fira_path = fonts_dir.join("FiraCode-Bold.ttf");

    for p in [&jb_path, &pop_path, &fira_path] {
        println!("cargo:rerun-if-changed={}", p.display());
    }

    let jb_bytes = fs::read(&jb_path).expect("read JetBrainsMono-Bold.ttf");

    let (jb_w, jb_h, jb_glyphs) = bake_font(&jb_path, None, &out_dir.join("atlas_jetbrains.bin"));
    let (pop_w, pop_h, pop_glyphs) = bake_font(
        &pop_path,
        Some(&jb_bytes),
        &out_dir.join("atlas_poppins.bin"),
    );
    let (fira_w, fira_h, fira_glyphs) = bake_font(
        &fira_path,
        Some(&jb_bytes),
        &out_dir.join("atlas_firacode.bin"),
    );

    let mut code = String::with_capacity(64 * 1024);
    use std::fmt::Write;
    writeln!(
        &mut code,
        "pub const ATLAS_JETBRAINS_W: u32 = {jb_w};\n\
         pub const ATLAS_JETBRAINS_H: u32 = {jb_h};\n\
         pub const ATLAS_JETBRAINS_PIXELS: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/atlas_jetbrains.bin\"));\n\n\
         pub const ATLAS_POPPINS_W: u32 = {pop_w};\n\
         pub const ATLAS_POPPINS_H: u32 = {pop_h};\n\
         pub const ATLAS_POPPINS_PIXELS: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/atlas_poppins.bin\"));\n\n\
         pub const ATLAS_FIRACODE_W: u32 = {fira_w};\n\
         pub const ATLAS_FIRACODE_H: u32 = {fira_h};\n\
         pub const ATLAS_FIRACODE_PIXELS: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/atlas_firacode.bin\"));\n"
    )
    .unwrap();

    write_glyph_table(&mut code, "ATLAS_JETBRAINS_GLYPHS", &jb_glyphs);
    write_glyph_table(&mut code, "ATLAS_POPPINS_GLYPHS", &pop_glyphs);
    write_glyph_table(&mut code, "ATLAS_FIRACODE_GLYPHS", &fira_glyphs);

    fs::write(out_dir.join("font_atlas.rs"), code).expect("write font_atlas.rs");
}
