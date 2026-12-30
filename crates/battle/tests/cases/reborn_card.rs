// 不屈: a fallen operator may roll a card that zeroes the time and cost of its next deployment. The
// seat's 0.2 s deployment poll brings operators back, one piece per poll, once their tile is free.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DeathReason, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::Status;

const SHARK: &str = "chess_char_1_03_a"; // 幽灵鲨: MELEE, egirShip + indomShip
const JACK: &str = "chess_char_1_12_a"; // 杰克: MELEE, raidShip
const CAST_IRON: &str = "chess_char_2_21_a"; // 铸铁: MELEE, raidShip
const ETHAN: &str = "chess_char_3_18_a"; // 伊桑: MELEE, raidShip
const KAZEMA: &str = "chess_char_3_23_a"; // 风丸: MELEE, dollkeeper

fn operator(uid: u32, id: &str, row: i32, col: i32) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[]})
}

fn battle(
    pack: &Pack,
    units: Value,
    bonds: Value,
    patch: impl FnOnce(&mut Value, &mut Value),
) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = bonds;
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[9,9],"end":[9,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":60,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["effect"]["synergies"]["indomShip"]["buffs"][0]["p"]["base_prob"] = json!(1.);
    data["cells"] = json!(vec![87; 19 * 21]);
    patch(&mut spec, &mut data);
    support::build(&spec, &data).unwrap()
}

fn indomitable() -> Value {
    json!({"indomShip": {"active": true, "tier": 1, "count": 2, "layers": 0}})
}

fn to(b: &mut Battle, tick: u32) {
    assert!(b.tick <= tick);
    while b.tick < tick {
        support::step(b).unwrap();
        assert!(b.result.is_none());
    }
}

// With no lead-in the seat polls deployment on ticks 6, 12, 18 …
const POLL: u32 = 6;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn indomitable_card_returns_through_the_seat_poll_for_free() {
    let pack = support::pack();
    let units = json!([operator(1, SHARK, 10, 5), operator(2, SHARK, 10, 6)]);
    let mut b = battle(pack, units, indomitable(), |_, _| {});
    to(&mut b, 1);
    let dp = b.available_dp(0);
    let home = b.actors()[0].tile();
    b.knock_out(1);
    b.knock_out(0);
    let now = b.time();
    for i in [0, 1] {
        let a = &b.actors()[i];
        assert!(
            !a.alive,
            "no synchronous redeploy inside the death callback"
        );
        assert!(a.has_reborn_card());
        assert_eq!(a.redeployment_at(), now, "respawn_time 0");
        assert_eq!(a.redeployment_cost(), 0., "cost_scale 0");
    }
    to(&mut b, POLL);
    assert!(!b.actors()[0].alive && !b.actors()[1].alive);
    // One ordinary deployment per poll, in board order.
    to(&mut b, POLL + 1);
    assert!(b.actors()[0].alive && !b.actors()[1].alive);
    assert_eq!(b.actors()[0].tile(), home);
    to(&mut b, 2 * POLL + 1);
    assert!(b.actors()[1].alive);
    assert_eq!(b.available_dp(0), dp, "both returns are free");
    for i in [0, 1] {
        let a = &b.actors()[i];
        assert!(!a.has_reborn_card() && a.revived_by_card());
        assert_eq!(a.last_exit_reason(), Some(DeathReason::Killed));
        assert!(
            a.redeployment_cost() > 0.,
            "the card is spent by its deployment"
        );
    }
}

// A second knock-out at the same moment rolls again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn second_knock_out_at_the_same_moment_rolls_again() {
    let pack = support::pack();
    let mut b = battle(
        pack,
        json!([operator(1, SHARK, 10, 5)]),
        indomitable(),
        |_, _| {},
    );
    to(&mut b, 1);
    let now = b.time();
    b.knock_out(0);
    assert!(b.actors()[0].has_reborn_card());
    // Whatever brings it back spends the card.
    assert!(b.redeploy_operator(0, None, None));
    assert!(b.actors()[0].revived_by_card() && !b.actors()[0].has_reborn_card());
    b.knock_out(0);
    assert_eq!(b.time(), now);
    assert!(
        b.actors()[0].has_reborn_card(),
        "the second knock-out at {now} rolled again"
    );
    assert_eq!(b.actors()[0].redeployment_at(), now);
}

// An occupied tile keeps the card (time and cost still zero) until the tile clears.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn occupied_tile_keeps_the_card_until_it_clears() {
    let pack = support::pack();
    let units = json!([operator(1, SHARK, 10, 5), operator(2, SHARK, 10, 7)]);
    let mut b = battle(pack, units, indomitable(), |_, _| {});
    to(&mut b, 1);
    let dp = b.available_dp(0);
    let home = b.actors()[0].tile();
    b.knock_out(0);
    let fell = b.time();
    // Another piece stands on the fallen operator's tile.
    b.actor_mut(1)
        .set_position((f64::from(home.1), f64::from(home.0)));
    to(&mut b, 4 * POLL + 1);
    let a = &b.actors()[0];
    assert!(
        !a.alive && a.has_reborn_card(),
        "the card waits for the tile"
    );
    assert_eq!(a.redeployment_at(), fell);
    b.actor_mut(1).set_position((7., 10.));
    to(&mut b, 5 * POLL + 1);
    assert!(b.actors()[0].alive && b.actors()[0].revived_by_card());
    assert_eq!(b.actors()[0].tile(), home);
    assert_eq!(b.available_dp(0), dp);
}

// 阿戈尔 answers only a fall that has no revive card yet: the opening devour's knock-outs that 不屈
// answered keep all 3 free revives for later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn egir_opening_revives_skip_members_holding_a_card() {
    let pack = support::pack();
    // A row of four facing right: (10,5) devours (10,6), (10,7) and (10,8); (9,5) faces an empty tile.
    let units = json!([
        operator(1, SHARK, 10, 5),
        operator(2, SHARK, 10, 6),
        operator(3, SHARK, 10, 7),
        operator(4, SHARK, 10, 8),
        operator(5, SHARK, 9, 5)
    ]);
    let bonds = json!({
        "indomShip": {"active": true, "tier": 1, "count": 2, "layers": 0},
        "egirShip": {"active": true, "tier": 2, "count": 6, "layers": 0}
    });
    let mut b = battle(pack, units, bonds, |_, data| {
        data["effect"]["synergies"]["egirShip"]["buffs"][0]["p"]["damage_value"] = json!(1e7);
    });
    to(&mut b, 1);
    for i in [1, 2, 3] {
        assert!(!b.actors()[i].alive, "member {i} was devoured");
        assert!(b.actors()[i].has_reborn_card(), "不屈 answered member {i}");
    }
    to(&mut b, 3 * POLL + 1);
    assert!(
        [1, 2, 3]
            .iter()
            .all(|&i| b.actors()[i].alive && b.actors()[i].revived_by_card())
    );
    // All three free revives are left: a later knock-out gets 阿戈尔's card (before 不屈 rolls), and the
    // seat's poll brings the two back one per poll.
    let fell = b.tick;
    for i in [4, 0] {
        b.knock_out(i);
        assert!(
            !b.actors()[i].alive && b.actors()[i].has_reborn_card(),
            "阿戈尔 handed {i} a card"
        );
    }
    to(&mut b, fell + 2 * POLL + 1);
    assert!(
        [4, 0]
            .iter()
            .all(|&i| b.actors()[i].alive && b.actors()[i].revived_by_card())
    );
}

// 阿戈尔's free revives are spent as the cards are handed out (max_free_respawn_cnt 3): of four members
// knocked out together, three hold cards and one gets none.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn egir_free_revives_are_spent_when_the_card_is_handed_out() {
    let pack = support::pack();
    let units = json!([
        operator(1, SHARK, 10, 5),
        operator(2, SHARK, 9, 5),
        operator(3, SHARK, 11, 5),
        operator(4, SHARK, 9, 6)
    ]);
    let bonds = json!({"egirShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    let mut b = battle(pack, units, bonds, |_, data| {
        data["effect"]["synergies"]["egirShip"]["buffs"][0]["p"]["damage_value"] = json!(0);
    });
    to(&mut b, 1);
    for i in 0..4 {
        b.knock_out(i);
    }
    let cards = (0..4).filter(|&i| b.actors()[i].has_reborn_card()).count();
    assert_eq!(cards, 3);
}

fn raid_jump_after_revive(id: &str, skill: usize, sp: bool) -> f64 {
    let bonds = json!({
        "raidShip": {"active": true, "tier": 1, "count": 2, "layers": 0},
        "indomShip": {"active": true, "tier": 1, "count": 2, "layers": 0}
    });
    let mut unit = operator(1, id, 10, 5);
    unit["skillIndex"] = json!(skill);
    let mut b = battle(support::pack(), json!([unit]), bonds, |spec, _| {
        spec["spawns"] = json!([{"time":0,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    });
    to(&mut b, 3);
    let e = (0..b.actors().len())
        .find(|&i| b.actors()[i].is_enemy())
        .unwrap();
    assert!(b.apply_status(None, e, StatusEvent::new(Status::Stun, 60.)));
    b.actor_mut(e).set_position((6., 9.));
    b.knock_out(0);
    assert!(b.actors()[0].has_reborn_card());
    to(&mut b, POLL + 1);
    assert!(b.actors()[0].alive && b.actors()[0].revived_by_card());
    assert_eq!(b.actors()[0].tile(), (10, 5));
    let landed = b.actors()[0].deployed_at();
    if sp {
        let options = SpGainOptions {
            ignore_lock: true,
            silent: true,
        };
        b.gain_skill_points(0, 1000., SpSource::Bond, options);
        assert!(b.actors()[0].charges() > 0);
    }
    while b.actors()[0].last_exit_reason() != Some(DeathReason::Raid) {
        support::step(&mut b).unwrap();
        assert!(b.time() < landed + 20., "{id} never jumped");
    }
    assert_eq!(b.actors()[0].tile(), (9, 6), "on the slime's tile");
    b.time() - landed
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_revived_raid_member_jumps_on_the_clocks_of_a_new_deployment() {
    for (id, skill, sp, at) in [
        (ETHAN, 0, false, 2.),
        (CAST_IRON, 0, true, 2.),
        (JACK, 0, false, 10.),
    ] {
        let after = raid_jump_after_revive(id, skill, sp);
        assert!((after - at).abs() < 0.1, "{id} jumped {after} s after its return, expected {at} s");
    }
}

// When an operator is knocked out, 不屈 at tier 2 gives SP to every operator except the fallen one, even
// if an earlier revive (here a test hook ahead of every revive) has already stood it up again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn indomitable_sp_skips_the_fallen_even_when_already_revived() {
    let pack = support::pack();
    let units = json!([operator(1, SHARK, 10, 5), operator(2, SHARK, 10, 6)]);
    let bonds = json!({"indomShip": {"active": true, "tier": 2, "count": 4, "layers": 0}});
    let mut b = battle(pack, units, bonds, |_, data| {
        data["effect"]["synergies"]["indomShip"]["buffs"][0]["p"]["base_prob"] = json!(0.);
    });
    b.hooks_mut()
        .on_death_context
        .on(50, false, |b, unit, reason, _, _| {
            if unit == 0 && reason == DeathReason::Killed {
                b.redeploy_operator(0, None, Some(0.));
                let sp = b.actors()[0].skill_points();
                b.content_mut().insert(Revived(sp));
            }
        });
    to(&mut b, 1);
    let other = b.actors()[1].skill_points();
    b.knock_out(0);
    assert!(b.actors()[0].alive, "the test revive did not stand it up");
    assert!(
        b.actors()[1].skill_points() > other,
        "no 不屈 SP for the others: {other} -> {}",
        b.actors()[1].skill_points()
    );
    let revived = b.content().get::<Revived>().unwrap().0;
    assert_eq!(
        b.actors()[0].skill_points(),
        revived,
        "the fallen one got the 不屈 SP"
    );
}

#[derive(Debug)]
struct Revived(f64);

const WEEDY: &str = "chess_char_4_05_a"; // 温蒂: MELEE, placeable on ranged tiles

// A melee piece whose trait lets it stand on ranged tiles can be redeployed on either kind, so its
// revive card brings it back onto a ranged-only tile.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_melee_piece_placeable_on_ranged_tiles_returns_to_a_ranged_only_tile() {
    let pack = support::pack();
    let (row, col) = (10, 5);
    let mut b = battle(
        pack,
        json!([operator(1, WEEDY, row, col)]),
        indomitable(),
        |_, data| {
            // 87 without bit 4 (ground standing): a ranged-only tile.
            data["cells"][row as usize * 21 + col as usize] = json!(87 & !4);
        },
    );
    to(&mut b, 1);
    assert!(b.actors()[0].alive);
    let fell = b.tick;
    b.knock_out(0);
    assert!(b.actors()[0].has_reborn_card());
    to(&mut b, fell + 2 * POLL + 1);
    assert!(
        b.actors()[0].alive && b.actors()[0].revived_by_card(),
        "the card never brought 温蒂 back"
    );
    assert_eq!(b.actors()[0].tile(), (row, col));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cocoon_copies_share_one_limit_per_wearer() {
    let plain = "chess_item_4_08_e_a";
    let gold = "chess_item_4_08_e_b";
    for items in [[plain, gold], [gold, plain], [gold, gold], [plain, plain]] {
        let mut units = json!([operator(1, JACK, 10, 5), operator(2, JACK, 10, 6)]);
        units[0]["items"] = json!(items);
        units[1]["items"] = json!([plain]);
        let mut b = battle(support::pack(), units, json!({}), |_, _| {});
        to(&mut b, 1);
        // A second wearer still gets her own charge after the first exhausts hers.
        for (i, limit) in [(0, if items.contains(&gold) { 2 } else { 1 }), (1, 1)] {
            for used in 0..=limit {
                assert!(b.actors()[i].alive);
                b.knock_out(i);
                assert_eq!(
                    b.actors()[i].has_reborn_card(),
                    used < limit,
                    "{items:?} wearer {i} after {used} revives"
                );
                let next = b.tick + POLL;
                to(&mut b, next);
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_retreat_is_answered_like_a_knock_out() {
    let pack = support::pack();
    for (bonds, items) in [
        (indomitable(), json!([])),
        (json!({}), json!(["chess_item_4_08_e_a"])),
    ] {
        for (reason, card) in [
            (DeathReason::Retreat, true),
            (DeathReason::Merchant, true),
            (DeathReason::Raid, false),
        ] {
            let mut unit = operator(1, JACK, 10, 5);
            unit["items"] = items.clone();
            let mut b = battle(pack, json!([unit]), bonds.clone(), |_, _| {});
            to(&mut b, 1);
            let dp = b.available_dp(0);
            b.retreat(0, reason, false, false);
            let a = &b.actors()[0];
            assert_eq!(a.has_reborn_card(), card, "{bonds} {items} {reason:?}");
            if card {
                assert_eq!(a.redeployment_at(), b.time());
                to(&mut b, POLL + 1);
                assert!(b.actors()[0].alive && b.actors()[0].revived_by_card());
                assert_eq!(b.available_dp(0), dp);
            }
        }
        // A permanent retreat takes the piece out of the battle.
        let mut unit = operator(1, JACK, 10, 5);
        unit["items"] = items.clone();
        let mut b = battle(pack, json!([unit]), bonds.clone(), |_, _| {});
        to(&mut b, 1);
        b.retreat(0, DeathReason::Retreat, true, false);
        assert!(!b.actors()[0].has_reborn_card());
    }
}

#[derive(Debug, Default)]
struct BondSp(Vec<(usize, f64, f64)>);

/// A 不屈 tier 2 battle that never rolls a card, recording every bond SP gain as (unit, amount, time).
fn recording_sp(units: Value) -> Battle {
    let bonds = json!({"indomShip": {"active": true, "tier": 2, "count": 4, "layers": 0}});
    let mut b = battle(support::pack(), units, bonds, |_, data| {
        data["effect"]["synergies"]["indomShip"]["buffs"][0]["p"]["base_prob"] = json!(0.);
    });
    b.hooks_mut()
        .on_sp_gain
        .on(0, false, |b, unit, amount, source, _| {
            if source == SpSource::Bond {
                let gain = (unit, *amount, b.time());
                b.content_mut().get_or_default::<BondSp>().0.push(gain);
            }
        });
    to(&mut b, 1);
    b
}

fn taken(b: &mut Battle) -> Vec<(usize, f64, f64)> {
    std::mem::take(&mut b.content_mut().get_or_default::<BondSp>().0)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn indomitable_sp_follows_every_exit() {
    for reason in [
        DeathReason::Retreat,
        DeathReason::Merchant,
        DeathReason::Raid,
    ] {
        let mut b = recording_sp(json!([
            operator(1, SHARK, 10, 5),
            operator(2, SHARK, 10, 6)
        ]));
        b.actor_mut(1).clear_skill_points();
        b.retreat(0, reason, false, false);
        assert!(!b.actors()[0].has_reborn_card());
        let now = b.time();
        assert_eq!(taken(&mut b), [(1, 5., now)], "{reason:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_doll_switch_pays_the_indomitable_sp_and_rolls_nothing() {
    let mut b = recording_sp(json!([
        operator(1, KAZEMA, 10, 5),
        operator(2, SHARK, 10, 6)
    ]));
    let start = b.time();
    assert!(b.enter_doll(0));
    let mut gains = Vec::new();
    while b.time() < start + 40. {
        gains.extend(taken(&mut b));
        b.actor_mut(1).clear_skill_points();
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[0].alive && b.actors()[0].last_exit_reason().is_none());
    assert!(!b.actors()[0].has_reborn_card());
    assert!(
        gains.iter().all(|&(unit, sp, _)| (unit, sp) == (1, 5.)),
        "{gains:?}"
    );
    let at: Vec<_> = gains.iter().map(|gain| gain.2 - start).collect();
    assert_eq!(at.len(), 4, "{at:?}");
    assert!(at[0] == 0. && (at[1] - 1.).abs() < 0.1, "{at:?}");
    assert!((at[3] - at[2] - 1.).abs() < 0.1, "{at:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_egir_member_is_revived_on_every_exit_while_the_count_lasts() {
    let bonds = json!({"egirShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    let mut b = battle(
        support::pack(),
        json!([operator(1, SHARK, 10, 5)]),
        bonds,
        |_, _| {},
    );
    to(&mut b, 1);
    b.retreat(0, DeathReason::Raid, false, false);
    assert!(!b.actors()[0].has_reborn_card());
    assert!(b.redeploy_operator(0, None, None));
    for (used, reason) in [Some(DeathReason::Retreat), None, None, None]
        .into_iter()
        .enumerate()
    {
        assert!(b.actors()[0].alive);
        match reason {
            Some(reason) => b.retreat(0, reason, false, false),
            None => b.knock_out(0),
        }
        assert_eq!(b.actors()[0].has_reborn_card(), used < 3, "exit {used}");
        let next = b.tick + POLL;
        to(&mut b, next);
    }
}

// The opening devour's victims fall in deployment order: column by column, and from the higher row down. With four of
// them, the last one deployed is left without a card.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn egir_opening_revives_go_in_deployment_order() {
    // Four pairs facing right; the second of each pair is devoured.
    let units: Vec<_> = [(9, 2), (10, 2), (9, 5), (10, 5)]
        .into_iter()
        .zip(0..)
        .flat_map(|((row, col), i)| {
            [
                operator(2 * i + 1, SHARK, row, col),
                operator(2 * i + 2, SHARK, row, col + 1),
            ]
        })
        .collect();
    let bonds = json!({"egirShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    let mut b = battle(support::pack(), json!(units), bonds, |_, data| {
        data["effect"]["synergies"]["egirShip"]["buffs"][0]["p"]["damage_value"] = json!(1e7);
    });
    to(&mut b, 1);
    let cards = [1, 3, 5, 7].map(|i| {
        assert!(!b.actors()[i].alive, "member {i} was devoured");
        (b.actors()[i].tile(), b.actors()[i].has_reborn_card())
    });
    assert_eq!(
        cards,
        [
            ((9, 3), true),
            ((10, 3), true),
            ((9, 6), false),
            ((10, 6), true)
        ]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_encouraged_operator_lands_again_at_once_with_both_revives() {
    let bonds = json!({"egirShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    let mut b = battle(
        support::pack(),
        json!([operator(1, SHARK, 10, 5)]),
        bonds,
        |spec, data| {
            spec["players"][0]["commandMarks"] = json!([{"uid": 1, "tag": "test-encourage"}]);
            data["effect"]["effects"]["test-encourage"] = json!([
                {"bbKey": "act3autochess_band12_buff", "p": {"start_dead": 1, "max_respawn_cnt": 2}}
            ]);
        },
    );
    to(&mut b, 1);
    let a = &b.actors()[0];
    assert!(a.alive && a.last_exit_reason() == Some(DeathReason::Raid));
    assert_eq!(a.tile(), (10, 5));
    // Two revives of its own, then the three of 阿戈尔.
    for used in 0..=5 {
        assert!(b.actors()[0].alive);
        b.knock_out(0);
        assert_eq!(
            b.actors()[0].has_reborn_card(),
            used < 5,
            "knock-out {used}"
        );
        let next = b.tick + POLL;
        to(&mut b, next);
    }
}
