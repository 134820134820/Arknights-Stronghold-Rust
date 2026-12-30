use crate::operator_field::{advance, cast, close, enemy, field, scenario};
use crate::summon_field::enemies;
use serde_json::{Value, json};
use crate::attack_field::{self, defender, op};
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, PushDirection};
use simcore_model::combat::{DamageType, DeathReason};

/// Every damage event from now on: target, amount, tags.
#[derive(Debug, Default)]
struct Log(Vec<(usize, DamageEvent)>);

fn record(b: &mut Battle) {
    b.hooks_mut().on_damage_taken.on(0, false, |b: &mut Battle, j, d, _| {
        let hit = d.clone();
        b.content_mut().get_or_default::<Log>().0.push((j, hit));
    });
}

fn count(b: &Battle, want: impl Fn(usize, &DamageEvent) -> bool) -> usize {
    b.content().get::<Log>().map_or(0, |l| l.0.iter().filter(|(j, d)| want(*j, d)).count())
}

fn hold(b: &mut Battle, i: usize, key: &str, mods: Value) {
    let mut buff = Buff::new(key, mods);
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn holds(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|f| f.key == key)
}

fn tagged(b: &Battle, j: usize, tag: &str) -> usize {
    count(b, |to, d| to == j && d.tags.contains(&tag))
}

fn stat(b: &Battle, i: usize, key: &str) -> f64 {
    b.dump()["actors"][i]["computed"][key].as_f64().unwrap()
}

fn lethal(b: &mut Battle, i: usize) {
    b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::True, 1e7));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_dodge_refills_no_more_than_the_rounds_gone() {
    let mut b = field("char_1032_excu2", 1, 1);
    let j = enemy(&b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    hold(&mut b, 0, "test:dodge", json!({"dodgePhys": 1., "dodgeArts": 1.}));
    let strike = |b: &mut Battle| {
        let mut hit = crate::support::ordinary_damage(Some(j), DamageType::Phys, 10.);
        hit.path = simcore_engine::engine::DamagePath::Melee;
        hit = b.begin_enemy_attack(j, hit.kind).bind(hit);
        for _ in 0..20 {
            b.deal_damage(0, hit.clone());
        }
    };
    let full = b.actors()[0].skill_rounds();
    strike(&mut b);
    assert_eq!(b.actors()[0].skill_rounds(), full);
    b.spend_skill_ammo(0, 2, None);
    strike(&mut b);
    assert_eq!(b.actors()[0].skill_rounds(), full);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_first_hit_counts_among_the_bounces() {
    for (id, skill, total) in [("chess_char_3_15_b", 0, 3), ("chess_char_5_18_b", 0, 3)] {
        let mut b = field(id, skill, 6);
        record(&mut b);
        cast(&mut b);
        advance(&mut b, 20);
        while count(&b, |_, d| d.is_skill) == 0 {
            advance(&mut b, 1);
        }
        // one attack alone
        let mut disarmed = Buff::new("test:disarmed", Value::Null);
        disarmed.flags = json!({"disarm": true});
        disarmed.persist = true;
        b.actor_mut(0).put(disarmed);
        advance(&mut b, 120);
        assert_eq!(count(&b, |_, d| d.is_skill && d.source == Some(0)), total, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_swordstorm_spares_flyers() {
    let mut b = field("char_1028_texas2", 1, 2);
    let foes = enemies(&b);
    b.actor_mut(foes[1]).set_enemy_flight(true);
    b.retreat(0, DeathReason::Retreat, false, false);
    record(&mut b);
    b.add_dp(0, 99.);
    // the skill comes with her deployment
    while !b.actors()[0].alive {
        assert!(b.time() < 60.);
        advance(&mut b, 1);
    }
    advance(&mut b, 60);
    assert_eq!((tagged(&b, foes[0], "burst"), tagged(&b, foes[1], "burst")), (1, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nearl_strikes_only_selectable_ground_enemies_as_she_rises() {
    let mut b = scenario("chess_char_6_05_b", 0, 3, Some("uniequip_003_nearl2"), 20, |_| {});
    let foes = enemies(&b);
    b.actor_mut(foes[1]).set_enemy_flight(true);
    let mut unseen = Buff::new("test:unseen", Value::Null);
    unseen.flags = json!({"untargetable": true, "unblockable": true});
    b.actor_mut(foes[2]).put(unseen);
    record(&mut b);
    lethal(&mut b, 0);
    assert!(b.actors()[0].alive);
    let struck = |j| count(&b, |to, d| to == j && d.kind == DamageType::True);
    assert!(struck(foes[0]) > 0);
    assert_eq!((struck(foes[1]), struck(foes[2])), (0, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_throws_the_tide_along_her_line_past_a_flyer() {
    let mut b = field("chess_char_6_01_b", 1, 2);
    let foes = enemies(&b);
    b.actor_mut(foes[0]).set_enemy_flight(true);
    b.actor_mut(foes[0]).set_position((7., 10.));
    b.actor_mut(foes[1]).set_position((8., 9.));
    let mut unseen = Buff::new("test:unseen", Value::Null);
    unseen.flags = json!({"untargetable": true});
    b.actor_mut(foes[1]).put(unseen);
    cast(&mut b);
    advance(&mut b, 25);
    b.actor_mut(foes[1]).remove("test:unseen");
    advance(&mut b, 20);
    assert!(b.actors()[foes[1]].buffs().iter().any(|f| f.key.starts_with("thorn2:rot")));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ambusher_is_one_taunt_level_below_the_rest() {
    for id in ["chess_char_3_18_b", "chess_char_4_11_b", "char_4132_ascln"] {
        let b = field(id, 0, 1);
        assert_eq!(b.actors()[0].s.taunt, -1., "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_snow_child_is_the_source_of_its_own_wall_hit() {
    let mut up = defender(4);
    up["dir"] = json!("UP");
    let mut b = attack_field::scenario(vec![up], "enemy_10138_xdsnow", 6, 1);
    let i = enemies(&b)[0];
    let (row, col) = (7..=11)
        .flat_map(|r| (3..=9).map(move |c| (r, c)))
        .find(|&(r, c)| b.ground_at(f64::from(c), f64::from(r)) && !b.low_at(f64::from(c), f64::from(r + 1)))
        .unwrap();
    b.reposition_enemy(i, (f64::from(col), f64::from(row)));
    record(&mut b);
    let force = b.actors()[i].mass() + 1.;
    b.push_enemy(0, i, force, PushDirection::FixedFacing, false);
    advance(&mut b, 40);
    assert_eq!(count(&b, |j, d| j == i && d.source == Some(i) && d.tags.contains(&"wallHit")), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire_buys_herself_back_with_a_heal() {
    for (module, later) in [(None, false), (Some("uniequip_003_swire2"), true)] {
        let mut b = scenario("char_1033_swire2", 0, 1, module, 20, |spec| {
            spec["flags"]["dpInit"] = json!(50);
            spec["flags"]["dpMax"] = json!(99);
        });
        let mut healed = |taken: f64| {
            hold(&mut b, 0, "test:taken", json!({"healingTakenMul": taken}));
            lethal(&mut b, 0);
            assert_eq!(b.actors()[0].hp() == 1., later);
            advance(&mut b, if later { 2 } else { 0 });
            b.actors()[0].hp() - 1.
        };
        let whole = healed(1.);
        close(healed(0.5), whole / 2.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_mountain_blessing_heals_from_one_hp_once() {
    let mut b = field("chess_char_5_07_b", 0, 1);
    let mut test = Buff::new("test:taken", json!({"healingTakenMul": 0.5}));
    test.flags = json!({"healFree": true});
    b.actor_mut(0).put(test);
    b.hooks_mut().on_heal.observe_all(0, false, |b, source, j, _, opts| {
        if source == Some(0) && j == 0 && !opts.regen {
            assert_eq!(b.actors()[j].hp(), 1.);
            b.content_mut().get_or_default::<Vec<usize>>().push(j);
        }
    });
    lethal(&mut b, 0);
    assert_eq!(b.content().get::<Vec<usize>>(), Some(&vec![0]));
    close(b.actors()[0].hp(), 1. + b.actors()[0].max_hp() * 0.5);
    lethal(&mut b, 0);
    assert!(!b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hellagur_rises_on_the_next_frame() {
    let mut b = scenario("chess_char_4_03_b", 1, 1, Some("uniequip_003_helage"), 20, |_| {});
    for _ in 0..2 {
        lethal(&mut b, 0);
        assert_eq!((b.actors()[0].alive, b.actors()[0].hp()), (true, 1.));
    }
    advance(&mut b, 2);
    let ratio = b.actors()[0].hp_ratio();
    assert!(ratio > 0.3 && ratio < 0.32, "{ratio}");
    lethal(&mut b, 0);
    assert!(!b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dread_spread_by_a_death_adds_up_with_other_slows() {
    let mut b = field("char_4132_ascln", 1, 2);
    let foes = enemies(&b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let dread = |b: &Battle, j: usize| {
        b.actors()[j].buffs().iter().find(|f| f.key.starts_with("ascln:dread")).map(|f| f.mods().clone())
    };
    b.actor_mut(foes[1]).remove("ascln:dread");
    b.lose_hp(foes[0], 1e7, Some(0), &[]);
    let spread = dread(&b, foes[1]).unwrap();
    assert!(spread["movePct"].as_f64().unwrap() < 0. && spread.get("moveMul").is_none(), "{spread}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exusiai_steals_attack_speed_past_the_percentages() {
    let mut b = attack_field::field(vec![op("char_1041_angel2", 1, 6), op("chess_char_1_10_a", 0, 7)], 9, 1);
    for i in [0, 1] {
        hold(&mut b, i, "test:haste", json!({"aspdPct": 0.5}));
    }
    let speed = |b: &Battle| [0, 1].map(|i| stat(b, i, "aspd"));
    let before = speed(&b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let stolen = b.actors()[0].buffs().iter().find(|f| f.key == "angel2:steal").unwrap();
    let points = stolen.mods()["aspdFinal"].as_f64().unwrap();
    let after = speed(&b);
    close(after[0] - before[0], points);
    close(before[1] - after[1], points);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_sanctuary_adds_its_resistance_to_other_percentages() {
    let mut b = attack_field::field(vec![op("chess_char_4_22_b", 2, 6), defender(7)], 9, 1);
    hold(&mut b, 1, "test:res", json!({"resFlat": 20.}));
    let base = stat(&b, 1, "res");
    cast(&mut b);
    crate::cast_field::open(&mut b);
    advance(&mut b, 2);
    let alone = stat(&b, 1, "res");
    assert!(alone > base, "{alone} {base}");
    hold(&mut b, 1, "test:pct", json!({"resPct": 0.2}));
    close(stat(&b, 1, "res") - alone, 0.2 * base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_sickles_reach_the_eight_tiles_around_each_bearer() {
    let mut b = attack_field::field(vec![op("chess_char_5_16_b", 1, 6), defender(5), defender(3)], 10, 3);
    let foes = enemies(&b);
    record(&mut b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    for _ in 0..60 {
        b.actor_mut(foes[0]).set_position((7.4, 10.4));
        b.actor_mut(foes[1]).set_position((3.4, 10.4));
        b.actor_mut(foes[2]).set_position((7.6, 9.));
        advance(&mut b, 1);
    }
    let cut = |j| tagged(&b, j, "bloodSickle") > 0;
    assert_eq!((cut(foes[0]), cut(foes[1]), cut(foes[2])), (true, true, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_ward_puts_to_sleep_whoever_stands_on_the_tiles_around() {
    let mut b = field("char_4056_titi", 1, 2);
    let foes = enemies(&b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    assert!(holds(&b, 0, "titi:ward"));
    for _ in 0..20 {
        b.actor_mut(foes[0]).set_position((7.4, 10.4));
        b.actor_mut(foes[1]).set_position((7.55, 9.));
        advance(&mut b, 1);
    }
    assert_eq!((b.actors()[foes[0]].flag(Flag::Sleep), b.actors()[foes[1]].flag(Flag::Sleep)), (true, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiia_casts_her_tornado_at_the_farthest_enemy_in_steps() {
    let mut b = field("chess_char_5_09_b", 2, 2);
    let foes = enemies(&b);
    b.actor_mut(foes[0]).set_position((8.01, 9.));
    b.actor_mut(foes[1]).set_position((8.02, 9.));
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let bound = |j: usize| b.actors()[j].flag(Flag::Bind);
    assert_eq!((bound(foes[0]), bound(foes[1])), (true, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_wind_takes_the_most_hated_enemy_it_meets() {
    let mut b = field("chess_char_4_18_b", 2, 2);
    let foes = enemies(&b);
    b.actor_mut(foes[0]).set_position((8., 9.));
    b.actor_mut(foes[1]).set_position((8., 9.2));
    hold(&mut b, foes[1], "test:taunt", json!({"taunt": 1}));
    record(&mut b);
    cast(&mut b);
    while count(&b, |_, d| d.is_skill) == 0 {
        assert!(b.time() < 10.);
        advance(&mut b, 1);
    }
    let first = b.content().get::<Log>().unwrap().0.iter().find(|(_, d)| d.is_skill).unwrap().0;
    assert_eq!(first, foes[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_delivery_strikes_colliders_within_1_8_tiles() {
    let mut b = field("char_1041_angel2", 2, 2);
    let foes = enemies(&b);
    record(&mut b);
    b.hooks_mut().on_skill_open.on(-1000, false, |_, _, _| {});
    cast(&mut b);
    while count(&b, |_, d| d.tags.contains(&"delivery")) == 0 {
        assert!(b.time() < 10.);
        let marker = b.actors().iter().position(|a| a.summon_owner() == Some(0));
        let (x, y) = marker.map_or((8., 9.), |m| b.actors()[m].position());
        b.actor_mut(foes[0]).set_position((x + 1.85, y));
        b.actor_mut(foes[1]).set_position((x, y + 1.95));
        advance(&mut b, 1);
    }
    assert_eq!((tagged(&b, foes[0], "delivery"), tagged(&b, foes[1], "delivery")), (1, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_aid_burns_enemies_whose_position_is_in_its_circle() {
    let mut b = attack_field::scenario(vec![op("chess_char_6_02_b", 0, 6)], "enemy_9013_acstmk", 9, 1);
    let e = enemies(&b)[0];
    cast(&mut b);
    crate::cast_field::open(&mut b);
    record(&mut b);
    let mut burnt = |x: f64| {
        let before = tagged(&b, e, "blazeAid");
        for _ in 0..90 {
            b.actor_mut(e).set_position((x, 9.));
            advance(&mut b, 1);
        }
        tagged(&b, e, "blazeAid") > before
    };
    assert_eq!((burnt(7.4), burnt(7.8)), (true, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_recalled_sentry_strikes_the_colliders_it_passes() {
    let mut b = scenario("char_4087_ines", 2, 2, None, 1, |_| {});
    while b.actors()[0].alive {
        advance(&mut b, 1);
        assert!(b.time() < 5.);
    }
    while enemies(&b).len() < 2 {
        advance(&mut b, 1);
    }
    let foes = enemies(&b);
    record(&mut b);
    b.add_dp(0, 99.);
    while !b.actors()[0].alive || count(&b, |_, d| d.tags.contains(&"sentryRecall")) == 0 {
        assert!(b.time() < 30.);
        b.actor_mut(foes[0]).set_position((7., 10.05));
        b.actor_mut(foes[1]).set_position((7.55, 9.));
        advance(&mut b, 1);
    }
    assert_eq!((tagged(&b, foes[0], "sentryRecall"), tagged(&b, foes[1], "sentryRecall")), (1, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_second_strike_hits_with_the_attack_of_its_own_moment() {
    let mut b = field("chess_char_3_25_b", 0, 1);
    let e = enemy(&b);
    let armour = json!({"defMul": 0., "resMul": 0.});
    hold(&mut b, e, "test:bare", armour);
    record(&mut b);
    cast(&mut b);
    let struck = |b: &Battle| count(b, |to, d| to == e && d.is_skill);
    while struck(&b) == 0 {
        assert!(b.time() < 10.);
        advance(&mut b, 1);
    }
    assert_eq!(struck(&b), 1);
    hold(&mut b, 0, "test:might", json!({"atkMul": 2.}));
    advance(&mut b, 30);
    let hits: Vec<_> = b.content().get::<Log>().unwrap().0.iter().filter(|(_, d)| d.is_skill).map(|(_, d)| d.amount).collect();
    assert_eq!(hits.len(), 2);
    close(hits[1], 2. * hits[0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_only_executor_ammo_recovery() {
    use simcore_engine::engine::{AttackType, DamagePath};
    let mut b = field("char_1032_excu2", 1, 1);
    let j = enemy(&b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    hold(&mut b, 0, "test:dodge", json!({"dodgePhys": 1.}));
    b.spend_skill_ammo(0, 2, None);
    let before = b.actors()[0].skill_rounds();
    for path in [DamagePath::Ranged, DamagePath::NotApplicable, DamagePath::Melee] {
        let mut hit = DamageEvent::classified(
            Some(j), DamageType::Phys, 10., path, AttackType::Normal,
        );
        hit = b.begin_enemy_attack(j, hit.kind).bind(hit);
        for _ in 0..20 {
            b.deal_damage(0, hit.clone());
        }
        assert_eq!(b.actors()[0].skill_rounds() > before, path == DamagePath::Melee, "{path:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_only_viviana_shield_consumption() {
    use simcore_engine::engine::{AttackType, DamagePath};
    let mut b = scenario("chess_char_5_11_a", 2, 1, None, 20, |spec| {
        spec["spawns"][0]["enemyKey"] = json!("enemy_1006_shield");
        spec["enemyOverrides"] = json!({"enemy_1006_shield":{"stats":{"atk":0,"maxHp":1e7}}});
    });
    let j = enemy(&b);
    let layers = |b: &Battle| {
        b.actors()[0].buffs().iter()
            .find(|buff| buff.key == "talent:vvana:shield")
            .and_then(|buff| buff.injury.conditional_shield)
            .map_or(0, |shield| shield.layers)
    };
    for _ in 0..100 {
        if layers(&b) > 0 {
            break;
        }
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1.));
    }
    let before = layers(&b);
    assert!(before > 0);
    for path in [DamagePath::Ranged, DamagePath::NotApplicable, DamagePath::Melee] {
        let hit = DamageEvent::classified(
            Some(j), DamageType::Arts, 10., path, AttackType::Normal,
        );
        b.deal_damage(0, hit);
        assert_eq!(layers(&b), before - u32::from(path == DamagePath::Melee), "{path:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_dream_has_a_clock_per_enemy_before_sleep() {
    use crate::operator_field::{scenario, advance, enemy};
    use simcore_model::combat::Status;
    let mut b = scenario("char_4056_titi", 1, 2, None, 15, |s| {
        s["spawns"][0]["interval"] = serde_json::json!(0.25);
    });
    let a = enemy(&b);
    let z = a+1;
    for j in [a,z] {
        assert!(b.status(0, j, Status::Sleep, 3.));
    }
    #[derive(Default, Debug)]
    struct Dreams(Vec<usize>);
    b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, _, _| {
        if hit.tags.contains(&"titiDream") {
            b.content_mut().get_or_default::<Dreams>().0.push(j);
        }
    });
    advance(&mut b, 8);
    assert_eq!(b.content_mut().get_or_default::<Dreams>().0, vec![a]);
    advance(&mut b, 10);
    assert_eq!(b.content_mut().get_or_default::<Dreams>().0, vec![a, z]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn indigo_new_bind_must_earn_its_first_pulse() {
    use crate::operator_field::{scenario, advance, enemy, cast};
    use simcore_model::combat::Status;
    let mut b = scenario("chess_char_1_08_a", 1, 1, None, 16, |_| {});
    let e = enemy(&b);
    #[derive(Default, Debug)]
    struct Hits(Vec<u32>);
    b.hooks_mut().on_damage_applied.on(0, false, |b, _, hit, _, _| {
        if hit.tags.contains(&"dot") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Hits>().0.push(tick);
        }
    });
    cast(&mut b);
    assert!(b.status(0, e, Status::Bind, 4.));
    advance(&mut b, 17);
    assert!(b.content_mut().get_or_default::<Hits>().0.is_empty());
    advance(&mut b, 23);
    let hits = &b.content_mut().get_or_default::<Hits>().0;
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[1] - hits[0], 15);
}
