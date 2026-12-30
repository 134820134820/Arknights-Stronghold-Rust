use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    time: f64,
    source: Option<usize>,
    target: usize,
    amount: f64,
    attack: bool,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let (time, tags) = (b.time(), d.tags.to_vec());
        let hit = Hit { time, source: d.source, target, amount, attack: d.is_attack(), tags };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn hits(b: &Battle, tag: &str) -> Vec<Hit> {
    let all = &b.content().get::<Hits>().unwrap().0;
    all.iter().filter(|h| tag.is_empty() || h.tags.contains(&tag)).cloned().collect()
}

fn struck_by(b: &Battle, i: usize, j: usize) -> bool {
    hits(b, "").iter().any(|h| h.source == Some(i) && h.target == j)
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn unit(b: &Battle, key: &str) -> usize {
    b.actors().iter().position(|a| a.key() == key && a.alive).unwrap()
}

/// Another unit beside the one `scenario` places on (9, 6).
fn join(spec: &mut Value, mut unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn chess(id: &str, col: i32) -> Value {
    json!({"kind":"chess","chessId":id,"row":9,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6})
}

fn token(id: &str, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":1,"row":9,"col":col,"dir":"RIGHT","items":[]})
}

/// The enemies of `scenario` have no defence and stand where they are put.
fn still(spec: &mut Value) {
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(0);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(0);
}

const FLYER: &str = "enemy_1005_yokai";
const BALLOON: &str = "enemy_10146_nscola";

/// One flying enemy after the slimes.
fn flyer(spec: &mut Value) {
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"time":0.1,"enemyKey":FLYER,"count":1,"interval":0.1,"routeIndex":0}));
    spec["enemyOverrides"][FLYER] = json!({"stats":{"atk":0,"maxHp":100000,"moveSpeed":0.001}});
}

fn hide(b: &mut Battle, j: usize) {
    let mut buff = Buff::new("test:hidden", Value::Null);
    buff.flags = json!({"stealth":true});
    b.actor_mut(j).put(buff);
    advance(b, 1);
    assert!(b.actors()[j].stealthed());
}

fn raise(b: &mut Battle, i: usize, mods: Value) {
    b.actor_mut(i).put(Buff::new("test:raised", mods));
}

/// The first frame on which `done` holds, within `frames`.
fn until(b: &mut Battle, frames: usize, done: impl Fn(&Battle) -> bool) -> f64 {
    for _ in 0..frames {
        if done(b) {
            return b.time();
        }
        advance(b, 1);
    }
    panic!("not within {frames} frames");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn demkni_calcification_replaces_her_attack_with_a_pulse_of_healing() {
    let mut b = scenario("chess_char_5_17_a", 2, 1, None, 20, |_| {});
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (6.4, 9.));
    advance(&mut b, 60);
    cast(&mut b);
    raise(&mut b, 0, json!({"aspd":100}));
    b.deal_damage(0, crate::support::ordinary_damage(Some(foe), DamageType::True, 1500.));
    advance(&mut b, 5);
    watch(&mut b);
    let pulses = |b: &mut Battle, frames: usize| {
        let mut found = vec![];
        for _ in 0..frames {
            let hp = b.actors()[0].hp();
            advance(b, 1);
            if b.actors()[0].hp() > hp {
                found.push(b.time());
            }
        }
        found
    };
    let healed = pulses(&mut b, 95);
    assert_eq!(healed.len(), 3, "{healed:?}");
    let gap = healed[1] - healed[0];
    assert!((1. ..1.05).contains(&(gap + 1e-6)), "{gap}");
    b.status(foe, 0, Status::Stun, 3.);
    assert_eq!(pulses(&mut b, 60), [0.; 0]);
    assert!(hits(&b, "").iter().all(|h| !h.attack), "{:?}", hits(&b, ""));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blemsh_strikes_sleepers_only_where_she_could_block_them() {
    let mut b = scenario("chess_char_3_12_a", 1, 1, None, 20, |_| {});
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (4.9, 9.));
    b.status(0, foe, Status::Sleep, 100.);
    cast(&mut b);
    watch(&mut b);
    advance(&mut b, 90);
    assert!(!struck_by(&b, 0, foe));
    b.reposition_enemy(foe, (5.6, 9.));
    advance(&mut b, 90);
    assert!(struck_by(&b, 0, foe));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phenxi_first_skill_aims_at_fliers() {
    let mut b = scenario("char_300_phenxi", 0, 1, None, 20, |spec| {
        flyer(spec);
        spec["spawns"].as_array_mut().unwrap().remove(0);
    });
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (9., 9.));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 150);
    assert!(struck_by(&b, 0, foe));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phenxi_shell_flies_to_the_last_tile_of_her_range_on_the_field() {
    let b = scenario("char_300_phenxi", 1, 1, None, 1, |_| {});
    let last = (0..40).rev().find(|&c| b.battlefield().inside((9, c))).unwrap();
    let mut b = scenario("char_300_phenxi", 1, 1, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(last - 2);
        still(spec);
    });
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (f64::from(last), 9.));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 60);
    let shells: Vec<_> = hits(&b, "phenxi:s2").iter().map(|h| h.target).collect();
    assert_eq!(shells, [foe]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bdhkgt_wheel_passes_over_invisible_enemies() {
    let mut b = scenario("chess_char_2_24_a", 1, 2, None, 20, |_| {});
    let [seen, hidden] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(seen, (8., 9.));
    b.reposition_enemy(hidden, (8., 9.));
    hide(&mut b, hidden);
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 120);
    assert!(struck_by(&b, 0, seen) && !struck_by(&b, 0, hidden));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cqbw_bombs_sit_on_every_target_at_once() {
    let mut b = scenario("chess_char_4_17_a", 2, 2, None, 20, |_| {});
    let [near, far] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(near, (7., 9.));
    b.reposition_enemy(far, (9.5, 9.));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 200);
    let bursts = hits(&b, "cqbw:d12");
    let at = |j| bursts.iter().find(|h| h.target == j).unwrap().time;
    close(at(near), at(far));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cqbw_mine_goes_beside_the_most_hated_enemy_of_her_range() {
    let mut b = scenario("chess_char_4_17_a", 1, 2, None, 20, |spec| join(spec, chess("chess_char_1_02_b", 7)));
    let [within, outside] = foes(&b)[..] else { panic!() };
    assert!(!b.range_tiles_of(0).any(|tile| tile == (11, 6)));
    b.reposition_enemy(within, (7., 9.));
    b.reposition_enemy(outside, (6., 10.6));
    raise(&mut b, within, json!({"taunt":1}));
    cast(&mut b);
    advance(&mut b, 60);
    let mine = b.actors()[unit(&b, "token_10008_cqbw_box")].position();
    close((mine.0 - 7.).hypot(mine.1 - 9.), 1.);
}

const CANNON: &str = "token_10009_weedy_cannon";

fn weedy(skill: usize, count: usize, edit: impl FnOnce(&mut Value)) -> (Battle, usize) {
    let b = scenario("chess_char_4_05_a", skill, count, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(4);
        join(spec, token(CANNON, 5));
        still(spec);
        edit(spec);
    });
    let cannon = unit(&b, CANNON);
    (b, cannon)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_shoots_fliers_only_with_nitrogen() {
    let (mut b, cannon) = weedy(2, 1, |spec| {
        flyer(spec);
        spec["spawns"].as_array_mut().unwrap().remove(0);
    });
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (7., 9.));
    watch(&mut b);
    advance(&mut b, 150);
    assert!(!struck_by(&b, cannon, foe));
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    b.activate_ready_skill(0, SkillActivation::StoredCharge);
    advance(&mut b, 60);
    assert_eq!(hits(&b, "weedy:nitro").len(), 2, "{:?}", hits(&b, ""));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_nitrogen_goes_for_the_enemy_that_taunts() {
    let mut b = scenario("chess_char_4_05_a", 2, 2, None, 20, |_| {});
    let [near, far] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(near, (7., 9.));
    b.reposition_enemy(far, (9.5, 9.));
    raise(&mut b, far, json!({"taunt":1}));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 60);
    assert_eq!(hits(&b, "weedy:nitro").iter().map(|h| h.target).collect::<Vec<_>>(), [far]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_takes_her_attack_as_its_cast_starts() {
    let shot = |fades: bool| {
        let (mut b, cannon) = weedy(2, 1, |_| {});
        let foe = foes(&b)[0];
        b.reposition_enemy(foe, (8., 9.));
        raise(&mut b, 0, json!({"atkPct":1}));
        watch(&mut b);
        cast(&mut b);
        advance(&mut b, 2);
        if fades {
            b.actor_mut(0).remove("test:raised");
        }
        advance(&mut b, 60);
        hits(&b, "weedy:nitro").into_iter().find(|h| h.source == Some(cannon)).unwrap().amount
    };
    close(shot(true), shot(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_pushes_whom_it_hits_wherever_that_is() {
    let (mut b, cannon) = weedy(0, 1, |_| {});
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (12., 9.));
    advance(&mut b, 60);
    b.reposition_enemy(foe, (8.4, 9.));
    watch(&mut b);
    b.hooks_mut().on_attack.on(999, false, move |b, i, _, _, _| {
        if i == cannon {
            b.reposition_enemy(foe, (8.8, 9.));
        }
    });
    until(&mut b, 200, |b| struck_by(b, cannon, foe));
    advance(&mut b, 10);
    assert!(b.actors()[foe].position().0 > 8.9, "{:?}", b.actors()[foe].position());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lmlee_paper_prefers_whom_another_operator_blocks() {
    let mut b = scenario("chess_char_5_19_a", 1, 2, None, 20, |spec| join(spec, chess("chess_char_2_24_a", 7)));
    let [held, free] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(free, (12., 9.));
    b.reposition_enemy(held, (7.2, 9.));
    advance(&mut b, 10);
    b.reposition_enemy(free, (6.75, 9.));
    advance(&mut b, 1);
    assert_eq!((b.actors()[held].blocker(), b.actors()[free].blocker()), (Some(1), None));
    cast(&mut b);
    advance(&mut b, 30);
    let marked: Vec<_> =
        foes(&b).into_iter().filter(|&j| b.actors()[j].buffs().iter().any(|f| f.key == "lmlee:mark:1")).collect();
    assert_eq!(marked, [held]);
}

/// 老鲤 dancing: the first slime in his face, the others above him; the time of each one's first shove.
fn lmlee_dance(edit: impl FnOnce(&mut Value)) -> (Battle, usize, Vec<(String, Option<f64>)>) {
    let mut b = scenario("chess_char_5_19_a", 2, 2, None, 20, edit);
    let mut all = foes(&b);
    all.sort_by_key(|&j| b.actors()[j].is_flying());
    let main = all[0];
    b.reposition_enemy(main, (6.4, 9.));
    for &j in &all[1..] {
        b.reposition_enemy(j, (6., 9.9));
    }
    raise(&mut b, main, json!({"taunt":1}));
    watch(&mut b);
    cast(&mut b);
    let mut shoved: Vec<_> = all[1..].iter().map(|&j| (b.actors()[j].key().to_string(), None)).collect();
    for _ in 0..200 {
        let old: Vec<_> = all[1..].iter().map(|&j| b.actors()[j].position().1).collect();
        advance(&mut b, 1);
        for (n, &j) in all[1..].iter().enumerate() {
            if b.actors()[j].position().1 - old[n] > 0.05 {
                shoved[n].1.get_or_insert(b.time());
            }
        }
    }
    (b, main, shoved)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lmlee_pushes_only_ground_enemies() {
    let (_, _, shoved) = lmlee_dance(|spec| {
        flyer(spec);
        spec["spawns"][1]["enemyKey"] = json!(BALLOON);
        spec["enemyOverrides"][BALLOON] = spec["enemyOverrides"][FLYER].clone();
    });
    assert_eq!(shoved.len(), 2);
    for (key, at) in shoved {
        assert_eq!(at.is_some(), key != BALLOON, "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lmlee_pushes_as_the_volley_leaves() {
    let (b, main, shoved) = lmlee_dance(|_| {});
    let at = shoved[0].1.unwrap();
    let shots = hits(&b, "");
    let next = shots.iter().filter(|h| h.attack && h.target == main).map(|h| h.time).find(|&t| t > at - 0.05);
    assert!(next.is_some_and(|t| t > at + 0.1 && t < at + 0.3), "{at} {next:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pianst_finale_reaches_two_tiles_along_the_axes() {
    let mut b = scenario("chess_char_3_01_a", 1, 2, None, 20, |_| {});
    let [axis, corner] = foes(&b)[..] else { panic!() };
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 540);
    b.reposition_enemy(axis, (8.2, 9.));
    b.reposition_enemy(corner, (8.2, 10.2));
    advance(&mut b, 60);
    assert_eq!(hits(&b, "skill").iter().map(|h| h.target).collect::<Vec<_>>(), [axis]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zumama_module_scales_her_talents_recovery_too() {
    let mut b = scenario("chess_char_4_08_b", 1, 1, Some("uniequip_002_zumama"), 20, |spec| {
        spec["routes"][0]["start"] = json!([9, 12]);
    });
    let sp = b.actors()[0].skill_points();
    advance(&mut b, 375);
    let rate = (b.actors()[0].skill_points() - sp) / 12.5;
    close(rate, 0.24);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn horn_module_counts_for_blocked_enemies_beside_the_target() {
    let mut b = scenario("char_4039_horn", 1, 2, Some("uniequip_002_horn"), 20, |spec| {
        still(spec);
        join(spec, chess("chess_char_1_02_b", 10));
    });
    let [main, held] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(held, (9.45, 9.));
    advance(&mut b, 10);
    b.reposition_enemy(main, (9., 9.));
    raise(&mut b, main, json!({"taunt":1}));
    advance(&mut b, 1);
    assert_eq!((b.actors()[main].blocker(), b.actors()[held].blocker()), (None, Some(1)));
    watch(&mut b);
    advance(&mut b, 120);
    let beside = hits(&b, "splash").into_iter().find(|h| h.target == held).unwrap();
    let shot = hits(&b, "").into_iter().find(|h| h.target == main && h.time == beside.time).unwrap();
    close(beside.amount / shot.amount, 1.1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn horn_flare_shell_hits_invisible_enemies_beside_the_target() {
    let mut b = scenario("char_4039_horn", 0, 2, None, 20, still);
    let [seen, hidden] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(seen, (9., 9.));
    b.reposition_enemy(hidden, (9., 9.));
    hide(&mut b, hidden);
    watch(&mut b);
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let at = |j: usize| move |b: &Battle| hits(b, "").iter().any(|h| h.target == j && h.amount > 1.5 * b.actors()[0].attack());
    let shot = until(&mut b, 200, at(seen));
    assert!(at(hidden)(&b), "{shot}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fiammetta_keeps_the_shell_and_marks_when_redeployed() {
    use simcore_engine::engine::RedeployCost;
    for skill in [1, 2] {
        let b = scenario("char_300_phenxi", skill, 1, None, 1, |_| {});
        let last = (0..40).rev().find(|&c| b.battlefield().inside((9, c))).unwrap();
        let mut b = scenario("char_300_phenxi", skill, 1, None, 20, |spec| {
            spec["players"][0]["units"][0]["col"] = json!(last - 2);
            still(spec);
        });
        let j = foes(&b)[0];
        b.reposition_enemy(j, (f64::from(last), 9.));
        watch(&mut b);
        cast(&mut b);
        let attacks = b.actors()[0].attack_count();
        let mut launched = false;
        for _ in 0..240 {
            advance(&mut b, 1);
            if skill == 1 {
                b.edit_projectiles(|p| {
                    launched |= p.source == Some(0);
                    true
                });
            } else {
                launched = b.actors()[0].attack_count() > attacks;
            }
            if launched { break; }
        }
        assert!(launched, "skill {skill}");
        b.knock_out(0);
        assert!(b.redeploy_home(0, RedeployCost::Free));
        b.actor_mut(0).put(Buff::new("test:replacement", json!({"atkFlat": 1e6})));
        b.actor_mut(0).set_no_attack(true);
        advance(&mut b, 70);
        let tag = if skill == 1 { "phenxi:s2" } else { "phenxi:s3" };
        let shell = hits(&b, tag);
        assert_eq!(shell.len(), 1, "skill {skill}");
        assert!(shell[0].source.is_none() && shell[0].amount < 100_000., "{shell:?}");
        if skill == 1 {
            let marks = hits(&b, "phenxi:mark");
            assert!(!marks.is_empty() && marks.iter().all(|h| h.source.is_none()), "{marks:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heatwave_belongs_to_its_launcher_after_redeployment() {
    use simcore_engine::engine::RedeployCost;
    for replace in [false, true] {
        let mut b = scenario("chess_char_6_16_a", 2, 1, None, 20, still);
        watch(&mut b);
        cast(&mut b);
        if replace {
            b.knock_out(0);
            assert!(b.redeploy_home(0, RedeployCost::Free));
            b.actor_mut(0).set_no_attack(true);
        }
        advance(&mut b, 160);
        let wave = hits(&b, "oxi:heatwave");
        let source = (!replace).then_some(0);
        assert!(!wave.is_empty() && wave.iter().all(|h| h.source == source), "{replace} {wave:?}");
    }
}
