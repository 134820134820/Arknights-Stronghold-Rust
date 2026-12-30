use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff};

const KEY: &str = "enemy_1511_mdrock";
/// ATK bonus per charge stack.
const PER_STACK: f64 = 0.6;

#[derive(Debug, Default)]
struct Hits(Vec<f64>);

/// One mdrock walks row 9 into the fixture's operator, which cannot hurt it. Returns its ATK before the first
/// attack and the raw amount of each of its attacks in the first 80 seconds.
fn attack_amounts(pack: &Pack) -> (f64, Vec<f64>) {
    let mut spec = crate::base_spec();
    // Row 9 clear of the stage's crates; the operator stands on the route at col 4.
    spec["routes"][0] =
        json!({"motion": "WALK", "start": [9, 7], "end": [9, 2], "checkpoints": []});
    spec["players"][0]["units"][0]["row"] = json!(9);
    spec["players"][0]["units"][0]["col"] = json!(4);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": KEY, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({KEY: {"stats": {"maxHp": 1e8}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, _, d, _| {
            if d.is_attack() && d.source.is_some_and(|s| b.actors()[s].key() == KEY) {
                b.content_mut().get_or_default::<Hits>().0.push(d.amount);
            }
        });
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    let mut base = None;
    while b.time() < 80. && b.result.is_none() {
        support::step(&mut b).unwrap();
        if base.is_none()
            && let Some(i) = (0..b.actors().len())
                .find(|&i| b.actors()[i].key() == KEY && b.actors()[i].is_alive())
        {
            base = Some(b.actors()[i].attack());
        }
    }
    let hits = b
        .content()
        .get::<Hits>()
        .map_or_else(Vec::new, |h| h.0.clone());
    (base.expect("the mdrock never spawned"), hits)
}

// Each attack adds a stack of +60% ATK, up to 6, on the hit frame before its damage: the n-th attack
// already deals (1 + 0.6 n) x ATK, and from the sixth on 4.6 x ATK.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mdrock_charge_adds_its_stack_before_each_hit_up_to_six() {
    let pack = support::pack();
    let (base, hits) = attack_amounts(pack);
    assert!(hits.len() >= 8, "{hits:?}");
    for (n, &amount) in hits.iter().enumerate() {
        let stacks = (n + 1).min(6) as f64;
        let expected = base * (1. + PER_STACK * stacks);
        assert!(
            (amount - expected).abs() < 1e-6 * expected,
            "attack {n}: {amount} vs {expected} ({hits:?})"
        );
    }
    assert!((hits[7] / base - 4.6).abs() < 1e-9);
}
