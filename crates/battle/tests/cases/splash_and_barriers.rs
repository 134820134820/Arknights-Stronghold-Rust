use crate::combat_events::{Hits, OP, SLIME, field, pin, until};
use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};

// Wisdel's attack@main_atk_scale (1.15) is for the attack's main target: a splash hit (an attack of NORMAL type,
// off_target) takes none of it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdels_main_target_bonus_skips_her_splash() {
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": "chess_char_6_diy1_a", "row": 11,
        "col": 6, "dir": "RIGHT", "items": [], "skillIndex": 0, "diy": {"charId": "char_1035_wisdel", "skillIndex": 0}}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let e = pin(&mut b, SLIME, (9., 9.));
    let lost = |b: &mut Battle, off_target: bool| {
        let before = b.actors()[e].hp();
        let mut hit = simcore_engine::engine::DamageEvent::new(
            Some(0),
            simcore_model::combat::DamageType::True,
            1000.,
        );
        hit.is_attack = true;
        hit.off_target = off_target;
        hit.ignore_select = true;
        b.deal_damage(e, hit);
        before - b.actors()[e].hp()
    };
    let (main, splash) = (lost(&mut b, false), lost(&mut b, true));
    assert!(
        (main / splash - 1.15).abs() < 1e-6,
        "main {main} splash {splash}"
    );
}

// Papyrus S1 (skchr_papyrs_1) is one shot of her attack: the skill ends as it leaves, and the heal lands when
// the projectile reaches the ally. Her talent's barrier for that heal is still S1's, as
// the skill sent it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn papyrus_s1_barrier_keeps_the_skill_scale_after_the_shot_flies() {
    const PAPYRS: &str = "chess_char_2_04_a";
    let pack = support::pack();
    let mut b = field(pack, &[(PAPYRS, 11, 2), (OP, 11, 4)], SLIME, 1, false);
    #[derive(Debug, Default)]
    struct Shields(Vec<(f64, bool, f64)>);
    b.hooks_mut()
        .on_attack
        .on(1000, false, |b, i, _, is_skill, _| {
            if i == 0 {
                let now = b.time();
                b.content_mut()
                    .get_or_default::<Shields>()
                    .0
                    .push((now, is_skill, f64::NAN));
            }
        });
    until(&mut b, 1.);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let mut seen = Vec::new();
    while b.time() < 20. && seen.len() < 4 {
        if b.tick.is_multiple_of(15) {
            let mut hit = simcore_engine::engine::DamageEvent::new(
                None,
                simcore_model::combat::DamageType::True,
                1e7,
            );
            hit.ignore_select = true;
            b.deal_damage(1, hit);
        }
        support::step(&mut b).unwrap();
        if let Some(s) = b.actors()[1]
            .buffs()
            .iter()
            .find(|x| x.key == "papyrs:shield")
        {
            let v = s.absorption();
            if seen.last() != Some(&v) {
                seen.push(v);
            }
        }
    }
    let attacks = b
        .content()
        .get::<Shields>()
        .map(|s| s.0.clone())
        .unwrap_or_default();
    assert!(attacks.iter().any(|a| a.1), "no skill shot: {attacks:?}");
    let atk = b.actors()[0].attack();
    let skill = seen.iter().copied().fold(0., f64::max);
    let plain = seen.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(
        skill > plain * 1.4,
        "barriers {seen:?} (ATK {atk}); attacks {attacks:?}"
    );
}

// A cannon shell deals its magic damage 0.2 s after it hits. The first shell hits 0.5 s after the
// 4.033 s launch, so its damage lands 4.733 s into the cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_cannon_shell_hurts_two_tenths_after_it_hits() {
    const STMGUN: &str = "enemy_1273_stmgun_2";
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 7)], STMGUN, 1, true);
    let e = pin(&mut b, STMGUN, (9., 9.));
    while !b.actors()[e].buffs().iter().any(|x| x.key == "ab:cannon") {
        assert!(b.time() < 90., "no cannon");
        support::step(&mut b).unwrap();
    }
    let cast = b.time();
    let t = cast + 6.;
    until(&mut b, t);
    let first = b
        .content()
        .get::<Hits>()
        .unwrap()
        .0
        .iter()
        .find(|h| h.source == e && !h.attack && h.time > cast)
        .map(|h| h.time - cast);
    let first = first.expect("no shell damage");
    assert!(
        (first - 4.733).abs() < 1.5 / 30.,
        "first shell damage {first} s into the cast"
    );
}

/// A crate-stage battle from raw unit records; one slime (1e9 HP, no attack) at 0 s.
fn field_with(pack: &Pack, units: Value) -> Battle {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"maxHp": 1e9, "atk": 0}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(spec, &data).unwrap()
}

// 莱伊 S1 looks for targets in her range and her sand beast's together. An enemy standing only in the
// beast's range lets the skill cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_s1_casts_on_an_enemy_in_her_sand_beasts_range() {
    let pack = support::pack();
    let mut b = field_with(
        pack,
        json!([
        {"uid": 1, "kind": "chess", "chessId": "chess_char_6_diy1_a", "row": 9, "col": 2, "dir": "RIGHT", "items": [],
         "diy": {"charId": "char_4117_ray", "skillIndex": 0, "uniEquipId": null}, "skillIndex": 0},
        {"uid": 2, "kind": "token", "tokenId": "token_10034_ray_sndbst", "ownerUid": 1, "row": 9, "col": 8}]),
    );
    while b.actors()[0].skill_casts() == 0 {
        assert!(
            b.time() < 8.,
            "S1 never cast on an enemy in the sand beast's range"
        );
        if let Some(e) =
            (0..b.actors().len()).find(|&j| b.actors()[j].is_enemy() && b.actors()[j].is_alive())
        {
            let at = b.actors()[1].position();
            b.reposition_enemy(e, at);
            b.gain_skill_points(0, 100., SpSource::Talent, SpGainOptions::default());
        }
        support::step(&mut b).unwrap();
    }
}
