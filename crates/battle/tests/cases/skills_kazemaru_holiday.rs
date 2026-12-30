use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, Flag, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn join(spec: &mut Value, id: &str, row: i32, col: i32, skill: usize) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let uid = units.len() + 1;
    units.push(json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":1}));
}

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

/// The hits that landed: who was struck, by how much, and the tags.
#[derive(Debug, Default)]
struct Hits(Vec<(usize, f64, Vec<&'static str>)>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        b.content_mut().get_or_default::<Hits>().0.push((target, amount, d.tags.to_vec()));
    });
}

fn struck(b: &Battle) -> Vec<usize> {
    let mut targets: Vec<_> = b.content().get::<Hits>().unwrap().0.iter().map(|h| h.0).collect();
    targets.sort();
    targets.dedup();
    targets
}

fn open(b: &mut Battle, i: usize) {
    b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
}

/// The targets of every attack unit 0 begins.
#[derive(Debug, Default)]
struct Strikes(Vec<Vec<usize>>);

fn watch_strikes(b: &mut Battle) {
    b.content_mut().insert(Strikes::default());
    b.hooks_mut().on_attack.on(999, false, |b, i, targets, _, _| {
        if i == 0 {
            let targets = targets.to_vec();
            b.content_mut().get_or_default::<Strikes>().0.push(targets);
        }
    });
}

fn strikes(b: &Battle) -> &[Vec<usize>] {
    &b.content().get::<Strikes>().unwrap().0
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kazemaru_strengthens_the_paper_doll_of_her_skill() {
    let mut b = scenario("chess_char_3_23_b", 1, 1, None, 20, |_| {});
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 30);
    let doll = b.actors().iter().find(|a| a.alive && a.key() == "token_10022_kazema_shadow").unwrap();
    close(doll.attack() / doll.unit_content().unwrap().stats.atk, 1.9);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kazemarus_stand_in_keeps_her_own_attributes() {
    for (module, bonus) in [("uniequip_002_kazema", 0.15), ("none", 0.)] {
        let mut b = scenario("chess_char_3_23_b", 0, 1, Some(module), 20, |_| {});
        let stats = |b: &Battle| [b.actors()[0].attack(), b.actors()[0].defenses().0];
        let [atk, def] = stats(&b);
        assert!(b.enter_doll(0));
        advance(&mut b, 30);
        assert!(has(&b, 0, "trait:substitute"));
        let now = stats(&b);
        close(now[0] / atk, 1. + bonus);
        close(now[1], def);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpianus_shares_his_stacks_with_whoever_is_there() {
    let mut b = scenario("chess_char_5_10_b", 0, 4, None, 20, |spec| join(spec, "chess_char_4_10_b", 9, 4, 0));
    let plain = b.actors()[1].max_hp();
    let own = b.actors()[0].max_hp();
    b.retreat(1, DeathReason::Retreat, false, false);
    for &j in &foes(&b)[..2] {
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    }
    advance(&mut b, 60);
    assert!(b.actors()[0].max_hp() > own);
    b.add_dp(0, 99.);
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 5);
    let two = b.actors()[1].max_hp() - plain;
    assert!(two > 1., "{two}");
    let j = foes(&b)[2];
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    advance(&mut b, 31);
    close((b.actors()[1].max_hp() - plain) / two, 1.5);
    b.retreat(0, DeathReason::Retreat, false, false);
    advance(&mut b, 1);
    close(b.actors()[1].max_hp(), plain);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpianus_nets_whom_he_blocks_then_the_farthest() {
    for blocked in [true, false] {
        let mut b = scenario("chess_char_5_10_b", 0, 3, None, 20, |_| {});
        let [near, mid, far] = foes(&b)[..] else { panic!() };
        for j in [near, mid, far] {
            flags(&mut b, j, json!({"unblockable": j != near || !blocked}));
        }
        b.reposition_enemy(near, (6.3, 9.));
        b.reposition_enemy(mid, (7.6, 9.));
        b.reposition_enemy(far, (8.4, 9.));
        advance(&mut b, 2);
        assert_eq!(b.actors()[near].blocker(), blocked.then_some(0));
        cast(&mut b);
        assert_eq!(b.spell_targets(0), [if blocked { near } else { far }]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn santallas_ice_falls_without_an_enemy() {
    let mut b = scenario("chess_char_4_27_b", 1, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (14., 6.));
    cast(&mut b);
    let shots = b.actors()[0].attack_count();
    advance(&mut b, 90);
    assert!(b.actors()[0].attack_count() > shots);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn santallas_ice_strikes_six_tenths_of_a_second_after_it_is_cast() {
    let mut b = scenario("chess_char_4_27_b", 1, 9, None, 30, |_| {});
    for (k, j) in foes(&b).into_iter().enumerate() {
        flags(&mut b, j, json!({"unblockable": true}));
        b.reposition_enemy(j, (7. + (k % 3) as f64, 8. + (k / 3) as f64));
    }
    cast(&mut b);
    watch(&mut b);
    let shots = b.actors()[0].attack_count();
    let (mut shot, mut frame) = (None, 0);
    while struck(&b).is_empty() {
        advance(&mut b, 1);
        frame += 1;
        if b.actors()[0].attack_count() > shots {
            shot.get_or_insert(frame);
        }
        assert!(frame < 120);
    }
    close(f64::from(frame - shot.unwrap()) * b.dt(), 0.6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deepcolor_blade_strikes_the_least_far_ahead() {
    let mut b = scenario("chess_char_3_10_b", 1, 5, None, 20, |_| {});
    let all = foes(&b);
    for (&j, (x, y)) in all.iter().zip([(5.8, 9.), (8.2, 9.), (7.4, 9.), (7., 9.), (6.6, 9.)]) {
        flags(&mut b, j, json!({"unblockable": true}));
        b.actor_mut(j).put(Buff::new("test:taunt", json!({"taunt": if x > 8. { 5. } else { 0. }})));
        b.reposition_enemy(j, (x, y));
    }
    cast(&mut b);
    watch_strikes(&mut b);
    advance(&mut b, 45);
    assert_eq!(strikes(&b)[0], [all[4], all[3], all[2]]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiia_reaches_for_the_blocked_first() {
    let mut b = scenario("chess_char_5_09_b", 1, 4, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 8, 0));
    let all = foes(&b);
    for &j in &all[1..] {
        flags(&mut b, j, json!({"unblockable": true}));
        b.actor_mut(j).put(Buff::new("test:taunt", json!({"taunt": 5.})));
        b.reposition_enemy(j, (7., 9.));
    }
    b.reposition_enemy(all[0], (8.2, 9.));
    advance(&mut b, 2);
    assert_eq!(b.actors()[all[0]].blocker(), Some(1));
    cast(&mut b);
    watch_strikes(&mut b);
    advance(&mut b, 60);
    assert_eq!(strikes(&b)[0][0], all[0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiias_vortex_slow_stays_until_it_runs_out() {
    let mut b = scenario("chess_char_5_09_b", 2, 2, None, 20, |_| {});
    let [e, other] = foes(&b)[..] else { panic!() };
    cast(&mut b);
    let mut frames = 0;
    while !has(&b, e, "glady:slow:1") {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 60);
    }
    b.reposition_enemy(e, (14., 6.));
    advance(&mut b, 40);
    assert!(has(&b, e, "glady:slow:1") && has(&b, other, "glady:slow:1"));
    advance(&mut b, 8);
    assert!(!has(&b, e, "glady:slow:1") && has(&b, other, "glady:slow:1"));
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!(!has(&b, other, "glady:slow:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_is_still_in_the_air_while_she_lands() {
    let mut b = scenario("chess_char_3_06_b", 0, 1, None, 20, |_| {});
    cast(&mut b);
    advance(&mut b, 40);
    let block = b.actors()[0].block_capacity();
    let mut frames = 0;
    while b.actors()[0].active {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 2000);
    }
    let mut landing = 0;
    while b.actors()[0].flag(Flag::BlockFly) {
        assert!(b.actors()[0].flag(Flag::Liftoff) && b.actors()[0].flag(Flag::Disarm));
        advance(&mut b, 1);
        close(b.actors()[0].block_capacity(), if b.actors()[0].flag(Flag::BlockFly) { block } else { block - 1. });
        landing += 1;
        assert!(landing < 60);
    }
    assert!((29..=31).contains(&landing), "{landing}");
}

#[derive(Debug, Default)]
struct Heals(Vec<(usize, f64)>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxas_normal_bolt_does_not_splash() {
    let mut b = scenario("chess_char_3_06_b", 1, 1, None, 20, |spec| {
        spec["spawns"][0]["time"] = json!(60.);
        join(spec, "chess_char_4_02_a", 9, 8, 0);
        join(spec, "chess_char_4_02_a", 9, 9, 0);
    });
    let hurt = |b: &mut Battle| {
        for (j, ratio) in [(1, 0.2), (2, 0.4)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
    };
    hurt(&mut b);
    b.content_mut().insert(Heals::default());
    b.hooks_mut().on_heal.observe_all(999, false, |b, source, target, _, _| {
        if source == Some(0) {
            let t = b.time();
            b.content_mut().get_or_default::<Heals>().0.push((target, t));
        }
    });
    let shots = b.actors()[0].attack_count();
    let mut frames = 0;
    while b.actors()[0].attack_count() == shots {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 120);
    }
    b.content_mut().get_or_default::<Heals>().0.clear();
    cast(&mut b);
    advance(&mut b, 28);
    let healed: Vec<_> = b.content().get::<Heals>().unwrap().0.iter().map(|h| h.0).collect();
    assert_eq!(healed, [1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_mixers_third_module_strengthens_her_behind_the_shield() {
    let mut b = scenario("char_4194_rmixer", 0, 1, Some("uniequip_003_rmixer"), 20, |spec| {
        spec["spawns"][0]["time"] = json!(60.);
    });
    let atk = b.actors()[0].attack();
    let stats = b.actors()[0].unit_content().unwrap().stats.atk;
    advance(&mut b, 260);
    assert!(has(&b, 0, "rmixer:shield"));
    close((b.actors()[0].attack() - atk) / stats, 0.15);
    let max = b.actors()[0].max_hp();
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, max * 0.4));
    advance(&mut b, 4);
    assert!(!has(&b, 0, "rmixer:shield"));
    close(b.actors()[0].attack(), atk);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_mixer_reloads_only_what_was_fired() {
    let field = |skill| {
        let mut b = scenario("char_4194_rmixer", skill, 1, None, 20, |spec| {
            join(spec, "chess_char_6_18_b", 9, 5, 0);
            join(spec, "chess_char_6_18_b", 10, 6, 0);
        });
        for i in [1, 2] {
            open(&mut b, i);
            flags(&mut b, i, json!({"disarm": true}));
        }
        advance(&mut b, 60);
        assert!([1, 2].iter().all(|&i| b.actors()[i].ammo_skill_running()));
        b
    };
    let rounds = |b: &Battle| [1, 2].map(|i| b.actors()[i].skill_rounds());

    let mut b = field(2);
    let full = rounds(&b);
    b.spend_skill_ammo(1, 1, None);
    cast(&mut b);
    advance(&mut b, 40);
    assert_eq!(rounds(&b), full);

    // The later one is full: the earlier one gets the round.
    let mut b = field(0);
    b.spend_skill_ammo(1, 2, None);
    cast(&mut b);
    let mut frames = 0;
    while rounds(&b) == [full[0] - 2, full[1]] {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 120);
    }
    assert!(rounds(&b)[0] > full[0] - 2 && rounds(&b)[1] == full[1], "{:?} {full:?}", rounds(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_mixers_counter_has_no_eye_for_who_hit_her() {
    let mut b = scenario("char_4194_rmixer", 2, 5, None, 30, |_| {});
    let all = foes(&b);
    for (k, &j) in all.iter().enumerate() {
        flags(&mut b, j, json!({"unblockable": true}));
        b.actor_mut(j).put(Buff::new("test:taunt", json!({"taunt": if k < 4 { 5. } else { 0. }})));
        b.reposition_enemy(j, (7., 9.));
    }
    cast(&mut b);
    advance(&mut b, 45);
    watch(&mut b);
    b.deal_damage(0, crate::support::ordinary_damage(Some(all[4]), DamageType::Phys, 10.));
    advance(&mut b, 10);
    let hits: Vec<_> = struck(&b).into_iter().filter(|&j| j != 0).collect();
    assert!(!hits.is_empty() && !hits.contains(&all[4]), "{hits:?}");
}

fn sure_spare(v: &mut Value) {
    if v.get("spareshot_chen.prob").is_some() {
        v["spareshot_chen.prob"] = json!(0.);
        v["prob"] = json!(1.);
    }
    match v {
        Value::Object(m) => m.values_mut().for_each(sure_spare),
        Value::Array(a) => a.iter_mut().for_each(sure_spare),
        _ => {}
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn holiday_chen_gives_other_snipers_the_talents_own_chance() {
    let mut spec = serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"].take();
    let chen = json!({"uid":1,"kind":"chess","chessId":"chess_char_6_diy1_a","row":9,"col":4,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6,
        "diy":{"charId":"char_1013_chen2","skillIndex":0}});
    spec["players"][0]["units"] = json!([chen]);
    join(&mut spec, "chess_char_6_18_b", 9, 6, 0);
    spec["routes"][0]["start"] = json!([9, 7]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1e8,"moveSpeed":0.001}}});
    let pack = crate::support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    sure_spare(&mut data);
    let mut b = crate::support::build(&spec, &data).unwrap();
    advance(&mut b, 20);
    open(&mut b, 1);
    advance(&mut b, 60);
    assert!(b.actors()[1].ammo_skill_running());
    let (rounds, shots) = (b.actors()[1].skill_rounds(), b.actors()[1].attack_count());
    advance(&mut b, 200);
    assert!(b.actors()[1].attack_count() > shots);
    assert_eq!(b.actors()[1].skill_rounds(), rounds);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn any_alchemy_unit_speeds_up_every_alchemists_module() {
    for (id, module, skill, other) in [
        ("chess_char_2_15_b", "uniequip_002_tinman", 1, "chess_char_3_05_b"),
        ("chess_char_3_05_b", "uniequip_002_hbound", 1, "chess_char_2_15_b"),
        ("chess_char_6_01_b", "uniequip_002_thorn2", 1, "chess_char_2_15_b"),
    ] {
        let mut b = scenario(id, skill, 1, Some(module), 40, |spec| join(spec, other, 9, 5, 1));
        let gained = |b: &mut Battle| {
            let before = b.actors()[0].skill_points();
            advance(b, 30);
            b.actors()[0].skill_points() - before
        };
        close(gained(&mut b), 1.);
        open(&mut b, 1);
        advance(&mut b, 60);
        let before = b.actors()[0].skill_points();
        advance(&mut b, 29);
        assert!(b.actors()[0].skill_points() > before, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hbound_throws_to_the_far_end_with_nobody_in_range() {
    for skill in [0, 1] {
        let mut b = scenario("chess_char_3_05_b", skill, 1, None, 30, |_| {});
        let e = foes(&b)[0];
        b.reposition_enemy(e, (14., 6.));
        advance(&mut b, 1);
        let far = b.range_tiles_of(0).filter(|t| t.0 == 9).map(|t| t.1).max().unwrap();
        assert!(far >= 8, "{far}");
        cast(&mut b);
        advance(&mut b, 45);
        watch(&mut b);
        b.reposition_enemy(e, (f64::from(far) + 1., 9.));
        advance(&mut b, 75);
        assert_eq!(struck(&b), [e]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lessing_can_swear_his_oath_stunned_but_not_silenced() {
    for (status, casts) in [(Status::Stun, true), (Status::Freeze, true), (Status::Silence, false)] {
        let mut b = scenario("char_4011_lessng", 2, 1, None, 20, |_| {});
        assert!(b.status(0, 0, status, 20.));
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        advance(&mut b, 60);
        assert_eq!(b.actors()[0].active, casts, "{status:?}");
        assert!(!casts || !b.actors()[0].flag(Flag::Stun));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_mechanist_reaches_only_the_enemies_his_arm_blocks() {
    let mut b = scenario("chess_char_6_15_b", 2, 2, None, 20, |spec| {
        let arm = json!({"kind":"token","uid":2,"tokenId":"token_10069_mcnist_mcgraf","ownerUid":1,"row":9,"col":9,"dir":"RIGHT","items":[]});
        spec["players"][0]["units"].as_array_mut().unwrap().push(arm);
    });
    let [held, free] = foes(&b)[..] else { panic!() };
    let arm = b.actors().iter().position(|a| a.key() == "token_10069_mcnist_mcgraf").unwrap();
    flags(&mut b, free, json!({"unblockable": true}));
    b.actor_mut(free).put(Buff::new("test:taunt", json!({"taunt": 5.})));
    cast(&mut b);
    b.reposition_enemy(held, (14., 6.));
    b.reposition_enemy(free, (14., 6.));
    advance(&mut b, 60);
    assert!(b.actors()[arm].alive && b.actors()[arm].tile().1 >= 9);
    watch_strikes(&mut b);
    for _ in 0..200 {
        let (x, y) = b.actors()[arm].position();
        b.reposition_enemy(held, (x + 0.1, y));
        b.reposition_enemy(free, (x - 0.1, y));
        advance(&mut b, 1);
    }
    let targets = strikes(&b);
    assert!(b.actors()[0].active && !targets.is_empty(), "{:?}", b.actors()[arm].tile());
    assert!(targets.iter().all(|t| t[..] == [held]), "{targets:?} {held}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn holiday_chens_slime_clings_for_a_moment() {
    let mut b = scenario("char_1013_chen2", 1, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    cast(&mut b);
    let mut frames = 0;
    while !has(&b, e, "chen2:slime#1") {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 120);
    }
    b.reposition_enemy(e, (14., 6.));
    let mut frames = 0;
    while has(&b, e, "chen2:slime#1") {
        advance(&mut b, 1);
        frames += 1;
        assert!(frames < 12);
    }
    assert!(frames > 1, "{frames}");
}
