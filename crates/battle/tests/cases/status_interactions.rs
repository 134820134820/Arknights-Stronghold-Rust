use crate::combat_events::{SLIME, TOCKA, attacks_by, field, pin, strikes, until};
use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff, MASS_LOSS};

// 失重 is one state with a single stack, whoever gives it: on an enemy that already holds 予愿安洁莉娜's,
// 霍尔海雅's talent adds no second one.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heyak_adds_no_weightless_over_aglna2s() {
    const HEYAK: &str = "chess_char_4_18_a";
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 6)], SLIME, 1, true);
    let e = pin(&mut b, SLIME, (7., 10.));
    let mut other = Buff::new("aglna2:weightless:9", json!({"massFlat": -1})).in_group(MASS_LOSS);
    other.persist = true;
    b.actor_mut(e).put(other);
    let mass = b.actors()[e].mass();
    let t = b.time() + 3.;
    until(&mut b, t);
    assert!(
        !b.actors()[e]
            .buffs()
            .iter()
            .any(|x| x.key == "heyak:weightless"),
        "a second 失重"
    );
    assert_eq!(b.actors()[e].mass(), mass);
}

const SBELL2: &str = "chess_char_5_07_a";

/// Whether an unblocked `enemy` (revealed or not) carries a cold or a freeze right after a strike on unit 0.
fn chilled_by_a_strike(pack: &Pack, enemy: &str, revealed: bool) -> bool {
    let mut b = field(pack, &[(SBELL2, 9, 9)], enemy, 1, true);
    let e = pin(&mut b, enemy, (7., 9.));
    // Out of reach of any blocker: blocking would lift the stealth.
    let mut free = Buff::new("test:unblockable", json!(null));
    free.persist = true;
    free.flags = json!({"unblockable": true, "reveal": revealed});
    b.actor_mut(e).put(free);
    if let Some(k) = b.actors()[e].blocker {
        b.release_held(k);
    }
    // Unblocking lifts the stealth for its 3 s restore; strike only after that, from a clean state.
    let t = b.time() + 3.2;
    until(&mut b, t);
    assert!(b.actors()[e].blocker.is_none() && b.actors()[e].stealthed() != revealed);
    b.actor_mut(e).remove("cold");
    b.actor_mut(e).remove("freeze");
    let n = attacks_by(&b, e, 0).len() + 1;
    let t = strikes(&mut b, e, 0, n, 60.)[n - 1];
    until(&mut b, t + 2. / 30.);
    b.actors()[e]
        .buffs()
        .iter()
        .any(|buff| buff.key == "cold" || buff.key == "freeze")
}

// She chills an attacker only if it can be targeted: an unblocked invisible shooter that hits her
// stays unchilled, the same shooter revealed is chilled.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sbell2_does_not_chill_an_invisible_attacker() {
    let pack = support::pack();
    assert!(chilled_by_a_strike(pack, "enemy_1019_jshoot_2", true));
    assert!(!chilled_by_a_strike(pack, "enemy_1019_jshoot_2", false));
}

/// Tocka (unit 0) on the crate stage against one slow slime with 1e9 HP; every snow DoT hit is recorded as
/// (time, amount). Returns the battle and the slime.
fn tocka_field(pack: &Pack) -> (Battle, usize) {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": TOCKA, "row": 10, "col": 7,
        "dir": "RIGHT", "items": [], "skillIndex": 0, "potential": 6}]);
    spec["spawns"] =
        json!([{"time": 0.1, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"atk": 0, "maxHp": 1.0e9, "moveSpeed": 1}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, _, d, amount| {
            if d.tags.contains(&"dot") && d.tags.contains(&"tocka:snow") {
                let t = b.time();
                b.content_mut()
                    .get_or_default::<SnowDots>()
                    .0
                    .push((t, amount));
            }
        });
    let e = loop {
        support::step(&mut b).unwrap();
        if let Some(e) = b.actors().iter().position(|a| a.is_enemy() && a.is_alive()) {
            break e;
        }
    };
    (b, e)
}

#[derive(Debug, Default)]
struct SnowDots(Vec<(f64, f64)>);

fn snow_instances(b: &Battle, e: usize) -> usize {
    b.actors()[e]
        .buffs()
        .iter()
        .filter(|buff| buff.key.starts_with("tocka:snow:1"))
        .count()
}

/// Arm tocka's next attack and step until its snow lands on `e`; the landing time.
fn land_snow(b: &mut Battle, e: usize) -> f64 {
    let before = snow_instances(b, e);
    b.actor_mut(0).put(Buff::new("tocka:snow", Value::Null));
    for _ in 0..30 * 6 {
        support::step(b).unwrap();
        if snow_instances(b, e) > before {
            return b.time();
        }
    }
    panic!("no snow landed");
}

// The snow DoT's damage is fixed from her ATK when the shot is launched. An attack buff gained while the
// shot flies does not reach the DoT.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_snow_dot_takes_the_attack_at_launch() {
    let pack = support::pack();
    let (mut b, e) = tocka_field(pack);
    let atk = b.actors()[0].attack();
    b.hooks_mut()
        .on_attack
        .on(0, false, |b: &mut Battle, i, _, _, _| {
            if i == 0 {
                b.actor_mut(0)
                    .put(Buff::new("test:atk", json!({"atkMul": 2.})));
            }
        });
    land_snow(&mut b, e);
    let value = b.actors()[e]
        .buffs()
        .iter()
        .find(|buff| buff.key == "tocka:snow:1")
        .and_then(|buff| buff.ticker)
        .unwrap()
        .data;
    assert!(b.actors()[0].attack() > atk * 1.9);
    assert!(
        (value - atk * 0.8).abs() < 1e-6,
        "dot {value}, attack at launch {atk}"
    );
}

// A second snow is a separate DoT that waits behind the running one, so the running DoT keeps its 1 s
// clock instead of starting over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_second_tocka_snow_keeps_the_running_dot_clock() {
    let pack = support::pack();
    let (mut b, e) = tocka_field(pack);
    let first = land_snow(&mut b, e);
    let t = first + 0.5;
    until(&mut b, t);
    let second = land_snow(&mut b, e);
    let t = second + 2.5;
    until(&mut b, t);
    let dots: Vec<f64> = b
        .content()
        .get::<SnowDots>()
        .unwrap()
        .0
        .iter()
        .map(|&(t, _)| t)
        .collect();
    // every DoT hit so far sits on the first snow's whole seconds
    for &t in &dots {
        let k = ((t - first) - (t - first).round()).abs();
        assert!(
            k < 1.5 / 30.,
            "dot at {t}: first snow {first}, second {second}, all {dots:?}"
        );
    }
    assert!(dots.iter().any(|&t| t > second), "{dots:?}");
}
