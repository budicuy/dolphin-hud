//! Zero-allocation formatting helpers targeting `dolphin_hud_sys::StackString`.

use crate::math::abs_f32;
use dolphin_hud_sys::StackString;

/// Appends an unsigned 64-bit decimal integer to `out`.
pub fn fmt_u64<const N: usize>(out: &mut StackString<N>, mut val: u64) {
    if val == 0 {
        let _ = out.push('0');
        return;
    }
    let mut digits = [0u8; 20];
    let mut len = 0usize;
    while val > 0 {
        digits[len] = b'0' + (val % 10) as u8;
        val /= 10;
        len += 1;
    }
    while len > 0 {
        len -= 1;
        let _ = out.push(digits[len] as char);
    }
}

/// Appends an unsigned 32-bit decimal integer to `out`.
#[inline]
pub fn fmt_u32<const N: usize>(out: &mut StackString<N>, val: u32) {
    fmt_u64(out, val as u64);
}

/// Appends a signed 32-bit decimal integer to `out`.
pub fn fmt_i32<const N: usize>(out: &mut StackString<N>, val: i32) {
    if val < 0 {
        let _ = out.push('-');
        fmt_u64(out, val.unsigned_abs() as u64);
    } else {
        fmt_u64(out, val as u64);
    }
}

/// Appends an unsigned 32-bit integer as 8 uppercase hexadecimal digits (no `0x` prefix).
pub fn fmt_hex_u32<const N: usize>(out: &mut StackString<N>, val: u32) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for shift in (0..8).rev() {
        let nibble = ((val >> (shift * 4)) & 0xF) as usize;
        let _ = out.push(HEX[nibble] as char);
    }
}

/// Appends a fixed-point decimal representation of `val` with `decimals` fractional digits (0..=6).
pub fn fmt_f32_fixed<const N: usize>(out: &mut StackString<N>, val: f32, decimals: u8) {
    if val.is_nan() {
        let _ = out.push_str("NaN");
        return;
    }
    if val.is_infinite() {
        if val.is_sign_negative() {
            let _ = out.push_str("-Inf");
        } else {
            let _ = out.push_str("Inf");
        }
        return;
    }

    let dec = if decimals > 6 { 6 } else { decimals };
    let mut scale_u64 = 1u64;
    for _ in 0..dec {
        scale_u64 *= 10;
    }

    let neg = val < 0.0;
    let abs_v = abs_f32(val) as f64;
    let scaled_f = abs_v * (scale_u64 as f64) + 0.5;
    let scaled = if scaled_f >= (u64::MAX as f64) {
        u64::MAX
    } else {
        scaled_f as u64
    };

    if neg && scaled > 0 {
        let _ = out.push('-');
    }

    let int_part = scaled / scale_u64;
    fmt_u64(out, int_part);

    if dec > 0 {
        let _ = out.push('.');
        let mut frac = scaled % scale_u64;
        let mut div = scale_u64 / 10;
        for _ in 0..dec {
            let digit = (frac / div) as u8;
            let _ = out.push((b'0' + digit) as char);
            frac %= div;
            if div > 1 {
                div /= 10;
            }
        }
    }
}

/// Appends `val` rounded to the nearest integer.
#[inline]
pub fn fmt_f32_0<const N: usize>(out: &mut StackString<N>, val: f32) {
    fmt_f32_fixed(out, val, 0);
}

/// Appends `val` formatted with 1 decimal digit (e.g. `68.5`).
#[inline]
pub fn fmt_f32_1<const N: usize>(out: &mut StackString<N>, val: f32) {
    fmt_f32_fixed(out, val, 1);
}

/// Appends `val` formatted with 2 decimal digits (e.g. `16.67`).
#[inline]
pub fn fmt_f32_2<const N: usize>(out: &mut StackString<N>, val: f32) {
    fmt_f32_fixed(out, val, 2);
}

/// Appends `val` formatted with 3 decimal digits (e.g. `0.720`).
#[inline]
pub fn fmt_f32_3<const N: usize>(out: &mut StackString<N>, val: f32) {
    fmt_f32_fixed(out, val, 3);
}
