use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff};

/// A damage event: time, source, target, whether it was an ordinary attack.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub(crate) time: f64,
    pub(crate) source: usize,
    pub(crate) target: usize,
    pub(crate) attack: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Hits(pub(crate) Vec<Hit>);

/// The crate stage with `units` (chess id, row, col) deployed in order and `count` of `enemy` spawning at 0 s, every
/// damage event recorded. Operators get a huge HP pool; `tanks` also take away their attack. Enemies get 1e7 HP.
pub(crate) fn field(
    pack: &Pack,
    units: &[(&str, i64, i64)],
    enemy: &str,
    count: u32,
    tanks: bool,
) -> Battle {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = units
        .iter()
        .enumerate()
        .map(|(i, &(chess, row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": chess, "row": row, "col": col, "dir": "RIGHT",
                "items": []})
        })
        .collect();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": enemy, "count": count, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({enemy: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            if let Some(source) = d.source {
                let hit = Hit {
                    time: b.time(),
                    source,
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    for i in 0..units.len() {
        let mods = if tanks {
            json!({"hpFlat": 1e9, "atkMul": 0})
        } else {
            json!({"hpFlat": 1e9})
        };
        let mut tank = Buff::new("test:tank", mods);
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    b
}

/// Step until the first living `key` appears, then pin it at (`row`, `col`) for good. Returns its index.
pub(crate) fn pin(b: &mut Battle, key: &str, at: (f64, f64)) -> usize {
    for _ in 0..30 * 30 {
        support::step(b).unwrap();
        if let Some(i) =
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive())
        {
            b.actor_mut(i).set_position(at);
            let mut hold = Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove": true});
            b.actor_mut(i).put(hold);
            return i;
        }
    }
    panic!("{key} never spawned");
}

pub(crate) fn until(b: &mut Battle, seconds: f64) {
    while b.time() < seconds - 1e-9 && b.result.is_none() {
        support::step(b).unwrap();
    }
}

pub(crate) fn attacks_by(b: &Battle, source: usize, target: usize) -> Vec<f64> {
    b.content().get::<Hits>().map_or_else(Vec::new, |h| {
        h.0.iter()
            .filter(|h| h.source == source && h.target == target && h.attack)
            .map(|h| h.time)
            .collect()
    })
}

/// Run until `source` has struck `target` `n` times; the strike times.
pub(crate) fn strikes(
    b: &mut Battle,
    source: usize,
    target: usize,
    n: usize,
    limit: f64,
) -> Vec<f64> {
    while attacks_by(b, source, target).len() < n {
        assert!(
            b.time() < limit,
            "only {:?} by {limit} s",
            attacks_by(b, source, target)
        );
        support::step(b).unwrap();
    }
    attacks_by(b, source, target)
}

pub(crate) const SLIME: &str = "enemy_1007_slime";

pub(crate) const OP: &str = "chess_char_1_10_a";

pub(crate) const TOCKA: &str = "chess_char_5_25_a";
