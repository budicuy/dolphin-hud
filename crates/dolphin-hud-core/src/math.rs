//! Pure `#![no_std]` `f32` math helpers without external `libm` dependency.

use core::f32::consts::{LN_2, LOG2_E, SQRT_2};

const F32_INT_THRESHOLD: f32 = 8_388_608.0; // 2^23

#[inline]
pub const fn abs_f32(x: f32) -> f32 {
    f32::from_bits(x.to_bits() & 0x7FFF_FFFF)
}

#[inline]
pub fn min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a <= b {
        a
    } else {
        b
    }
}

#[inline]
pub fn max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a >= b {
        a
    } else {
        b
    }
}

/// NaN-safe clamp returning `min` if `x` is NaN or `< min`, and `max` if `x > max`.
#[inline]
pub fn clamp_f32(x: f32, min: f32, max: f32) -> f32 {
    if x.is_nan() || x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

#[inline]
pub fn trunc_f32(x: f32) -> f32 {
    if !x.is_finite() || abs_f32(x) >= F32_INT_THRESHOLD {
        return x;
    }
    (x as i32) as f32
}

#[inline]
pub fn floor_f32(x: f32) -> f32 {
    if !x.is_finite() || abs_f32(x) >= F32_INT_THRESHOLD {
        return x;
    }
    let t = (x as i32) as f32;
    if x < t { t - 1.0 } else { t }
}

#[inline]
pub fn ceil_f32(x: f32) -> f32 {
    if !x.is_finite() || abs_f32(x) >= F32_INT_THRESHOLD {
        return x;
    }
    let t = (x as i32) as f32;
    if x > t { t + 1.0 } else { t }
}

/// Rounds to the nearest integer, ties away from zero (matches `std` `f32::round`).
#[inline]
pub fn round_f32(x: f32) -> f32 {
    if !x.is_finite() || abs_f32(x) >= F32_INT_THRESHOLD {
        return x;
    }
    let t = trunc_f32(x);
    if abs_f32(x - t) >= 0.5 {
        if x >= 0.0 { t + 1.0 } else { t - 1.0 }
    } else {
        t
    }
}

/// Fast `#![no_std]` square root using IEEE-754 initial estimate + Newton-Raphson refinement.
pub fn sqrt_f32(mut x: f32) -> f32 {
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    if x == 0.0 || x.is_infinite() {
        return x;
    }
    let mut post_scale = 1.0f32;
    if x < f32::MIN_POSITIVE {
        x *= 16_777_216.0; // 2^24
        post_scale = 1.0 / 4096.0; // 2^-12
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1FC0_0000);
    // 4 Newton-Raphson iterations converge to full f32 precision.
    for _ in 0..4 {
        y = 0.5 * (y + x / y);
    }
    y * post_scale
}

/// Base-2 logarithm accurate to ~1e-7 across normal and subnormal positive `f32` values.
pub fn log2_f32(mut x: f32) -> f32 {
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    if x == 0.0 {
        return f32::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f32::INFINITY;
    }

    let mut exp_bias_adjust = 0i32;
    if x < f32::MIN_POSITIVE {
        x *= 16_777_216.0; // 2^24
        exp_bias_adjust = -24;
    }

    let bits = x.to_bits();
    let mut e = ((bits >> 23) & 0xFF) as i32 - 127 + exp_bias_adjust;
    let mut m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);

    if m > SQRT_2 {
        m *= 0.5;
        e += 1;
    }

    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let poly = 1.0 + t2 * (1.0 / 3.0 + t2 * (1.0 / 5.0 + t2 * (1.0 / 7.0 + t2 * (1.0 / 9.0))));
    let ln_m = 2.0 * t * poly;

    (e as f32) + ln_m * LOG2_E
}

/// Base-2 exponential accurate to ~1e-7 across the full `f32` range.
pub fn exp2_f32(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    if x >= 128.0 {
        return f32::INFINITY;
    }
    if x <= -150.0 {
        return 0.0;
    }

    let k = round_f32(x) as i32;
    let f = x - (k as f32);
    let u = f * LN_2;

    // Degree-7 Horner polynomial for e^u on |u| <= 0.3466
    let p = 1.0
        + u * (1.0
            + u * (0.5
                + u * (1.0 / 6.0
                    + u * (1.0 / 24.0
                        + u * (1.0 / 120.0 + u * (1.0 / 720.0 + u * (1.0 / 5040.0)))))));

    if k > 127 {
        // k == 128 for x in [127.5, 128.0): split as (p * 2.0) * 2^127 to avoid Inf exponent bits.
        let scale = f32::from_bits(254u32 << 23); // 2^127
        (p * 2.0) * scale
    } else if k >= -126 {
        let scale = f32::from_bits(((k + 127) as u32) << 23);
        p * scale
    } else {
        // Subnormal range: split scaling into 2^-126 * 2^(k + 126)
        let s1 = f32::from_bits(1u32 << 23); // 2^-126
        let s2 = f32::from_bits(((k + 126 + 127) as u32) << 23);
        (p * s1) * s2
    }
}

/// Computes `base^exp` for non-negative `base` using `exp2_f32(exp * log2_f32(base))`.
/// Accurate enough for ST.2084 PQ, sRGB, and gamma transfer curve calculations.
pub fn powf_approx(base: f32, exp: f32) -> f32 {
    if exp == 0.0 || base == 1.0 {
        return 1.0;
    }
    if base.is_nan() || exp.is_nan() {
        return f32::NAN;
    }
    if base == 0.0 {
        return if exp > 0.0 { 0.0 } else { f32::INFINITY };
    }
    if base < 0.0 {
        return f32::NAN;
    }
    exp2_f32(exp * log2_f32(base))
}
