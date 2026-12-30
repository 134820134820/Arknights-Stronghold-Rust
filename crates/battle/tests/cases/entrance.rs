// A unit that comes onto the field first plays its entrance, and only then acts.
use super::bench_entry::{foe, joined, kazimierz_spec, knock_out, start, wait};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

/// Left on a unit by a test's own listener.
#[derive(Debug, Clone)]
struct Seen(usize);

fn frame(b: &Battle) -> u32 {
    (b.time() * 30.).round() as u32
}

/// A melee reserve that has just taken a fallen piece's tile, with the enemy standing on it.
fn replacement() -> (Battle, usize, usize) {
    replacement_by("chess_char_3_12_a")
}

fn replacement_by(chess: &str) -> (Battle, usize, usize) {
    replacement_of(chess, json!(null))
}

fn replacement_of(chess: &str, diy: Value) -> (Battle, usize, usize) {
    let mut reserve = json!({"uid":9,"kind":"chess","chessId":chess,"items":[],"idx":0,
        "bonds":["kazimierzShip"]});
    if !diy.is_null() {
        reserve["diy"] = diy;
    }
    let mut b = start(&kazimierz_spec(json!([reserve])));
    knock_out(&mut b, 1);
    let unit = joined(&b, 9).unwrap();
    let enemy = foe(&b).unwrap();
    let (x, y) = b.actors()[unit].position();
    b.actor_mut(enemy).set_position((x, y));
    (b, unit, enemy)
}

fn hit(b: &mut Battle, unit: usize, enemy: usize) -> f64 {
    let before = b.actors()[unit].current_hp();
    b.deal_damage(unit, crate::support::ordinary_damage(Some(enemy), DamageType::True, 1.));
    before - b.actors()[unit].current_hp()
}

fn first_strike(b: &mut Battle, unit: usize) -> u32 {
    let from = frame(b);
    while !b.actors()[unit].last_attack_time().is_finite() {
        support::step(b).unwrap();
        assert!(frame(b) < from + 150, "no attack");
    }
    (b.actors()[unit].last_attack_time() * 30.).round() as u32 - from
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_replacement_acts_after_its_entrance() {
    let (mut b, unit, enemy) = replacement();
    // Damage needs no selecting.
    assert_eq!(hit(&mut b, unit, enemy), 1.);
    let mut held = false;
    for tick in 0..30 {
        assert!(b.actors()[unit].is_entering(), "{tick}");
        assert!(!b.enemy_can_target(enemy, unit, false), "{tick}");
        support::step(&mut b).unwrap();
        held |= b.actors()[enemy].blocker == Some(unit);
        assert!(!b.actors()[unit].last_attack_time().is_finite(), "{tick}");
    }
    // It holds the tile and blocks from the moment it lands.
    assert!(held);
    assert!(!b.actors()[unit].is_entering());
    assert!(b.enemy_can_target(enemy, unit, false));
    assert_eq!(hit(&mut b, unit, enemy), 1.);
}

/// A skill cast in place leaves the entrance alone, one that enters the SKILL state ends it there and then
/// (nothing that waits for the entrance's end comes any more), and a few have to wait for its end.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_can_open_during_the_entrance() {
    let open = |chess: &str, skill: &str, switch: bool, during_born: bool| {
        let (mut b, unit, enemy) = replacement_by(chess);
        let k = b.actors()[unit].skill_definition().unwrap();
        assert_eq!(&*k.id, skill);
        let cast = k.cast.as_ref().unwrap();
        assert_eq!((cast.switch, cast.during_born), (switch, Some(during_born)));
        b.hooks_mut().on_located.on(0, false, |b, i, _| {
            b.actor_mut(i).content_mut().insert(Seen(1));
        });
        b.gain_skill_points(unit, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        let ends = switch && during_born;
        assert_eq!(b.activate_ready_skill(unit, SkillActivation::Explicit), during_born, "{skill}");
        assert_eq!(b.actors()[unit].is_entering(), !ends, "{skill}");
        assert_eq!(b.enemy_can_target(enemy, unit, false), ends, "{skill}");
        for tick in 0..30 {
            assert_eq!(b.actors()[unit].is_entering(), !ends, "{skill} {tick}");
            assert!(during_born || b.actors()[unit].skill_casts() == 0, "{skill} {tick}");
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.fault(), None);
        assert!(!b.actors()[unit].is_entering(), "{skill}");
        assert_eq!(b.actors()[unit].content().get::<Seen>().is_some(), !ends, "{skill}");
    };
    open("chess_char_1_06_a", "skchr_yak_2", false, true);
    open("chess_char_3_12_a", "skchr_blemsh_3", true, true);
    // 灵知 S2 waits.
    open("chess_char_4_09_a", "skchr_gnosis_2", true, false);
}

/// The blocker stays the target of the enemy's attack while it lives, selectable or not. The enemy swings at a
/// unit still in its entrance, and the hit does nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_hurts_its_blocker_during_the_entrance() {
    let (mut b, unit, enemy) = replacement();
    b.actor_mut(enemy).set_base_attack_and_hp(1000., 1e9);
    let full = b.actors()[unit].hp();
    let mut hurt = false;
    b.hooks_mut().on_enemy_attack_start.on(0, false, |b, i, targets| {
        assert_eq!(targets.len(), 1);
        assert!(b.actors()[targets[0]].is_entering());
        b.actor_mut(i).content_mut().insert(Seen(targets[0]));
    });
    while b.actors()[unit].is_entering() {
        support::step(&mut b).unwrap();
        hurt |= b.actors()[unit].is_entering() && b.actors()[unit].hp() < full;
    }
    assert!(hurt);
    assert_eq!(b.actors()[enemy].blocker, Some(unit));
    assert_eq!(b.actors()[enemy].content().get::<Seen>().unwrap().0, unit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_entrance_delays_the_first_attack_by_exactly_its_length() {
    let (mut entering, unit, _) = replacement();
    let landed = first_strike(&mut entering, unit);
    // The same piece, already standing when the enemy arrives.
    let (mut standing, unit, enemy) = replacement();
    let near = standing.actors()[enemy].position();
    standing.actor_mut(enemy).set_position((9., 12.));
    for _ in 0..40 {
        support::step(&mut standing).unwrap();
        standing.actor_mut(enemy).set_position((9., 12.));
    }
    assert!(!standing.actors()[unit].last_attack_time().is_finite());
    standing.actor_mut(enemy).set_position(near);
    assert_eq!(landed, first_strike(&mut standing, unit) + 30);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_entrance_runs_on_through_a_stun_and_leaves_sp_and_healing_alone() {
    // 角峰 recovers SP by time.
    let (mut b, unit, _) = replacement_by("chess_char_1_06_a");
    b.status(unit, unit, Status::Stun, 0.5);
    b.actor_mut(unit).set_current_hp(1.);
    b.heal(unit, unit, 50., false);
    assert!(b.actors()[unit].current_hp() > 1.);
    let sp = b.actors()[unit].skill_points();
    for _ in 0..29 {
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[unit].is_entering());
    assert_eq!(b.actors()[unit].skill_points(), sp);
    support::step(&mut b).unwrap();
    assert_eq!(b.actors()[unit].skill_points(), sp + 1.);
    assert!(!b.actors()[unit].is_entering());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_roster_plays_its_entrance_only_when_the_pieces_are_set_down() {
    let mut spec = kazimierz_spec(json!([]));
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    // Fixtures without the opening start with everyone in place.
    let mut b = support::build(&spec, &data).unwrap();
    support::step(&mut b).unwrap();
    assert!(b.actors()[0].alive && !b.actors()[0].is_entering());
    spec["flags"]["leadIn"] = json!(3.5);
    let mut b = support::build(&spec, &data).unwrap();
    support::step(&mut b).unwrap();
    let first = b.actors().iter().position(|a| a.alive).unwrap();
    assert!(b.actors()[first].is_entering());
    while b.time() < 3.4 {
        support::step(&mut b).unwrap();
    }
    assert!((0..6).all(|i| b.actors()[i].alive && !b.actors()[i].is_entering()));
}

/// A second, the clip itself, or nothing at all.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_summon_with_an_entrance_waits_and_one_without_does_not() {
    use simcore_model::ally_born::ally_born_time;
    let place = |key: &str| {
        let (mut b, unit, _) = replacement();
        let mut token = (*b.actors()[unit].unit_content().unwrap()).clone();
        token.id = key.into();
        token.character_id = Default::default();
        let at = b.actors()[unit].position();
        let j = b
            .spawn_token(
                std::rc::Rc::new(token),
                json!(key),
                Some(unit),
                b.actors()[unit].tile(),
                simcore_engine::engine::SummonPlacement::Mobile { x: at.0, y: at.1 },
            )
            .unwrap();
        let mut frames = 0;
        while b.actors()[j].is_entering() {
            support::step(&mut b).unwrap();
            frames += 1;
        }
        frames
    };
    assert_eq!(place("token_10026_bgsnow_subbow"), 30);
    // The clip's own length.
    assert_eq!(place("token_10012_rosmon_shield"), 4);
    assert_eq!(place("token_10008_cqbw_box"), 15);
    assert_eq!(ally_born_time("token_10028_vigil_wolf"), Some(0.));
    assert_eq!(place("token_10028_vigil_wolf"), 0);
}

/// What a kit starts at the end of the entrance.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_stacks_and_first_withdrawal_come_when_the_entrance_ends() {
    let ramp = |b: &Battle, unit: usize| {
        let ramp = b.actors()[unit].buffs().iter().find(|x| x.key == "trait:libratorRamp");
        ramp.map_or(0., |x| x.mods()["atkPct"].as_f64().unwrap())
    };
    // 玛恩纳 and 司霆惊蛰: the module's opening stacks.
    let leizi = json!({"charId":"char_1043_leizi2","skillIndex":0,"uniEquipId":"uniequip_002_leizi2"});
    for (chess, diy) in [("chess_char_4_13_b", json!(null)), ("chess_char_5_diy1_b", leizi)] {
        let (mut b, unit, _) = replacement_of(chess, diy);
        for _ in 0..29 {
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[unit].is_entering());
        let before = ramp(&b, unit);
        support::step(&mut b).unwrap();
        assert!(ramp(&b, unit) >= before + 1., "{chess}: {before} {}", ramp(&b, unit));
    }
    // 伊内丝 S3: her first placement only leaves the sentry.
    let (mut b, unit, _) =
        replacement_of("chess_char_5_diy1_a", json!({"charId":"char_4087_ines","skillIndex":2}));
    for tick in 0..30 {
        assert!(b.actors()[unit].alive, "{tick}");
        support::step(&mut b).unwrap();
    }
    assert!(!b.actors()[unit].alive);
    assert_eq!(b.actors()[unit].skill_casts(), 0);
    // The second one opens her skill as she lands.
    while !b.actors()[unit].alive {
        wait(&mut b, 1. / 60.);
        assert!(b.time() < 60.);
    }
    assert!(b.actors()[unit].is_entering());
    assert_eq!(b.actors()[unit].skill_casts(), 1);
}

/// 温蒂 on high ground: her module pays half her cost back once she has settled.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_gets_her_cost_back_after_the_entrance() {
    let mut spec = kazimierz_spec(json!([]));
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_4_05_b");
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87 & !2; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
    }
    knock_out(&mut b, 0);
    while !b.actors()[0].alive {
        wait(&mut b, 1. / 60.);
        assert!(b.time() < 200.);
    }
    let dp = b.available_dp(0);
    for _ in 0..29 {
        support::step(&mut b).unwrap();
        assert_eq!(b.available_dp(0), dp);
    }
    support::step(&mut b).unwrap();
    assert_eq!(b.available_dp(0), dp + 9.);
}

/// 机械师 S3: 结构性原理 set down during the skill charges once its entrance is over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mcnist_summon_charges_after_its_entrance() {
    use crate::attack_field::{board_spec, build_board, cast, op, step};
    let mut b = build_board(board_spec(
        vec![
            op("chess_char_6_15_b", 2, 5),
            crate::summon_field::token("token_10069_mcnist_mcgraf", 7),
        ],
        "enemy_1007_slime",
        10,
        1,
    ));
    step(&mut b, 16);
    b.withdraw_token(1);
    step(&mut b, 1);
    cast(&mut b);
    while !b.actors()[0].active {
        step(&mut b, 1);
    }
    assert!(!b.actors()[1].alive);
    assert!(b.redeploy_token_at(1, (9, 7)));
    while b.actors()[1].is_entering() {
        assert!(b.actors()[1].alive);
        step(&mut b, 1);
    }
    assert!(!b.actors()[1].alive, "it is on its way");
}

/// A skill that opens on deployment has to be in the table: one that is not stops the battle, whatever its owner
/// waits for.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_unknown_skill_that_opens_by_itself_is_an_error() {
    let place = |skill: &str| {
        let (mut b, unit, _) = replacement_by("chess_char_3_11_a");
        let mut token = (*b.actors()[unit].unit_content().unwrap()).clone();
        let k = token.skill.as_mut().unwrap();
        assert!(k.activate_on_deploy);
        k.id = skill.into();
        let at = b.actors()[unit].position();
        let key = token.id.to_string();
        let j = b
            .spawn_token(
                std::rc::Rc::new(token),
                json!(key),
                Some(unit),
                b.actors()[unit].tile(),
                simcore_engine::engine::SummonPlacement::Mobile { x: at.0, y: at.1 },
            )
            .unwrap();
        while b.actors()[j].is_entering() && b.fault().is_none() {
            assert_eq!(b.actors()[j].skill_casts(), 0);
            support::step(&mut b).unwrap();
        }
        (b.actors()[j].skill_casts(), b.fault().map(str::to_string))
    };
    // 斯卡蒂 S2 waits for the end of the entrance.
    assert_eq!(place("skchr_skadi_2"), (1, None));
    let (casts, fault) = place("skchr_blemsh_3");
    assert_eq!(casts, 0);
    assert!(fault.unwrap().contains("skchr_blemsh_3"));
}
