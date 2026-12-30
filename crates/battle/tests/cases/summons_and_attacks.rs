use crate::attack_field;
use crate::operator_field::{advance, cast, scenario};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dsfull_can_summon_on_a_non_walkable_tile() {
    let mut b = attack_field::scenario(vec![], "enemy_1437_dsfull", 9, 1);
    let parent = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let [r0, r1, c0, c1] = b.battlefield().rect;
    let (r, c) = (r0..=r1)
        .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
        .find(|&p| !b.battlefield().passable(p))
        .unwrap();
    b.reposition_enemy(parent, (f64::from(c) + 0.1, f64::from(r) + 0.1));
    b.lose_hp(parent, 1e9, None, &[]);
    let child = b
        .actors()
        .iter()
        .find(|a| a.is_enemy() && a.is_alive())
        .unwrap();
    assert_eq!(child.position(), (f64::from(c), f64::from(r)));
}

#[derive(Debug)]
struct Bursts {
    tag: &'static str,
    hits: Vec<(usize, f64)>,
}

fn watch(b: &mut simcore_engine::engine::Battle, tag: &'static str) {
    b.content_mut().insert(Bursts {
        tag,
        hits: Vec::new(),
    });
    b.hooks_mut()
        .on_damage_applied
        .on(0, false, |b, j, d, _, _| {
            if d.tags.contains(&b.content().get::<Bursts>().unwrap().tag) {
                let now = b.time();
                b.content_mut()
                    .get_mut::<Bursts>()
                    .unwrap()
                    .hits
                    .push((j, now));
            }
        });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kazemaru_paper_doll_hits_after_point_two_seconds() {
    let mut b = scenario("chess_char_3_23_b", 1, 1, None, 20, |_| {});
    watch(&mut b, "talent");
    let start = b.time();
    cast(&mut b);
    let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let doll = b
        .actors()
        .iter()
        .find(|a| a.alive && a.key() == "token_10022_kazema_shadow")
        .unwrap();
    let point = doll.position();
    assert!(b.content().get::<Bursts>().unwrap().hits.is_empty());
    b.reposition_enemy(j, (13., 7.));
    advance(&mut b, 6);
    assert!(b.content().get::<Bursts>().unwrap().hits.is_empty());
    b.reposition_enemy(j, point);
    advance(&mut b, 1);
    let hits = &b.content().get::<Bursts>().unwrap().hits;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].0, j);
    crate::operator_field::close(hits[0].1 - start, 0.2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cathy_overclocks_a_partners_shield_in_unite() {
    use serde_json::json;
    use simcore_engine::engine::{Battle};
    use simcore_model::combat::DamageType;

    let mut b = scenario("chess_char_3_21_b", 1, 1, None, 30, |spec| {
        spec["kind"] = json!("unite");
        spec["flags"]["layerGainsEnabled"] = json!(false);
        spec["rect"]["c1"] = json!(18);
        let mut partner = spec["players"][0].clone();
        partner["seat"] = json!(1);
        partner["playerId"] = json!("ai_1");
        partner["colOffset"] = json!(8);
        partner["units"][0]["skillIndex"] = json!(0);
        partner["units"].as_array_mut().unwrap().push(json!({
            "kind":"token", "uid":2, "tokenId":"token_10041_cathy_catsld",
            "ownerUid":1, "row":9, "col":5, "dir":"RIGHT", "items":[]
        }));
        spec["players"].as_array_mut().unwrap().push(partner);
    });
    assert_eq!(b.actors()[2].summon_owner(), Some(1));
    assert_ne!(b.actors()[0].field_seat(), b.actors()[2].field_seat());
    let shield = |b: &Battle| {
        b.actors()[1]
            .buffs()
            .iter()
            .find(|v| v.key == "cathy:shield")
            .map_or(0., |v| v.absorption())
    };
    let e = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    assert!(shield(&b) > 0.);
    b.deal_damage(1, crate::support::ordinary_damage(Some(e), DamageType::True, 400.));
    let hurt = shield(&b);
    cast(&mut b);
    advance(&mut b, 35);
    assert!(b.actors()[0].active);
    assert!(shield(&b) > hurt);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kazemaru_stand_in_bursts_before_the_module_attack_bonus() {
    use crate::operator_field::close;
    let mut b = scenario(
        "chess_char_3_23_b",
        0,
        1,
        Some("uniequip_002_kazema"),
        20,
        |_| {},
    );
    let atk = b.actors()[0].attack();
    let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let hp = b.actors()[j].hp();
    assert!(b.enter_doll(0));
    advance(&mut b, 5);
    close(b.actors()[j].hp(), hp);
    advance(&mut b, 25);
    close((hp - b.actors()[j].hp()) / atk, 2.75);
    close(b.actors()[0].attack() / atk, 1.15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_dying_during_sleep_does_not_deal_wake_damage() {
    use simcore_engine::engine::StatusEvent;
    use simcore_model::combat::Status;
    let mut b = scenario("char_4056_titi", 2, 1, None, 20, |_| {});
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (2., 12.));
    b.apply_status(None, j, StatusEvent::new(Status::Sleep, 100.));
    cast(&mut b);
    advance(&mut b, 45);
    assert!(b.actors()[0].active);
    let hp = b.actors()[j].hp();
    b.lose_hp(0, 1e9, None, &[]);
    assert!(!b.actors()[0].is_alive());
    advance(&mut b, 2);
    assert_eq!(b.actors()[j].hp(), hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn santalla_starts_on_the_positive_row_side_when_facing_right() {
    use serde_json::{Value, json};
    use simcore_engine::engine::Buff;

    let mut b = scenario("chess_char_4_27_b", 1, 12, None, 65, |spec| {
        // Keep both flanks inside the field, away from the boundary clamp.
        spec["rect"]["r0"] = json!(6);
    });
    let foes: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| a.is_enemy().then_some(j))
        .collect();
    assert_eq!(foes.len(), 12);
    for (k, &j) in foes.iter().enumerate() {
        let mut fixed = Buff::new("test:fixed", Value::Null);
        fixed.flags = json!({"unblockable":true,"noMove":true});
        b.actor_mut(j).put(fixed);
        // Allow for the body radius. A hit one row off centre can reach
        // a slime two rows away, so put the two probes just beyond that.
        let y = [6.75, 9., 11.25][k / 4];
        b.reposition_enemy(j, (6. + (k % 4) as f64, y));
    }
    watch(&mut b, "iceSpike");
    cast(&mut b);
    for _ in 0..120 {
        advance(&mut b, 1);
        let hits = &b.content().get::<Bursts>().unwrap().hits;
        if !hits.is_empty() {
            assert!(hits.iter().any(|(j, _)| foes[8..].contains(j)), "{hits:?}");
            assert!(!hits.iter().any(|(j, _)| foes[..4].contains(j)), "{hits:?}");
            return;
        }
    }
    panic!("no ice spike");
}
