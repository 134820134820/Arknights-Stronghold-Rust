use crate::support;
use crate::trait_field::{spec, unit};
use serde_json::{Value, json};

// A kit value the kit cannot work without is an error when the data lacks it, not a silent zero: 引星棘刺 S2's two
// regeneration scalers, 冻河's snow DoT scale.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kits_refuse_units_missing_a_required_blackboard_value() {
    fn strip(v: &mut Value, key: &str) -> usize {
        match v {
            Value::Object(m) => {
                usize::from(m.remove(key).is_some())
                    + m.values_mut().map(|x| strip(x, key)).sum::<usize>()
            }
            Value::Array(a) => a.iter_mut().map(|x| strip(x, key)).sum(),
            _ => 0,
        }
    }
    let pack = support::pack();
    for (chess, skill, key) in [
        (
            "chess_char_6_01_a",
            1,
            "hp_recovery_per_sec_by_max_hp_ratio",
        ),
        ("chess_char_5_25_a", 0, "attack@t2_magic_atk_scale"),
    ] {
        let spec = spec(json!([unit(1, chess, 10, 7, skill)]), json!({}));
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        assert!(support::build(&spec, &data).is_ok());
        assert!(strip(&mut data, key) > 0, "{key} not in the data");
        let err = support::build(&spec, &data)
            .err()
            .unwrap_or_else(|| panic!("{chess} built without {key}"));
        assert!(err.to_string().contains(key), "{err}");
    }
}
