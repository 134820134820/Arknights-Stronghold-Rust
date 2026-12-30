use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, StatusEvent};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    credit: Option<usize>,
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
        let hit = Hit {
            credit: d.source.or(d.credit),
            target,
            amount,
            attack: d.is_attack(),
            tags: d.tags.to_vec(),
        };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn hits(b: &Battle) -> Vec<Hit> {
    b.content().get::<Hits>().unwrap().0.clone()
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

/// Units beside the one `scenario` places on (9, 6).
fn join(spec: &mut Value, unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let mut unit = unit;
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn chess(id: &str, row: i32, col: i32) -> Value {
    json!({"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1})
}

fn token(id: &str, owner: i32, row: i32, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":owner,"row":row,"col":col,"dir":"RIGHT","items":[]})
}

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn mods(b: &mut Battle, i: usize, mods: Value) {
    let mut buff = Buff::new("test:mods", mods);
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

const GEAR: &str = "token_10012_rosmon_shield";

fn gears(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].alive && b.actors()[i].key() == GEAR).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmontis_drops_her_gears_on_the_enemies() {
    let mut b = scenario("chess_char_5_15_b", 2, 2, None, 20, |_| {});
    let [near, far] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(near, (8., 9.));
    b.reposition_enemy(far, (8., 10.));
    cast(&mut b);
    advance(&mut b, 2);
    let mut tiles: Vec<_> = gears(&b).iter().map(|&i| b.actors()[i].tile()).collect();
    tiles.sort();
    assert_eq!(tiles, [(9, 8), (10, 8)]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmontis_gears_stay_until_her_skill_ends() {
    let mut b = scenario("chess_char_5_15_b", 2, 2, None, 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1e8);
    });
    cast(&mut b);
    advance(&mut b, 2);
    assert_eq!(gears(&b).len(), 2);
    let mut seconds = 0.;
    while b.actors()[0].active {
        assert_eq!(gears(&b).len(), 2, "after {seconds} s");
        advance(&mut b, 1);
        seconds += b.dt();
    }
    assert!(seconds > 25.5, "{seconds}");
    advance(&mut b, 1);
    assert!(gears(&b).is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmontis_gears_do_not_stun_flyers() {
    let mut b = scenario("chess_char_5_15_b", 2, 2, None, 20, |_| {});
    let [walker, flyer] = foes(&b)[..] else { panic!() };
    flags(&mut b, flyer, json!({"float":true}));
    cast(&mut b);
    advance(&mut b, 2);
    assert!(has(&b, walker, "stun"));
    assert!(!has(&b, flyer, "stun"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmontis_aura_follows_the_casters_on_the_field() {
    const KEY: &str = "rosmon:stable:1";
    let mut b = scenario("chess_char_5_15_b", 0, 1, None, 20, |spec| {
        join(spec, chess("chess_char_1_09_b", 10, 4));
        join(spec, chess("chess_char_1_08_b", 10, 5));
    });
    assert!(has(&b, 0, KEY));
    let holder = (1..3).find(|&i| has(&b, i, KEY)).unwrap();
    let other = 3 - holder;
    b.knock_out(holder);
    advance(&mut b, 5);
    assert!(has(&b, 0, KEY) && !has(&b, other, KEY), "a spent place is not drawn again");
    b.knock_out(other);
    advance(&mut b, 5);
    assert!(!has(&b, 0, KEY), "no caster is left");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn schwarz_first_piercing_arrow_meets_its_own_cut() {
    let arrow = |given: Option<(f64, usize)>| {
        let mut b = scenario("char_340_shwaz", 1, 1, None, 20, |spec| {
            spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(400);
        });
        let j = foes(&b)[0];
        if let Some((cut, _)) = given {
            let mut event = StatusEvent::new(Status::DefDown, 60.);
            event.value = Some(cut);
            event.group = Some("shwaz:defDown");
            b.apply_status(Some(0), j, event);
        }
        cast(&mut b);
        watch(&mut b);
        while given.map_or(!has(&b, j, "shwaz:defDown"), |(_, n)| hits(&b).len() < n) {
            advance(&mut b, 1);
        }
        let cut = 1. - b.actors()[j].defense() / 400.;
        (hits(&b).last().unwrap().amount, cut, hits(&b).len())
    };
    let (first, cut, n) = arrow(None);
    assert!(cut > 0.1, "{cut}");
    close(first, arrow(Some((cut, n))).0);
}

const TYPEWRITER: &str = "token_10026_bgsnow_subbow";

fn snow(skill: usize, def: f64, frames: usize) -> Battle {
    scenario("chess_char_5_23_b", skill, 1, None, frames, |spec| {
        join(spec, token(TYPEWRITER, 1, 9, 5));
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(def);
    })
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typewriter_first_shot_meets_its_own_cut() {
    let mut b = snow(1, 300., 1);
    flags(&mut b, 0, json!({"disarm":true}));
    watch(&mut b);
    advance(&mut b, 300);
    let shots: Vec<_> = hits(&b).into_iter().filter(|h| h.credit == Some(1)).collect();
    assert!(shots.len() > 1, "{shots:?}");
    close(shots[0].amount, shots[1].amount);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typewriter_casts_with_pozyomka() {
    for skill in [0, 2] {
        let mut b = snow(skill, 0., 20);
        advance(&mut b, 30);
        assert!(!b.actors()[1].active);
        cast(&mut b);
        for _ in 0..90 {
            assert_eq!(b.actors()[0].active, b.actors()[1].active, "S{}", skill + 1);
            advance(&mut b, 1);
        }
        assert!(b.actors()[0].active, "S{}", skill + 1);
        if skill == 2 {
            b.end_skill(0);
            advance(&mut b, 1);
            assert!(!b.actors()[1].active);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter_lock_does_not_save_the_hammer() {
    let mut b = scenario("chess_char_1_03_b", 1, 1, None, 20, |spec| {
        spec["players"][0]["units"][0]["items"] = json!(["chess_item_3_08_e_a"]);
    });
    let j = foes(&b)[0];
    let lethal = |b: &mut Battle| b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 1e7));
    cast(&mut b);
    advance(&mut b, 2);
    lethal(&mut b);
    assert!(b.actors()[0].alive && b.actors()[0].active);
    // The Hammer's eight seconds began with that hit.
    advance(&mut b, 30 * 9);
    b.end_skill(0);
    lethal(&mut b);
    assert!(!b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aphris_path_turns_at_any_relay() {
    const RELAY: &str = "token_10070_aphris_pc";
    let reach = |other: bool| {
        let b = scenario("char_4229_aphris", 0, 1, None, 20, |spec| {
            if other {
                let mut second = spec["players"][0]["units"][0].clone();
                second["row"] = json!(12);
                second["col"] = json!(3);
                join(spec, second);
                let mut relay = token(RELAY, 2, 9, 8);
                relay["dir"] = json!("UP");
                join(spec, relay);
            }
        });
        b.range_tiles_of(0).any(|p| p == (10, 8))
    };
    assert!(!reach(false));
    assert!(reach(true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn passenger_module_lengthens_the_storm_sluggish() {
    let mut b = scenario("chess_char_4_24_b", 2, 1, None, 20, |_| {});
    let j = foes(&b)[0];
    flags(&mut b, 0, json!({"disarm":true}));
    cast(&mut b);
    let mut longest: f64 = 0.;
    for _ in 0..200 {
        advance(&mut b, 1);
        let left = b.actors()[j].buffs().iter().find(|f| f.key == "sluggish").map_or(0., |f| f.left);
        longest = longest.max(left);
    }
    assert!((0.74..0.81).contains(&longest), "{longest}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jackie_answers_an_arts_dodge() {
    let mut b = scenario("chess_char_1_12_b", 1, 1, None, 20, |_| {});
    let j = foes(&b)[0];
    cast(&mut b);
    advance(&mut b, 2);
    mods(&mut b, 0, json!({"dodgeArts":1.}));
    watch(&mut b);
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::Arts, 10.));
    assert!(has(&b, 0, "jaksel:evadeAspd"));
    advance(&mut b, 40);
    assert_eq!(hits(&b).iter().filter(|h| h.tags.contains(&"jaksel:counter")).count(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn demetrius_sluggish_shares_the_common_one() {
    let mut b = scenario("chess_char_5_13_b", 1, 1, None, 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(1);
    });
    let j = foes(&b)[0];
    let free = b.actors()[j].movement_speed();
    mods(&mut b, 0, json!({"aspd":300.}));
    cast(&mut b);
    advance(&mut b, 240);
    assert!(b.actors()[0].active);
    close(b.actors()[j].movement_speed() / free, 0.2);
    b.status(0, j, Status::Sluggish, 0.5);
    close(b.actors()[j].movement_speed() / free, 0.2);
    advance(&mut b, 30);
    close(b.actors()[j].movement_speed() / free, 0.2);
    b.end_skill(0);
    advance(&mut b, 3);
    close(b.actors()[j].movement_speed() / free, 1.);
}

fn pepe_scales(random: bool, count: usize, set: impl FnOnce(&mut Battle, &[usize])) -> Vec<(usize, f64)> {
    let mut b = scenario("chess_char_5_06_b", 1, count, None, 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1e8);
    });
    let all = foes(&b);
    set(&mut b, &all);
    if random {
        cast(&mut b);
    }
    watch(&mut b);
    let mut found = vec![];
    for _ in 0..300 {
        advance(&mut b, 1);
        let atk = b.actors()[0].attack();
        let seen = std::mem::take(&mut b.content_mut().get_or_default::<Hits>().0);
        found.extend(
            seen.iter()
                .filter(|h| h.credit == Some(0) && h.attack && !h.tags.contains(&"splash"))
                .map(|h| (all.iter().position(|&j| j == h.target).unwrap(), h.amount / atk)),
        );
    }
    assert!(found.len() > 2, "{found:?}");
    found
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pepe_module_does_not_count_flyers() {
    for (flyer, scale) in [(false, 1.15), (true, 1.)] {
        for (_, dealt) in pepe_scales(false, 3, |b, all| {
            if flyer {
                flags(b, all[2], json!({"float":true}));
            }
        }) {
            close(dealt, scale);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pepe_module_counts_round_the_enemy_drawn() {
    let found = pepe_scales(true, 4, |b, all| {
        for &j in &all[..3] {
            b.reposition_enemy(j, (8., 9.));
        }
        b.reposition_enemy(all[3], (7., 10.));
    });
    assert!(found.iter().any(|f| f.0 == 3) && found.iter().any(|f| f.0 != 3), "{found:?}");
    for (target, scale) in found {
        close(scale, if target == 3 { 1. } else { 1.15 });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zima_module_scales_highlands_by_the_attack_itself() {
    for (count, scale) in [(1, 1.), (3, 1.15)] {
        let mut b = scenario("chess_char_5_02_b", 0, count + 2, None, 20, |_| {});
        let all = foes(&b);
        // Two more stand by the highland strip outside her splash.
        for &j in &all[..count] {
            b.reposition_enemy(j, (7., 9.));
        }
        for &j in &all[count..] {
            b.reposition_enemy(j, (8.4, 9.));
        }
        watch(&mut b);
        let mut dealt = vec![];
        for _ in 0..300 {
            advance(&mut b, 1);
            let atk = b.actors()[0].attack();
            let seen = std::mem::take(&mut b.content_mut().get_or_default::<Hits>().0);
            dealt.extend(seen.iter().filter(|h| h.tags.contains(&"headb2Highland")).map(|h| h.amount / atk));
        }
        assert!(!dealt.is_empty());
        for found in dealt {
            close(found, 0.27 * scale);
        }
    }
}
