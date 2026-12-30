use crate::attack_field::{
    board_spec, build_board, cast, defender, exit, field, op, scenario, step,
};
use crate::summon_field::{enemies, token};
use serde_json::json;
use simcore_engine::engine::{Battle, Flag};
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn styler_withdrawal_removes_both_shields_and_defense() {
    for remove in [false, true] {
        let mut b = field(
            vec![
                op("chess_char_3_19_b", 0, 6),
                token("token_10018_robrta_mach", 7),
                defender(8),
            ],
            12,
            1,
        );
        let def = b.actors()[2].defense();
        assert!(b.actors()[2].buffs().iter().any(|x| x.key == "robrta:def"));
        if remove {
            b.withdraw_token(1);
        }
        let before = b.actors()[2].hp();
        for _ in 0..2 {
            b.deal_damage(2, crate::support::ordinary_damage(None, DamageType::Arts, 100.));
        }
        assert_eq!(b.actors()[2].hp() < before, remove);
        assert_eq!(b.actors()[2].defense() < def, remove);
    }
}

fn turdus() -> Battle {
    let mut b = field(vec![op("chess_char_3_03_b", 1, 6), defender(7)], 11, 2);
    b.lose_hp(1, b.actors()[1].max_hp() * 0.8, None, &[]);
    cast(&mut b);
    step(&mut b, 30);
    assert!(b.actors()[1].flag(Flag::Camou));
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_camouflage_tracks_blocking() {
    let mut b = turdus();
    let enemy = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let pos = b.actors()[1].position();
    b.actor_mut(enemy).set_position(pos);
    step(&mut b, 6);
    assert!(b.actors()[1].is_blocking());
    assert!(!b.actors()[1].flag(Flag::Camou));
    b.kill_wave_actor(enemy, None);
    step(&mut b, 6);
    assert!(!b.actors()[1].is_blocking());
    assert!(b.actors()[1].flag(Flag::Camou));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_applied_heal_survives_caster_exit() {
    for kill in [false, true] {
        let mut b = turdus();
        exit(&mut b, 0, kill);
        let mut ticks = vec![];
        for f in 1..=390 {
            let hp = b.actors()[1].hp();
            step(&mut b, 1);
            if b.actors()[1].hp() > hp {
                ticks.push((f, b.actors()[1].hp() - hp));
            }
        }
        assert_eq!(ticks.len(), 12, "{ticks:?}");
        assert!(
            ticks
                .windows(2)
                .all(|w| w[1].0 - w[0].0 == 30 && (w[1].1 - w[0].1).abs() < 1e-6)
        );
        assert!(!b.actors()[1].flag(Flag::Camou));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shade_block_down_ends_at_last_exit() {
    for kill in [false, true] {
        let mut b = scenario(vec![defender(6)], "enemy_9034_acblk", 10, 2);
        let enemies: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_enemy())
            .map(|(j, _)| j)
            .collect();
        let (x, y) = b.actors()[0].position();
        let base = b.actors()[0].block_capacity();
        for &i in &enemies {
            b.actor_mut(i).set_position((x, y + 1.));
        }
        step(&mut b, 3);
        assert_eq!(b.actors()[0].block_capacity(), base - 1.);
        for (k, i) in enemies.into_iter().enumerate() {
            if kill {
                b.kill_wave_actor(i, None);
            } else {
                b.actor_mut(i).set_position((x, y + 4.));
            }
            step(&mut b, 2);
            assert_eq!(
                b.actors()[0].block_capacity(),
                if k == 0 { base - 1. } else { base }
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angel_grant_ends_with_source() {
    for kill in [false, true] {
        let mut b = field(
            vec![op("char_103_angel", 0, 6), op("chess_char_1_12_b", 0, 7)],
            12,
            1,
        );
        let before = b.actors()[1].attack();
        let hp = b.actors()[1].max_hp();
        exit(&mut b, 0, kill);
        step(&mut b, 3);
        let target = &b.actors()[1];
        assert!(target.alive);
        assert!(
            (before / target.attack() - 1.08).abs() < 0.001,
            "{} -> {}",
            before,
            target.attack()
        );
        assert!((hp / target.max_hp() - 1.13).abs() < 0.001);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmon_grant_ends_with_source() {
    for kill in [false, true] {
        let mut b = field(
            vec![op("chess_char_5_15_b", 0, 6), op("chess_char_1_09_b", 0, 7)],
            12,
            1,
        );
        let before = b.actors()[1].attack();
        let hp = b.actors()[1].max_hp();
        exit(&mut b, 0, kill);
        step(&mut b, 3);
        let target = &b.actors()[1];
        assert!(target.alive);
        assert!(
            (before / target.attack() - 1.08).abs() < 0.001,
            "{} -> {}",
            before,
            target.attack()
        );
        assert!((hp / target.max_hp() - 1.).abs() < 0.001);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn styler_detaches_from_a_freeling_created_during_combat() {
    let mut b = field(
        vec![
            op("chess_char_3_19_b", 0, 5),
            token("token_10018_robrta_mach", 7),
            op("chess_char_6_17_b", 0, 6),
        ],
        8,
        1,
    );
    step(&mut b, 60);
    let t = b
        .actors()
        .iter()
        .position(|a| a.alive && a.key() == "token_10015_dusk_drgn")
        .unwrap();
    assert!(!b.in_initial_roster(t));
    let has_def = |b: &Battle| b.actors()[t].buffs().iter().any(|f| f.key == "robrta:def");
    assert!(has_def(&b));
    b.withdraw_token(1);
    assert!(b.actors()[t].alive);
    assert!(!has_def(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shade_covers_a_freeling_created_after_deployment() {
    let mut b = scenario(
        vec![op("chess_char_6_17_b", 0, 6)],
        "enemy_9034_acblk",
        8,
        1,
    );
    let shade = enemies(&b)[0];
    b.actor_mut(shade).remove("ab:stealth");
    step(&mut b, 58);
    let dragon = b
        .actors()
        .iter()
        .position(|a| a.alive && a.key() == "token_10015_dusk_drgn")
        .unwrap();
    assert!(!b.in_initial_roster(dragon));
    let block = b.actors()[dragon].block_capacity();
    b.actor_mut(shade).set_position((12., 9.));
    step(&mut b, 2);
    assert_eq!(b.actors()[dragon].block_capacity(), block + 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn graf_weaken_needs_the_mark_from_its_own_aura() {
    let mut spec = board_spec(
        vec![
            op("chess_char_6_15_b", 2, 5),
            token("token_10069_mcnist_mcgraf", 7),
        ],
        "enemy_1007_slime",
        10,
        3,
    );
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["atk"] = json!(100);
    let mut b = build_board(spec);
    step(&mut b, 16);
    cast(&mut b);
    step(&mut b, 90);
    assert!(b.actors()[0].active && b.actors()[1].alive);
    let ids = enemies(&b);
    let (x, y) = b.actors()[1].position();
    let base = 100.;
    for _ in 0..35 {
        for (&j, gap) in ids.iter().zip([1.05, 1.25, 1.55]) {
            b.actor_mut(j).set_position((x, y + gap));
        }
        step(&mut b, 1);
    }
    let attacks = ids
        .iter()
        .map(|&j| b.actors()[j].attack())
        .collect::<Vec<_>>();
    assert!(attacks[0] < base, "{attacks:?} {base}");
    assert_eq!(attacks[1], base, "{attacks:?}");
    assert_eq!(attacks[2], base);
}

const MACHINE: &str = "token_10018_robrta_mach";

fn styled(b: &Battle, j: usize) -> (bool, i32) {
    let buffs = b.actors()[j].buffs();
    let shield = buffs.iter().find(|f| f.key == "robrta:shield:2").map_or(0, |f| f.shield);
    (buffs.iter().any(|f| f.key == "robrta:def"), shield)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn styler_stays_twenty_five_seconds_and_is_placed_again_from_the_stock() {
    let mut b = field(
        vec![op("chess_char_3_19_b", 0, 5), token(MACHINE, 7), defender(8)],
        12,
        1,
    );
    let machine = 1;
    assert_eq!(b.actors()[machine].key(), MACHINE);
    assert!(b.actors()[machine].flag(Flag::Invulnerable));
    let hp = b.actors()[machine].hp();
    b.deal_damage(machine, crate::support::ordinary_damage(None, DamageType::True, 50.));
    assert_eq!(b.actors()[machine].hp(), hp);
    let stock = b.summon_stock(0);
    b.add_dp(0, 50.);
    b.deal_damage(2, crate::support::ordinary_damage(None, DamageType::Arts, 100.));
    assert_eq!(styled(&b, 2), (true, 1));
    let start = b.time();
    while b.summon_stock(0) == stock {
        assert!(b.time() - start < 40., "it never left");
        step(&mut b, 1);
    }
    let stay = b.time() - start;
    assert!((24.0..=26.5).contains(&stay), "{stay}");
    step(&mut b, 1);
    assert!(b.actors()[machine].alive);
    assert_eq!(b.summon_stock(0), stock - 1.);
    assert_eq!(styled(&b, 2), (true, 2));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn styler_shields_whoever_stands_in_front_with_its_own_layers() {
    let mut b = field(
        vec![op("chess_char_3_19_b", 0, 5), token(MACHINE, 7), defender(8), defender(4)],
        12,
        1,
    );
    assert_eq!(styled(&b, 2), (true, 2));
    assert_eq!(styled(&b, 3), (false, 0));
    b.deal_damage(2, crate::support::ordinary_damage(None, DamageType::Arts, 100.));
    assert_eq!(styled(&b, 2), (true, 1));
    let (front, away) = (b.actors()[2].position(), b.actors()[3].position());
    b.actor_mut(2).set_position(away);
    b.actor_mut(3).set_position(front);
    step(&mut b, 1);
    assert_eq!(styled(&b, 2), (false, 0));
    assert_eq!(styled(&b, 3), (true, 1));
    b.deal_damage(3, crate::support::ordinary_damage(None, DamageType::Arts, 100.));
    step(&mut b, 1);
    assert_eq!(styled(&b, 3), (true, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn styler_skill_end_only_adds_to_the_stock() {
    let mut b = field(vec![op("chess_char_3_19_b", 1, 5)], 12, 1);
    assert!(b.summon_stock(0) >= 3.);
    let count = b.actors().iter().filter(|a| a.key() == MACHINE).count();
    cast(&mut b);
    step(&mut b, 1500);
    assert_eq!(b.actors().iter().filter(|a| a.key() == MACHINE).count(), count);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vulpis_camouflage_after_her_third_skill_stops_while_she_blocks() {
    let mut b = field(vec![op("chess_char_3_13_a", 2, 6)], 11, 3);
    let foes = enemies(&b);
    cast(&mut b);
    step(&mut b, 5);
    b.kill_wave_actor(foes[0], Some(0));
    for _ in 0..3000 {
        if !b.actors()[0].active {
            break;
        }
        step(&mut b, 1);
    }
    assert!(!b.actors()[0].active);
    step(&mut b, 1);
    assert!(b.actors()[0].flag(Flag::Camou));
    let pos = b.actors()[0].position();
    b.actor_mut(foes[1]).set_position(pos);
    step(&mut b, 18);
    assert!(b.actors()[0].is_blocking());
    assert!(!b.actors()[0].flag(Flag::Camou));
    b.kill_wave_actor(foes[1], None);
    step(&mut b, 18);
    assert!(b.actors()[0].flag(Flag::Camou));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nasti_protects_melee_operators_placeable_on_ranged_tiles() {
    let mut b = scenario(
        vec![op("char_4212_nasti", 0, 4), op("chess_char_4_05_b", 0, 5), defender(7)],
        "enemy_1023_jmage",
        11,
        1,
    );
    step(&mut b, 5);
    let protected = |i: usize| b.actors()[i].buffs().iter().any(|f| f.key == "protect");
    assert_eq!([0, 1, 2].map(protected), [true, true, false]);
}
