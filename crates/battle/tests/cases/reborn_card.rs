// 不屈: a fallen operator may roll a card that zeroes the time and cost of its next deployment. The
// seat's 0.2 s deployment poll brings operators back, one piece per poll, once their tile is free.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DeathReason, StatusEvent};
use simcore_model::combat::Status;

const SHARK: &str = "chess_char_1_03_a"; // 幽灵鲨: MELEE, egirShip + indomShip
const JACK: &str = "chess_char_1_12_a"; // 杰克: MELEE, raidShip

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

// The template has no once-per-frame guard: a second knock-out at the same moment rolls again.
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

// 阿戈尔's free revives are spent as the cards are handed out (max_free_respawn_cnt 3), not when the pieces stand up
// again: of four members knocked out together, three hold cards and one gets none.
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

// 突袭: a revive through the card counts as a revive (the timer was zeroed, not running), so the member jumps.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn raid_member_back_through_the_card_jumps() {
    let pack = support::pack();
    let bonds = json!({
        "raidShip": {"active": true, "tier": 1, "count": 2, "layers": 0},
        "indomShip": {"active": true, "tier": 1, "count": 2, "layers": 0}
    });
    let mut b = battle(pack, json!([operator(1, JACK, 10, 5)]), bonds, |spec, _| {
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
    let deadline = b.tick + 30;
    while b.tick < deadline && b.actors()[0].last_exit_reason() != Some(DeathReason::Raid) {
        support::step(&mut b).unwrap();
    }
    assert_eq!(
        b.actors()[0].last_exit_reason(),
        Some(DeathReason::Raid),
        "jumped"
    );
    assert_eq!(b.actors()[0].tile(), (9, 6), "on the slime's tile");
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

const WEEDY: &str = "chess_char_4_05_a"; // 温蒂: MELEE, trait "可以放置于远程位"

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
fn cocoon_limits_are_shared_per_wearer_not_per_item() {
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
