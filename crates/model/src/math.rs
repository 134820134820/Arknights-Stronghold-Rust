fn power2(e: i32) -> f64 {
    f64::from_bits(((e + 1023) as u64) << 52)
}

pub fn hypot(x: f64, y: f64) -> f64 {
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

/// `x.round() as i32` (halves away from zero, then the saturating cast) without the C library call that
/// `f64::round` compiles to on x86-64: the truncating cast is one instruction and the fraction left over is exact.
/// Every input gives the same result, including halves, values next to a half, NaN and out-of-range values.
#[inline]
pub fn round_to_i32(x: f64) -> i32 {
    let whole = x as i32;
    let rest = x - f64::from(whole);
    if rest >= 0.5 {
        whole.saturating_add(1)
    } else if rest <= -0.5 {
        whole.saturating_sub(1)
    } else {
        whole
    }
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
            // shortcut: two rounded divisions for huge negative squares, revisit if combat uses these bases.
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

#[inline]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

#[inline]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

#[cfg(test)]
mod round_tests {
    use super::{ceil_to_i32, floor_to_i32, round_to_i32};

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
                ceil_to_i32(x),
                x.ceil() as i32,
                "{x:e} ({:#x})",
                x.to_bits()
            );
        }
    }
}
