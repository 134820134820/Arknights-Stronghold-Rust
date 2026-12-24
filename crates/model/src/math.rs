// sin, cos and atan2 follow fdlibm 5.3. Keep the operation order: it decides the exact result. The one
// departure is the reduction of large angles: above 2^20 * pi/2, `reduce` takes the angle modulo the
// double nearest 2 pi, so the result drifts with the size of the angle. Battle angles stay far below that.
//
// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
// Developed at SunPro and SunSoft, Sun Microsystems, Inc. businesses.
// Permission to use, copy, modify, and distribute this software is freely granted,
// provided that this notice is preserved.

// The constants keep the digits of the original.
#![allow(clippy::approx_constant, clippy::excessive_precision)]

const NPIO2_HW: [u32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];
const ATAN_HI: [f64; 4] = [
    4.63647609000806093515e-01,
    7.85398163397448278999e-01,
    9.82793723247329054082e-01,
    1.57079632679489655800e+00,
];
const ATAN_LO: [f64; 4] = [
    2.26987774529616870924e-17,
    3.06161699786838301793e-17,
    1.39033110312309984516e-17,
    6.12323399573676603587e-17,
];
const AT: [f64; 11] = [
    3.33333333333329318027e-01,
    -1.99999999998764832476e-01,
    1.42857142725034663711e-01,
    -1.11111104054623557880e-01,
    9.09088713343650656196e-02,
    -7.69187620504482999495e-02,
    6.66107313738753120669e-02,
    -5.83357013379057348645e-02,
    4.97687799461593236017e-02,
    -3.65315727442169155270e-02,
    1.62858201153657823623e-02,
];
const S1: f64 = -1.66666666666666324348e-01;
const S2: f64 = 8.33333333332248946124e-03;
const S3: f64 = -1.98412698298579493134e-04;
const S4: f64 = 2.75573137070700676789e-06;
const S5: f64 = -2.50507602534068634195e-08;
const S6: f64 = 1.58969099521155010221e-10;
const C1: f64 = 4.16666666666666019037e-02;
const C2: f64 = -1.38888888888741095749e-03;
const C3: f64 = 2.48015872894767294178e-05;
const C4: f64 = -2.75573143513906633035e-07;
const C5: f64 = 2.08757232129817482790e-09;
const C6: f64 = -1.13596475577881948265e-11;
const INV_PIO2: f64 = 6.36619772367581382433e-01;
const PIO2_1: f64 = 1.57079632673412561417e+00;
const PIO2_1T: f64 = 6.07710050650619224932e-11;
const PIO2_2: f64 = 6.07710050630396597660e-11;
const PIO2_2T: f64 = 2.02226624879595063154e-21;
const PIO2_3: f64 = 2.02226624871116645580e-21;
const PIO2_3T: f64 = 8.47842766036889956997e-32;
const TWO_PI: f64 = 6.283185307179586;
const PI_O_4: f64 = 7.8539816339744827900E-01;
const PI_O_2: f64 = 1.5707963267948965580E+00;
const PI: f64 = 3.1415926535897931160E+00;
const PI_LO: f64 = 1.2246467991473532e-16;
fn hi(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}
fn high(x: f64) -> u32 {
    hi(x) & 0x7fff_ffff
}
fn power2(e: i32) -> f64 {
    f64::from_bits(((e + 1023) as u64) << 52)
}
#[inline]
pub fn hypot(x: f64, y: f64) -> f64 {
    // Ordinary map coordinates have a unit scale. Check the larger magnitude
    // once, with NaNs and infinities sorted above all finite magnitudes.
    let magnitude = x.abs().to_bits().max(y.abs().to_bits());
    if magnitude == 0 || (power2(-500).to_bits()..=power2(500).to_bits()).contains(&magnitude) {
        return (x * x + y * y).sqrt();
    }
    scaled_hypot(x, y)
}

#[cold]
fn scaled_hypot(x: f64, y: f64) -> f64 {
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let m = x.abs().max(y.abs());
    let e = if m > power2(500) {
        -600
    } else if m != 0. && m < power2(-500) {
        600
    } else {
        0
    };
    let a = x * power2(e);
    let b = y * power2(e);
    (a * a + b * b).sqrt() * power2(-e)
}
pub fn round_half_even(x: f64) -> f64 {
    x.round_ties_even() + 0.
}
/// `x.round() as i32` (halves away from zero) without the C library call `f64::round` compiles to on x86-64, and
/// without a branch on the fraction, which on positions is a coin toss. The constant is the last value below a half.
#[inline]
pub fn round_to_i32(x: f64) -> i32 {
    (x + 0.5_f64.next_down().copysign(x)) as i32
}
/// `x.round_ties_even() as i32`: adding 1.5 * 2^52 leaves the rounded integer in the low bits.
#[inline]
pub fn round_even_to_i32(x: f64) -> i32 {
    if x.abs() < 1e9 {
        (x + 6_755_399_441_055_744.).to_bits() as i32
    } else {
        x.round_ties_even() as i32
    }
}
/// `x.round()` without the C library call, except that a zero is always positive.
#[inline]
pub fn round(x: f64) -> f64 {
    if x.abs() < 1e9 { f64::from(round_to_i32(x)) } else { x.round() }
}
/// `x.floor()` without the C library call, except that a zero is always positive.
#[inline]
pub fn floor(x: f64) -> f64 {
    if x.abs() < 1e9 { f64::from(floor_to_i32(x)) } else { x.floor() }
}
/// `x.floor() as i32` without the C library call (see `round_to_i32`); the same result for every input.
#[inline]
pub fn floor_to_i32(x: f64) -> i32 {
    let whole = x as i32;
    if f64::from(whole) > x {
        whole.saturating_sub(1)
    } else {
        whole
    }
}
/// `x.ceil() as i32` without the C library call (see `round_to_i32`); the same result for every input.
#[inline]
pub fn ceil_to_i32(x: f64) -> i32 {
    let whole = x as i32;
    if f64::from(whole) < x {
        whole.saturating_add(1)
    } else {
        whole
    }
}
fn mul((ah, al): (f64, f64), (bh, bl): (f64, f64)) -> (f64, f64) {
    let split = |a: f64| {
        let t = 134217729. * a;
        let h = t - (t - a);
        (h, a - h)
    };
    let ((ahh, ahl), (bhh, bhl)) = (split(ah), split(bh));
    let p = ah * bh;
    let e = ((ahh * bhh - p) + ahh * bhl + ahl * bhh) + ahl * bhl + (ah * bl + al * bh);
    let s = p + e;
    (s, e - (s - p))
}
pub fn powi(x: f64, n: i32) -> f64 {
    if n == 0 {
        return 1.;
    }
    if x.is_nan() {
        return f64::NAN;
    }
    if x == 0. || x.is_infinite() || x.abs() > power2(500) {
        let sign = if n % 2 == 0 { 1. } else { x };
        if x == 0. || x.is_infinite() {
            let base = x.abs().copysign(sign);
            return if n < 0 { 1. / base } else { base };
        }
        return match n {
            1 => x,
            -1 => 1. / x,
            2 => x * x,
            // Two rounded divisions: only the last bit can differ from a correctly rounded power.
            -2 => 1. / x / x,
            ..=-3 => 0.0_f64.copysign(sign),
            _ => f64::INFINITY.copysign(sign),
        };
    }
    let mut k = n.unsigned_abs();
    let mut acc = (1., 0.);
    let mut b = (x, 0.);
    while k > 0 {
        if k % 2 == 1 {
            acc = mul(acc, b);
        }
        k /= 2;
        if k > 0 {
            b = mul(b, b);
        }
    }
    let p = acc.0 + acc.1;
    if n < 0 { 1. / p } else { p }
}
fn ks(x: f64, y: f64, tail: bool) -> f64 {
    if high(x) < 0x3e400000 {
        return x;
    }
    let z = x * x;
    let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    if tail {
        x - ((z * (0.5 * y - v * r) - y) - v * S1)
    } else {
        x + v * (S1 + z * r)
    }
}
fn kc(x: f64, y: f64) -> f64 {
    let ix = high(x);
    if ix < 0x3e400000 {
        return 1.;
    }
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if ix < 0x3fd33333 {
        return 1. - (0.5 * z - (z * r - x * y));
    }
    let q = if ix > 0x3fe90000 {
        0.28125
    } else {
        f64::from_bits(((ix - 0x00200000) as u64) << 32)
    };
    (1. - q) - ((0.5 * z - q) - (z * r - x * y))
}
// Angles above 2^20 * pi/2 are first taken modulo 2 pi in double precision.
fn reduce(x: f64) -> (i32, f64, f64) {
    let x = if high(x) > 0x413921fb { x % TWO_PI } else { x };
    let ix = high(x);
    if ix <= 0x3fe921fb {
        return (0, x, 0.);
    }
    let mut t = x.abs();
    let n;
    let (mut r, mut w);
    if ix < 0x4002d97c {
        n = 1;
        r = t - PIO2_1;
        w = PIO2_1T;
        if ix == 0x3ff921fb {
            r -= PIO2_2;
            w = PIO2_2T;
        }
    } else {
        n = (t * INV_PIO2 + 0.5).trunc() as i32;
        let a = n as f64;
        r = t - a * PIO2_1;
        w = a * PIO2_1T;
        if n >= 32 || ix == NPIO2_HW[(n - 1) as usize] {
            let loss = |z: f64| (ix >> 20) as i32 - ((high(z) >> 20) as i32);
            if loss(r - w) > 16 {
                t = r;
                w = a * PIO2_2;
                r = t - w;
                w = a * PIO2_2T - ((t - r) - w);
                if loss(r - w) > 49 {
                    t = r;
                    w = a * PIO2_3;
                    r = t - w;
                    w = a * PIO2_3T - ((t - r) - w);
                }
            }
        }
    }
    let y = r - w;
    let tail = (r - y) - w;
    if x < 0. {
        (-n, -y, -tail)
    } else {
        (n, y, tail)
    }
}
pub fn sin(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if high(x) <= 0x3fe921fb {
        return ks(x, 0., false);
    }
    let (n, y, t) = reduce(x);
    match n & 3 {
        0 => ks(y, t, true),
        1 => kc(y, t),
        2 => -ks(y, t, true),
        _ => -kc(y, t),
    }
}
pub fn cos(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if high(x) <= 0x3fe921fb {
        return kc(x, 0.);
    }
    let (n, y, t) = reduce(x);
    match n & 3 {
        0 => kc(y, t),
        1 => -ks(y, t, true),
        2 => -kc(y, t),
        _ => ks(y, t, true),
    }
}
fn atan(x0: f64) -> f64 {
    let ix = high(x0);
    if ix >= 0x44100000 {
        return (ATAN_HI[3] + ATAN_LO[3]).copysign(x0);
    }
    if ix < 0x3e200000 {
        return x0;
    }
    let a = x0.abs();
    let (id, x) = if ix < 0x3fdc0000 {
        (None, x0)
    } else if ix < 0x3fe60000 {
        (Some(0), (2. * a - 1.) / (2. + a))
    } else if ix < 0x3ff30000 {
        (Some(1), (a - 1.) / (a + 1.))
    } else if ix < 0x40038000 {
        (Some(2), (a - 1.5) / (1. + 1.5 * a))
    } else {
        (Some(3), -1. / a)
    };
    let z = x * x;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    if let Some(i) = id {
        (ATAN_HI[i] - ((x * (s1 + s2) - ATAN_LO[i]) - x)).copysign(x0)
    } else {
        x - x * (s1 + s2)
    }
}
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 1. {
        return atan(y);
    }
    if y == 0. {
        return if x.is_sign_negative() {
            PI.copysign(y)
        } else {
            y
        };
    }
    if x == 0. {
        return PI_O_2.copysign(y);
    }
    if x.is_infinite() {
        let z = if y.is_infinite() {
            if x > 0. { PI_O_4 } else { 3. * PI_O_4 }
        } else if x > 0. {
            0.
        } else {
            PI
        };
        return z.copysign(y);
    }
    if y.is_infinite() {
        return PI_O_2.copysign(y);
    }
    let k = (high(y) as i32 - high(x) as i32) >> 20;
    if k > 60 {
        return (PI_O_2 + 0.5 * PI_LO).copysign(y);
    }
    let z = if x < 0. && k < -60 {
        0.
    } else {
        atan((y / x).abs())
    };
    (if x < 0. { PI - (z - PI_LO) } else { z }).copysign(y)
}

#[cfg(test)]
mod round_tests {
    use super::{ceil_to_i32, floor_to_i32, round_even_to_i32, round_to_i32};

    #[test]
    fn map_distances_match_the_scaled_kernel_at_both_boundaries() {
        let lo = super::power2(-500);
        let hi = super::power2(500);
        let values = [
            0.,
            -0.,
            lo.next_down(),
            lo,
            0.5,
            -4.,
            hi,
            hi.next_up(),
            f64::INFINITY,
            f64::NAN,
        ];
        for x in values {
            for y in values {
                let d = super::hypot(x, y);
                let expected = super::scaled_hypot(x, y);
                assert!(d == expected || (d.is_nan() && expected.is_nan()));
            }
        }
    }

    #[test]
    fn integer_rounding_helpers_match_the_library_call_then_the_cast() {
        let mut cases = vec![
            0.,
            -0.,
            0.5,
            -0.5,
            1.5,
            -1.5,
            2.5,
            -2.5,
            0.49999999999999994,
            -0.49999999999999994,
            0.5000000000000001,
            1e-300,
            -1e-300,
            2147483646.5,
            2147483647.,
            2147483647.4,
            2147483647.5,
            2147483648.,
            -2147483648.,
            -2147483648.5,
            -2147483649.,
            1e300,
            -1e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::MIN,
        ];
        // every double around the tile coordinates the engine rounds, and a deterministic spread of others
        for whole in -40..=40 {
            for step in -3..=3i64 {
                for half in [0., 0.5] {
                    let x = f64::from(whole) + half;
                    cases.push(f64::from_bits((x.to_bits() as i64 + step) as u64));
                }
            }
        }
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..200_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            cases.push((state >> 11) as f64 / (1u64 << 53) as f64 * 60. - 20.);
            cases.push(f64::from_bits(state));
        }
        for x in cases {
            assert_eq!(
                round_to_i32(x),
                x.round() as i32,
                "{x:e} ({:#x})",
                x.to_bits()
            );
            assert_eq!(
                floor_to_i32(x),
                x.floor() as i32,
                "{x:e} ({:#x})",
                x.to_bits()
            );
            assert_eq!(
                round_even_to_i32(x),
                x.round_ties_even() as i32,
                "{x:e} ({:#x})",
                x.to_bits()
            );
            // Equal as numbers: the sign of a zero is the one difference.
            assert!(super::round(x) == x.round() || x.is_nan(), "{x:e}");
            assert!(super::floor(x) == x.floor() || x.is_nan(), "{x:e}");
            assert_eq!(
                ceil_to_i32(x),
                x.ceil() as i32,
                "{x:e} ({:#x})",
                x.to_bits()
            );
        }
    }
}
