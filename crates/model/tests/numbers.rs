use simcore_model::{math::*, rng::*};
#[test]
fn frozen_detmath_bits() {
    check_vectors(include_str!("fixtures/detmath-bits.txt"));
}

fn check_vectors(data: &str) {
    let mut rng = Rng(0);
    for line in data.lines().filter(|line| !line.starts_with('#')) {
        let a: Vec<_> = line.split_whitespace().collect();
        let f = |i: usize| f64::from_bits(u64::from_str_radix(a[i], 16).unwrap());
        let check = |x: f64, i: usize| {
            assert_eq!(
                (if x.is_nan() { f64::NAN } else { x }).to_bits(),
                f(i).to_bits(),
                "{line} col {i}"
            )
        };
        match a[0] {
            "r" => {
                if a[2] == "0" {
                    rng = Rng::new(a[1].parse().unwrap())
                }
                check(rng.draw(), 3);
                assert_eq!(rng.0, a[4].parse::<u32>().unwrap());
            }
            "s" => assert_eq!(
                derive(
                    a[1].parse().unwrap(),
                    &serde_json::from_str::<String>(a[2]).unwrap()
                ),
                a[3].parse::<u32>().unwrap()
            ),
            "m" => {
                let (x, y) = (f(1), f(2));
                for (i, out) in [hypot(x, y), sin(x), cos(x), atan2(y, x), round_half_even(x)]
                    .into_iter()
                    .enumerate()
                {
                    check(out, i + 3)
                }
                check(powi(f(8), a[10].parse().unwrap()), 9);
            }
            _ => panic!("bad vector"),
        }
    }
}
