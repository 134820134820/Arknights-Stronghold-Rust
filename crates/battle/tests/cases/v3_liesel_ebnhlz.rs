use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, PushDirection, SpGainOptions, SpSource};

const DT: f64 = 1. / 30.;

/// crate.json (one walk route along row 10 from col 9) with the given units and `slimes` harmless, unkillable
/// slimes.
fn battle(pack: &Pack, units: Value, slimes: usize, speed: f64) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = json!({});
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": slimes, "interval": 0.1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 1.0e9, "def": 0, "res": 0, "moveSpeed": speed
    }}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    support::step(&mut b).unwrap();
    b
}

fn unit(chess: &str, row: i64, col: i64, skill: usize) -> Value {
    json!({
        "uid": 1, "kind": "chess", "chessId": chess, "row": row, "col": col,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6
    })
}

fn skill_id(b: &Battle) -> String {
    b.actors()[0]
        .unit_content()
        .unwrap()
        .skill
        .as_ref()
        .unwrap()
        .id
        .clone()
}

fn step(b: &mut Battle) {
    assert!(b.fault().is_none(), "{:?}", b.fault());
    support::step(b).unwrap();
}

fn slimes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
        .collect()
}

#[derive(Debug, Default)]
struct Hits(Vec<(f64, usize, &'static str, f64)>);

fn record_hits(b: &mut Battle) {
    b.hooks_mut()
        .on_damage_taken
        .on(1000, false, |b, j, d, amount| {
            if let Some(tag) = d.tags.iter().find(|t| t.starts_with("liesel:")) {
                let t = b.time();
                b.content_mut()
                    .get_or_default::<Hits>()
                    .0
                    .push((t, j, tag, amount));
            }
        });
}

fn hits(b: &Battle) -> Vec<(f64, usize, &'static str, f64)> {
    b.content().get::<Hits>().map_or(vec![], |h| h.0.clone())
}

/// Liesel (S2) with three slimes in her range, run until the slimes are in range; the cast's start.
fn liesel_cast(pack: &Pack) -> (Battle, f64) {
    let mut b = battle(pack, json!([unit("chess_char_2_07_b", 10, 7, 1)]), 3, 0.01);
    assert_eq!(skill_id(&b), "skchr_liesel_2");
    while slimes(&b).len() < 3 {
        step(&mut b);
    }
    record_hits(&mut b);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let sp = b.actors()[0].skill_points();
    while b.actors()[0].skill_points() >= sp - 1e-9 {
        assert!(b.time() < 10., "no cast");
        step(&mut b);
    }
    let cast = b.time();
    (b, cast)
}

// 复奏 S2: the spell (8/30 s in) and its two follow-ups one frame apart each send a projectile, which hits
// when its flight time (1.2 / 1.6 / 2.0 s) runs out, each on its own target.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn liesel_s2_shots_land_when_their_projectiles_stop() {
    let pack = support::pack();
    let (mut b, cast) = liesel_cast(pack);
    while b.time() < cast + 3. {
        step(&mut b);
    }
    let strikes = hits(&b);
    let mut times: Vec<f64> = strikes
        .iter()
        .filter(|h| h.2 == "liesel:cast")
        .map(|h| h.0 - cast)
        .collect();
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let spell = 8. / 30.;
    let want = [spell + 1.2, spell + DT + 1.6, spell + 2. * DT + 2.0];
    assert_eq!(times.len(), 3, "{strikes:?}");
    for (got, want) in times.iter().zip(want) {
        assert!(
            (got - want).abs() < 1.5 * DT,
            "landed {times:?}, want {want}"
        );
    }
}

// S2 leaves at most one damage over time per source on a target, and reapplying extends it. Each slime
// takes the splash of all three shots but carries one, its time left topped up to 6 s and its ATK
// snapshot retaken.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn liesel_s2_dot_is_one_per_target_and_extends() {
    let pack = support::pack();
    let (mut b, cast) = liesel_cast(pack);
    while b.time() < cast + 2.5 {
        step(&mut b);
    }
    for j in slimes(&b) {
        let dots: Vec<_> = b.actors()[j]
            .buffs()
            .iter()
            .filter(|x| x.key.starts_with("liesel:dot:"))
            .collect();
        assert_eq!(dots.len(), 1, "slime {j}");
        assert!(dots[0].left > 5.7, "slime {j}: {} s left", dots[0].left);
    }
    while b.time() < cast + 12. {
        step(&mut b);
    }
    let ticks = hits(&b).iter().filter(|h| h.2 == "liesel:dot").count();
    assert_eq!(ticks, 6 * slimes(&b).len());
}

// 黑键 S2 replaces the next attack: once used (its SP spent) it waits for the attack cooldown, then spawns
// its summon 0.367 s into the cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ebnhlz_s2_replaces_the_next_attack() {
    let pack = support::pack();
    let mut b = battle(pack, json!([unit("chess_char_4_01_a", 10, 4, 1)]), 1, 0.01);
    assert_eq!(skill_id(&b), "skchr_ebnhlz_2");
    // just after an attack cycle restarted
    while b.actors()[0].attack_cooldown() < b.actors()[0].interval() - 2. * DT {
        step(&mut b);
    }
    let cd = b.actors()[0].attack_cooldown();
    assert!(cd > 1., "cooldown {cd}");
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let used = b.time();
    // the skill searches for a tile every 5 frames
    for _ in 0..5 {
        step(&mut b);
        if b.actors()[0].replacing() {
            break;
        }
    }
    assert!(
        b.actors()[0].skill_points() < 1.,
        "SP {} not spent on use",
        b.actors()[0].skill_points()
    );
    assert!(b.actors()[0].replacing(), "not registered");
    let remnant = |b: &Battle| {
        b.actors()
            .iter()
            .any(|a| a.alive && a.key() == "token_10024_ebnhlz_rcube")
    };
    while !remnant(&b) {
        assert!(b.time() < used + 10., "no remnant");
        step(&mut b);
    }
    // while it waits for the attack the skill recovers SP; only its own cast stops the recovery
    assert!(
        b.actors()[0].skill_points() > 1e-9,
        "no SP recovered while registered"
    );
    let waited = b.time() - used;
    assert!(
        (waited - (cd + 11. / 30.)).abs() < 3. * DT,
        "spawned {waited} s after use, cooldown {cd}"
    );
    assert!(!b.actors()[0].replacing());
    // the ability took the attack: the next attack comes a full interval after it started
    let next = b.actors()[0].attack_cooldown();
    let iv = b.actors()[0].interval();
    assert!(
        (next - (iv - 11. / 30.)).abs() < 2. * DT,
        "attack cooldown {next}, interval {iv}"
    );
}

// The skill takes the attack's place: when the attack cooldown runs out with S2 waiting, the skill is
// cast and no normal attack strikes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ebnhlz_s2_takes_the_attack_and_no_normal_attack_strikes_with_it() {
    let pack = support::pack();
    let mut b = battle(pack, json!([unit("chess_char_4_01_a", 10, 6, 1)]), 1, 0.01);
    b.hooks_mut().on_damage_taken.on(1000, false, |b, _, d, _| {
        if d.source == Some(0) && d.is_attack {
            let t = b.time();
            b.content_mut()
                .get_or_default::<Hits>()
                .0
                .push((t, 0, "attack", 0.));
        }
    });
    // just after an attack struck
    while hits(&b).is_empty() {
        assert!(b.time() < 20., "no attack");
        step(&mut b);
    }
    let before = hits(&b).len();
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let used = b.time();
    let cd = b.actors()[0].attack_cooldown();
    // a normal attack started then would strike 0.7 s in
    while b.time() < used + cd + 1.5 {
        step(&mut b);
    }
    assert_eq!(hits(&b).len(), before, "{:?}", hits(&b));
}

// With no enemy on a free tile, the tile nearest to each enemy in range comes first (the first of
// equals in range order), the rest shuffled.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ebnhlz_s2_puts_the_first_remnant_next_to_an_enemy() {
    let pack = support::pack();
    let mut b = battle(pack, json!([unit("chess_char_4_01_a", 10, 6, 1)]), 1, 0.01);
    while slimes(&b).is_empty() {
        step(&mut b);
    }
    let slime = b.actors()[slimes(&b)[0]].tile();
    assert_eq!(slime, (10, 9));
    assert!(b.range_tiles_of(0).any(|p| p == slime));
    let tiles: Vec<_> = b.free_summon_tiles(0).collect();
    assert!(!tiles.contains(&slime));
    // (10, 8) and (9, 9) are both 1 tile away; (10, 8) comes first in range order
    assert!(
        tiles.iter().position(|&p| p == (10, 8)) < tiles.iter().position(|&p| p == (9, 9)),
        "{tiles:?}"
    );
    let mut rest = std::collections::HashSet::new();
    for _ in 0..8 {
        let ordered = b.better_enemy_tiles(0, tiles.clone());
        assert_eq!(ordered[0], (10, 8));
        assert_eq!(ordered.len(), tiles.len());
        rest.insert(ordered[1..].to_vec());
    }
    assert!(rest.len() > 1, "the other tiles are shuffled");
}

#[derive(Debug, Default)]
struct Types(
    Vec<(
        usize,
        &'static str,
        simcore_engine::engine::AttackType,
        bool,
        bool,
    )>,
);

/// Record every hit unit 0 deals: (target, first tag, attack type, off target, ranged path).
fn record_types(b: &mut Battle) {
    b.hooks_mut().on_damage_taken.on(1000, false, |b, j, d, _| {
        if d.source == Some(0) || d.credit == Some(0) {
            let tag = d.tags.first().copied().unwrap_or("");
            let ranged = d.path == Some(simcore_engine::engine::AttackPath::Ranged);
            b.content_mut().get_or_default::<Types>().0.push((
                j,
                tag,
                d.attack_type,
                d.off_target,
                ranged,
            ));
        }
    });
}

fn types(
    b: &Battle,
) -> Vec<(
    usize,
    &'static str,
    simcore_engine::engine::AttackType,
    bool,
    bool,
)> {
    b.content().get::<Types>().map_or(vec![], |t| t.0.clone())
}

// The S2 shots deal normal-type ranged damage to every target within 1.7 tiles: the others in the circle
// take a normal hit too, not a splash.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn liesel_s2_hits_every_target_in_the_circle_as_a_normal_ranged_hit() {
    use simcore_engine::engine::AttackType;
    let pack = support::pack();
    let (mut b, cast) = liesel_cast(pack);
    record_types(&mut b);
    while b.time() < cast + 2.5 {
        step(&mut b);
    }
    let cast_hits: Vec<_> = types(&b)
        .into_iter()
        .filter(|t| t.1 == "liesel:cast")
        .collect();
    assert!(
        cast_hits.iter().any(|t| t.3),
        "no splash target: {cast_hits:?}"
    );
    for (j, _, kind, _, ranged) in &cast_hits {
        assert_eq!(*kind, AttackType::Normal, "target {j}");
        assert!(ranged, "target {j}");
    }
}

// An area attack hits every target with the normal attack type unless its type depends on the target;
// only then are the targets other than the main one splash. 复奏's attack is the first kind, 佩佩's the
// second.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn area_splash_targets_are_splash_only_for_a_dynamic_attack_type() {
    use simcore_engine::engine::AttackType;
    let pack = support::pack();
    for (chess, row, col, want) in [
        ("chess_char_2_07_a", 10, 7, AttackType::Normal),
        ("chess_char_5_06_a", 10, 8, AttackType::Splash),
    ] {
        let mut b = battle(pack, json!([unit(chess, row, col, 0)]), 3, 0.01);
        record_types(&mut b);
        while b.time() < 8. {
            step(&mut b);
        }
        let splash: Vec<_> = types(&b).into_iter().filter(|t| t.1 == "splash").collect();
        assert!(!splash.is_empty(), "{chess}: no splash hit");
        for t in &splash {
            assert_eq!(t.2, want, "{chess}: {t:?}");
            assert!(t.3, "{chess}: {t:?}");
        }
    }
}

// The remnant's pull applies the whole push force toward the source, so a target closer than the push is long comes
// out on the far side.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drag_toward_source_carries_a_close_target_past_the_source() {
    let mut b = battle(support::pack(), json!([unit("chess_char_4_01_b", 9, 7, 0)]), 1, 0.01);
    while b.time() < 1. {
        step(&mut b);
    }
    let slime = slimes(&b)[0];
    b.actor_mut(slime).set_position((7.5, 9.));
    let force = b.actors()[slime].mass();
    let moved = b.push_enemy(0, slime, force, PushDirection::Inward, false);
    let (x, _) = b.actors()[slime].position();
    assert!((moved - 1.7).abs() < 1e-6 && (x - 5.8).abs() < 1e-6, "moved {moved} to {x}");
}
