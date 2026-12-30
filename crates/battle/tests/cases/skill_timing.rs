use crate::operator_field::{advance, cast, enemy, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{Status, TargetPriority};

#[derive(Debug, Default)]
struct Log {
    attacks: Vec<u32>,
    opened: usize,
    heals: Vec<u32>,
}

/// Records unit 0's attacks and heals by frame and the skills it opens.
fn watch(b: &mut Battle) {
    fn frame(b: &Battle) -> u32 {
        (b.time() * 30.).round() as u32
    }
    b.content_mut().insert(Log::default());
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = frame(b);
            b.content_mut().get_mut::<Log>().unwrap().attacks.push(now);
        }
    });
    b.hooks_mut().on_skill_open.on(0, false, |b, i, _| {
        if i == 0 {
            b.content_mut().get_mut::<Log>().unwrap().opened += 1;
        }
    });
    b.hooks_mut().on_heal.observe_all(-999, false, |b, source, _, _, _| {
        if source == Some(0) {
            let now = frame(b);
            b.content_mut().get_mut::<Log>().unwrap().heals.push(now);
        }
    });
}

fn log(b: &Battle) -> &Log {
    b.content().get::<Log>().unwrap()
}

fn next_attack(b: &mut Battle, limit: usize) -> u32 {
    let before = log(b).attacks.len();
    for _ in 0..limit {
        advance(b, 1);
        if log(b).attacks.len() > before {
            return log(b).attacks[before];
        }
    }
    panic!("no attack in {limit} frames: {:?}", log(b));
}

fn join(spec: &mut Value, id: &str, row: i32, col: i32) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let uid = units.len() + 1;
    units.push(json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],
        "skillIndex":0,"potential":1}));
}

fn far(spec: &mut Value, col: i32) {
    spec["routes"][0]["start"] = json!([9, col]);
}

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

const YAK: &str = "chess_char_1_06_b";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_block_starts_the_separate_combat_at_once() {
    let mut b = scenario("chess_char_1_18_b", 1, 1, None, 0, |spec| far(spec, 8));
    watch(&mut b);
    let shot = next_attack(&mut b, 200);
    let slime = enemy(&b);
    b.reposition_enemy(slime, (6.2, 9.));
    let blow = next_attack(&mut b, 200);
    assert_eq!(b.actors()[slime].blocker(), Some(0));
    assert!((14..=19).contains(&(blow - shot)), "{shot} {blow}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn switching_modes_discards_both_attack_clocks() {
    let first_slash = |block: bool| {
        let mut b = scenario("char_172_svrash", 2, 1, None, 0, |spec| far(spec, 8));
        watch(&mut b);
        let shot = next_attack(&mut b, 200);
        assert_eq!(b.actors()[0].attack_mode(), 0);
        let slime = enemy(&b);
        if block {
            b.reposition_enemy(slime, (6.2, 9.));
        }
        advance(&mut b, 4);
        assert_eq!(b.actors()[slime].blocker(), block.then_some(0));
        cast(&mut b);
        let slash = next_attack(&mut b, 80);
        assert_eq!(b.actors()[0].attack_mode(), 2);
        slash - shot - 4
    };
    let ranged = first_slash(false);
    assert!((12..=15).contains(&ranged), "{ranged}");
    assert_eq!(first_slash(true), ranged);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_ranged_attack_stays_weakened_when_its_target_is_blocked_meanwhile() {
    let landed = |x: f64| {
        let mut b = scenario("chess_char_1_18_b", 1, 1, None, 0, |spec| far(spec, 8));
        watch(&mut b);
        next_attack(&mut b, 200);
        let slime = enemy(&b);
        let hp = b.actors()[slime].hp();
        b.reposition_enemy(slime, (x, 9.));
        for _ in 0..10 {
            advance(&mut b, 1);
            if b.actors()[slime].hp() < hp {
                break;
            }
        }
        (b.actors()[slime].blocker(), hp - b.actors()[slime].hp())
    };
    let (free, held) = (landed(7.8), landed(6.4));
    assert_eq!((free.0, held.0), (None, Some(0)));
    assert!(free.1 > 0. && (free.1 - held.1).abs() < 1., "{free:?} {held:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skills_switch_the_attack_mode_and_give_it_back() {
    let (mut b, mon3tr, _) = crate::health_field::with_mon3tr();
    assert_eq!(b.actors()[mon3tr].attack_mode(), 0);
    cast(&mut b);
    advance(&mut b, 1);
    assert_eq!(b.actors()[mon3tr].attack_mode(), 2);
    b.end_skill(0);
    advance(&mut b, 1);
    assert_eq!(b.actors()[mon3tr].attack_mode(), 0);
    let mut b = scenario("char_250_phatom", 1, 1, None, 1, |_| {});
    assert_eq!(b.actors()[0].attack_mode(), 1);
    for _ in 0..1500 {
        advance(&mut b, 1);
        if !b.actors()[0].buffs().iter().any(|buff| buff.key == "phatom:skill") {
            break;
        }
    }
    advance(&mut b, 45);
    assert_eq!(b.actors()[0].attack_mode(), 0);
    let mut b = scenario("char_1015_aglna2", 2, 1, None, 20, |_| {});
    cast(&mut b);
    advance(&mut b, 1);
    assert_eq!(b.actors()[0].attack_mode(), 3);
    b.end_skill(0);
    advance(&mut b, 1);
    assert_eq!(b.actors()[0].attack_mode(), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_summon_puts_what_it_blocks_first_only_by_its_own_selector() {
    let mut b = scenario("chess_char_6_19_a", 0, 2, None, 5, |spec| {
        spec["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"token",
            "tokenId":"token_10030_mlyss_wtrman","ownerUid":1,"row":9,"col":7,"dir":"RIGHT","items":[]}));
    });
    advance(&mut b, 20);
    let [held, free] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(held, (7., 9.));
    b.reposition_enemy(free, (4., 9.));
    advance(&mut b, 1);
    assert_eq!(b.actors()[held].blocker(), Some(1));
    let mut order = [held, free];
    b.sort_enemy_targets(1, &mut order, None);
    assert_eq!(order, [free, held], "the shorter way to go comes first");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpianus_throws_his_anchor_beyond_his_own_reach() {
    let mut b = scenario("chess_char_5_10_a", 0, 1, None, 5, |spec| far(spec, 8));
    watch(&mut b);
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    advance(&mut b, 60);
    assert!(log(&b).opened > 0);
    assert!(log(&b).attacks.is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aak_keeps_his_shots_without_an_ally_to_take_them() {
    let opened = |ally: bool| {
        let mut b = scenario("char_225_haak", 1, 1, None, 5, |spec| {
            if ally {
                join(spec, YAK, 9, 7);
            }
        });
        watch(&mut b);
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        advance(&mut b, 150);
        log(&b).opened
    };
    assert_eq!(opened(false), 0);
    assert!(opened(true) > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_takes_back_the_shell_the_cast_was_waiting_for() {
    let mut b = scenario("chess_char_1_17_b", 0, 1, None, 0, |spec| far(spec, 8));
    watch(&mut b);
    next_attack(&mut b, 200);
    let slime = enemy(&b);
    let hp = b.actors()[slime].hp();
    b.apply_status(Some(slime), 0, StatusEvent::new(Status::Stun, 3.));
    advance(&mut b, 60);
    assert_eq!(b.actors()[slime].hp(), hp);
}

#[test]
fn harpoons_and_lassos_go_with_their_source() {
    for skill in ["skchr_glady_1", "skchr_ulpia_1", "skchr_poca_3"] {
        assert!(simcore_model::projectile_source::skill_stops_with_source(skill), "{skill}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fliers_change_places_with_the_first_in_line() {
    let mut b = scenario("chess_char_3_16_b", 2, 4, None, 20, |_| {});
    let all = foes(&b);
    for (n, &j) in all.iter().enumerate() {
        b.reposition_enemy(j, (7. + n as f64, 9.));
    }
    flags(&mut b, all[2], json!({"float":true}));
    advance(&mut b, 1);
    let mut order = all.clone();
    b.sort_enemy_targets(0, &mut order, None);
    assert_eq!(order, all);
    b.sort_enemy_targets(0, &mut order, Some(TargetPriority::Fly));
    assert_eq!(order, [all[2], all[1], all[0], all[3]]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_module_counts_an_enemy_nobody_can_aim_at() {
    for (id, module, key) in [
        ("chess_char_3_16_b", "uniequip_002_archet", "trait:archet_ground"),
        ("chess_char_2_02_b", "uniequip_002_bluep", "bluep:ground"),
        ("char_103_angel", "uniequip_003_angel", "trait:angel_ground"),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |_| {});
        let slime = enemy(&b);
        let on = |b: &Battle| b.actors()[0].buffs().iter().any(|buff| buff.key == key);
        assert!(on(&b), "{id}");
        flags(&mut b, slime, json!({"untargetable":true}));
        advance(&mut b, 2);
        assert!(on(&b), "{id}");
        b.reposition_enemy(slime, (14., 9.));
        advance(&mut b, 2);
        assert!(!on(&b), "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ground_module_keeps_a_contact_lifted_inside_its_aura() {
    for (id, module, key) in [
        ("chess_char_3_16_b", "uniequip_002_archet", "trait:archet_ground"),
        ("chess_char_2_02_b", "uniequip_002_bluep", "bluep:ground"),
        ("char_103_angel", "uniequip_003_angel", "trait:angel_ground"),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |_| {});
        let j = enemy(&b);
        let at = b.actors()[j].position();
        let on = |b: &Battle| b.actors()[0].buffs().iter().any(|buff| buff.key == key);
        assert!(on(&b), "{id}");
        flags(&mut b, j, json!({"float":true}));
        advance(&mut b, 2);
        assert!(b.actors()[j].is_flying());
        assert!(on(&b), "{id} lost the buff before exit");
        b.reposition_enemy(j, (14., 9.));
        advance(&mut b, 2);
        assert!(!on(&b), "{id}");
        b.reposition_enemy(j, at);
        advance(&mut b, 2);
        assert!(!on(&b), "{id} admitted a flier");
        b.actor_mut(j).remove("test:flags");
        advance(&mut b, 2);
        assert!(on(&b), "{id} did not retry on landing");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_healing_projectile_follows_the_patient() {
    let flight = |moved: bool| {
        let mut b = scenario("chess_char_1_15_b", 0, 1, None, 1, |spec| {
            join(spec, YAK, 9, 7);
            far(spec, 14);
        });
        watch(&mut b);
        let hp = b.actors()[1].max_hp() * 0.3;
        b.actor_mut(1).set_current_hp(hp);
        let sent = next_attack(&mut b, 200);
        if moved {
            assert!(b.relocate_ally(1, (9, 9)));
        }
        advance(&mut b, 30);
        log(&b).heals.iter().find(|&&t| t >= sent).unwrap() - sent
    };
    // One tile, then three, at 7 tiles a second.
    assert!((4..=6).contains(&flight(false)), "{}", flight(false));
    assert!((12..=14).contains(&flight(true)), "{}", flight(true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemys_area_passes_an_invulnerable_ally_by() {
    let mut b = scenario(YAK, 0, 1, None, 5, |_| {});
    let slime = enemy(&b);
    assert!(b.enemy_area_selectable(slime, 0));
    flags(&mut b, 0, json!({"invulnerable": true}));
    advance(&mut b, 1);
    assert!(!b.enemy_area_selectable(slime, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn combat_contact_ignores_target_free_but_not_invincibility() {
    for (state, hit) in [("untargetable", true), ("invulnerable", false)] {
        let mut b = scenario("chess_char_1_18_b", 1, 1, None, 0, |spec| far(spec, 8));
        watch(&mut b);
        next_attack(&mut b, 200);
        let slime = enemy(&b);
        flags(&mut b, slime, json!({(state): true}));
        b.reposition_enemy(slime, (6.2, 9.));
        advance(&mut b, 20);
        assert_eq!(b.actors()[slime].blocker(), Some(0));
        assert_eq!(log(&b).attacks.len() == 2, hit, "{state}");
    }
}
