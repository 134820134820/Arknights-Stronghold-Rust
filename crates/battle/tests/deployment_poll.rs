mod support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff, DeathReason, SkillActivation, SpGainOptions, SpSource};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountAllocations;
thread_local! { static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) }; }

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.update(|n| n.map(|n| n + 1)));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

const BIRD: &str = "token_10003_cgbird_bird";
const STONE: &str = "token_10064_wang_stone1";
const PROST: &str = "token_10050_monstr_prosts";
const RELAY: &str = "token_10070_aphris_pc";

fn operator(uid: u32, id: &str, row: i32, col: i32) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[]})
}

fn token(uid: u32, owner: u32, id: &str, row: i32, col: i32) -> Value {
    json!({"uid":uid,"ownerUid":owner,"kind":"token","tokenId":id,"row":row,"col":col,"dir":"LEFT","items":[]})
}

fn diy(uid: u32, char_id: &str, col: i32) -> Value {
    let mut unit = operator(uid, "chess_char_5_diy1_a", 10, col);
    unit["diy"] = json!({"charId":char_id,"skillIndex":0});
    unit
}

fn battle(
    pack: &Pack,
    rosters: &[Value],
    lead: f64,
    patch: impl FnOnce(&mut Value, &mut Value),
) -> Battle {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/crate.json")).unwrap();
    let mut spec = fixture["spec"].clone();
    spec["version"] = json!(pack.version());
    let mut players = Vec::new();
    for (i, units) in rosters.iter().enumerate() {
        let mut player = fixture["spec"]["players"][0].clone();
        player["units"] = units.clone();
        player["playerId"] = json!(format!("seat{i}"));
        player["seat"] = json!(i);
        player["side"] = json!("L");
        player["colOffset"] = json!(i * 8);
        players.push(player);
    }
    if players.len() == 2 {
        spec["kind"] = json!("unite");
        spec["fieldId"] = json!("u");
        spec["rect"]["c1"] = json!(20);
    }
    spec["players"] = json!(players);
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":lead,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[9,9],"end":[9,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":60,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    for seat in data["unit"]["units"].as_array_mut().unwrap() {
        for row in seat.as_array_mut().unwrap() {
            let def = &mut row["definition"];
            if def["type"] != "token" {
                def["stats"]["respawnTime"] = json!(0);
            }
        }
    }
    patch(&mut spec, &mut data);
    support::build(&spec, &data).unwrap()
}

fn to(b: &mut Battle, tick: u32) {
    assert!(b.tick <= tick);
    while b.tick < tick {
        support::step(b).unwrap();
        assert!(b.result.is_none());
    }
}

fn prepare_return(b: &mut Battle, unit: usize) {
    b.knock_out(unit);
    b.ready_hand_token(unit);
}

#[derive(Default, Debug)]
struct Deployments(Vec<(u32, usize, f64)>);

/// Every return to the deck, a fall or a retreat, makes the next deployment cost half as much
/// again, up to double.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_pays_more_each_time_it_comes_back() {
    let rosters = [json!([operator(1, "chess_char_1_03_a", 10, 5)])];
    let mut b = battle(support::pack(), &rosters, 0., |spec, _| {
        spec["flags"]["dpMax"] = json!(1000);
        spec["flags"]["dpInit"] = json!(1000);
    });
    to(&mut b, 1);
    let raw = b.actors()[0].raw_deployment_cost();
    for (turn, scale) in [1.5, 2., 2.].into_iter().enumerate() {
        if turn == 1 {
            b.retreat(0, DeathReason::Retreat, false, false);
        } else {
            b.knock_out(0);
        }
        let dp = b.available_dp(0);
        let paid = (raw * scale).floor();
        assert_eq!(b.actors()[0].redeployment_cost(), paid);
        let tick = b.tick;
        to(&mut b, tick + 13);
        assert!(b.actors()[0].is_alive());
        assert_eq!(b.available_dp(0), dp - paid);
    }
    // Short by one point of the raised cost, it waits.
    b.knock_out(0);
    b.add_dp(0, 2. * raw - 1. - b.available_dp(0));
    let tick = b.tick;
    to(&mut b, tick + 60);
    assert!(!b.actors()[0].is_alive());
    b.add_dp(0, 1.);
    to(&mut b, tick + 73);
    assert!(b.actors()[0].is_alive());
}

/// A summon costs the same each time it returns.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_summon_pays_the_same_each_time_it_comes_back() {
    let units = json!([
        operator(1, "chess_char_5_23_a", 10, 5),
        token(2, 1, "token_10026_bgsnow_subbow", 9, 5)
    ]);
    let mut b = battle(support::pack(), &[units], 0., |_, _| {});
    to(&mut b, 1);
    let raw = b.actors()[1].raw_deployment_cost();
    assert!(raw > 0.);
    for _ in 0..3 {
        b.knock_out(1);
        assert_eq!(b.actors()[1].redeployment_cost(), raw);
        b.ready_hand_token(1);
        let dp = b.available_dp(0);
        let tick = b.tick;
        to(&mut b, tick + 13);
        assert!(b.actors()[1].is_alive());
        assert_eq!(b.available_dp(0), dp - raw);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn seat_phase_order_quota_and_skill_visibility() {
    let pack = support::pack();
    for lead in [0., 1.] {
        let rosters = [
            json!([
                token(1, 6, PROST, 9, 3),
                operator(2, "chess_char_1_03_a", 9, 5),
                token(3, 4, BIRD, 9, 4),
                operator(4, "chess_char_4_22_a", 10, 7),
                operator(5, "chess_char_1_03_a", 10, 5),
                operator(6, "chess_char_5_20_a", 10, 6)
            ]),
            json!([
                operator(7, "chess_char_1_03_a", 9, 5),
                operator(8, "chess_char_1_03_a", 10, 5)
            ]),
        ];
        let mut b = battle(pack, &rosters, lead, |_, data| {
            let skill = &mut data["unit"]["units"][0][3]["definition"]["skill"];
            skill["trigger"] = json!({"rule":"OFFICIAL","conditions":["ALWAYS"]});
            skill["initSp"] = skill["spCost"].clone();
        });
        // The two seats' pieces land one after another before the lead begins.
        let phase = (b.lead_in() * 30.).round() as u32;
        to(&mut b, phase.max(1));
        for i in [7, 6, 4, 2, 1, 0] {
            prepare_return(&mut b, i);
        }
        b.hooks_mut().on_deploy.on(0, false, |b, i, _| {
            let event = (b.tick, i, b.available_dp(i));
            b.content_mut()
                .get_or_default::<Deployments>()
                .0
                .push(event);
        });
        b.hooks_mut()
            .on_before_skill_activate
            .on(100, false, |b, i, _, _| {
                if i == 3 && b.tick == (b.lead_in() * 30.).round() as u32 + 6 {
                    assert!(b.actors()[4].alive);
                    assert!(b.available_dp(4) < 100.);
                }
            });
        to(&mut b, phase + 6);
        assert!([0, 1, 2, 4, 6, 7].iter().all(|&i| !b.actors()[i].alive));
        to(&mut b, phase + 7);
        assert!(b.actors()[4].alive && b.actors()[7].alive);
        to(&mut b, phase + 25);
        let log = &b.content().get::<Deployments>().unwrap().0;
        let order: Vec<_> = log.iter().map(|&(tick, i, _)| (tick - phase, i)).collect();
        assert_eq!(order, [(6, 4), (6, 7), (12, 1), (12, 6), (18, 0), (24, 2)]);
    }
    let units = json!([
        operator(1, "chess_char_1_03_a", 9, 14),
        operator(2, "chess_char_1_03_a", 9, 17)
    ]);
    let mut boss = battle(pack, &[units], 0., |spec, _| {
        spec["kind"] = json!("boss");
        spec["boss"] = json!({"poolHp":1000000,"poolMax":1000000});
        spec["rect"]["c1"] = json!(20);
        spec["players"][0]["coords"] = json!("field");
        spec["enemyOverrides"] = Value::Null;
    });
    to(&mut boss, 1);
    boss.knock_out(1);
    boss.knock_out(0);
    to(&mut boss, 7);
    assert!(!boss.actors()[0].alive && boss.actors()[1].alive);
}

#[derive(Default, Debug)]
struct Predefined(Vec<(u32, usize)>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_cast_suppresses_one_ordinary_poll_on_its_own_seat() {
    let pack = support::pack();
    for cast in [false, true] {
        let rosters = [
            json!([
                operator(1, "chess_char_6_19_a", 10, 5),
                token(2, 1, "token_10030_mlyss_wtrman", 9, 5),
                operator(3, "chess_char_1_03_a", 10, 6),
                operator(4, "chess_char_1_03_a", 10, 7)
            ]),
            json!([operator(5, "chess_char_1_03_a", 10, 6)]),
        ];
        let mut b = battle(pack, &rosters, 0., |_, _| {});
        to(&mut b, 1);
        b.gain_skill_points(1, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        if !cast {
            b.hooks_mut()
                .on_before_skill_activate
                .on(999, false, |_, i, _, cancel| {
                    if i == 1 {
                        *cancel = true;
                    }
                });
        }
        b.hooks_mut()
            .on_predefined_deployment_poll
            .on(0, false, |b, seat| {
                let tick = b.tick;
                b.content_mut()
                    .get_or_default::<Predefined>()
                    .0
                    .push((tick, seat));
            });
        to(&mut b, 7);
        assert_eq!(b.actors()[1].skill_casts() > 0, cast);
        if cast {
            b.suppress_auto_deploy_next_poll(1);
            b.suppress_auto_deploy_next_poll(1);
        }
        b.knock_out(3);
        b.knock_out(4);
        to(&mut b, 13);
        assert_eq!(b.actors()[3].alive, !cast);
        assert!(b.actors()[4].alive);
        assert!(
            b.content()
                .get::<Predefined>()
                .unwrap()
                .0
                .contains(&(12, 0))
        );
        to(&mut b, 19);
        assert!(b.actors()[3].alive);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn default_counts_from_the_last_draw_and_shares_only_one_card() {
    let pack = support::pack();
    let birds = json!([
        operator(1, "chess_char_4_22_a", 10, 5),
        token(2, 1, BIRD, 9, 5)
    ]);
    for (death, due) in [(150, 600), (991, 996)] {
        let mut b = battle(pack, std::slice::from_ref(&birds), 0., |_, _| {});
        to(&mut b, death);
        assert!(b.actors()[1].alive);
        b.knock_out(1);
        assert!(!b.actors()[1].alive);
        to(&mut b, due);
        assert!(!b.actors()[1].alive);
        to(&mut b, due + 1);
        assert!(b.actors()[1].alive);
    }
    for id in [STONE, PROST] {
        let host = |uid, col| {
            if id == STONE {
                diy(uid, "char_2027_wang", col)
            } else {
                operator(uid, "chess_char_5_20_a", 10, col)
            }
        };
        let units = json!([
            host(1, 5),
            token(2, 1, id, 9, 5),
            token(3, 1, id, 9, 6),
            host(4, 7),
            token(5, 4, id, 9, 7)
        ]);
        let mut b = battle(pack, &[units], 0., |_, data| {
            for i in [1, 2, 4] {
                data["unit"]["units"][0][i]["definition"]["stats"]["respawnTime"] = json!(20);
            }
        });
        to(&mut b, 1);
        for i in [0, 3] {
            let mut quiet = Buff::new("test:quiet", Value::Null);
            quiet.flags = json!({"noSp":true,"silence":true});
            b.actor_mut(i).put(quiet);
        }
        b.set_device_stock(0, 6., 4.);
        b.set_device_stock(3, 6., 4.);
        b.set_summon_deploy_limit(0, 2);
        for i in [1, 2, 4] {
            b.knock_out(i);
        }
        let initial = b.summon_stock(0);
        let block = b
            .hooks_mut()
            .on_predefined_deployment_poll
            .on(0, false, |b, _| {
                if b.tick == 600 {
                    assert!(b.actors()[2].alive && !b.actors()[1].alive);
                }
            });
        b.set_summon_deployment_condition(1, |b, _, _| b.tick > 600);
        to(&mut b, 607);
        assert!(b.actors()[4].alive && !b.actors()[1].alive);
        assert_eq!(b.summon_stock(0), initial - 1.);
        b.set_summon_deployment_condition(1, |_, _, _| true);
        block.remove();
        to(&mut b, 1200);
        assert!(!b.actors()[1].alive);
        to(&mut b, 1201);
        assert!(
            b.actors()[1].alive,
            "{id}, stock {}, DP {}, position occupant {:?}",
            b.summon_stock(0),
            b.available_dp(0),
            b.ally_occupying_tile((9, 5))
        );
        assert_eq!(b.summon_stock(0), initial - 2.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unique_runs_from_recycle_and_queued_stock_releases_one_at_a_time() {
    let pack = support::pack();
    let units = json!([
        operator(1, "chess_char_5_23_a", 10, 5),
        token(2, 1, "token_10026_bgsnow_subbow", 9, 5),
        diy(3, "char_4229_aphris", 7),
        token(4, 3, RELAY, 9, 7),
        token(5, 3, RELAY, 9, 8)
    ]);
    let mut b = battle(pack, &[units], 0., |_, data| {
        for i in [1, 3, 4] {
            data["unit"]["units"][0][i]["definition"]["stats"]["respawnTime"] = json!(1);
        }
    });
    to(&mut b, 1);
    b.set_device_stock(2, 2., 0.);
    b.queue_summon_stock(2, 2.);
    b.knock_out(3);
    b.knock_out(4);
    to(&mut b, 30);
    assert!(!b.actors()[3].alive && b.actors()[1].alive);
    to(&mut b, 31);
    assert!(b.actors()[3].alive && !b.actors()[4].alive);
    assert_eq!(b.summon_stock(2), 1.);
    to(&mut b, 61);
    assert!(b.actors()[4].alive);
    assert_eq!(b.summon_stock(2), 0.);
    b.knock_out(1);
    b.set_summon_redeploy_period(1, 1.);
    b.pause_summon_cooldown(1, true);
    to(&mut b, 91);
    b.knock_out(1);
    b.adjust_summon_cooldown(1, -0.2);
    assert!(!b.actors()[1].alive);
    b.pause_summon_cooldown(1, false);
    to(&mut b, 120);
    assert!(!b.actors()[1].alive);
    to(&mut b, 121);
    assert!(b.actors()[1].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_host_stock_and_live_count_gate_the_first_eligible_poll() {
    let pack = support::pack();
    let units = json!([
        operator(1, "chess_char_4_22_a", 10, 5),
        token(2, 1, BIRD, 9, 5),
        token(3, 1, BIRD, 9, 6)
    ]);
    let mut b = battle(pack, &[units], 0., |_, data| {
        data["unit"]["units"][0][0]["definition"]["stats"]["respawnTime"] = json!(0.4);
    });
    to(&mut b, 1);
    b.set_summon_deploy_limit(0, 1);
    b.set_device_stock(0, 3., 3.);
    prepare_return(&mut b, 1);
    to(&mut b, 7);
    assert!(!b.actors()[1].alive && b.actors()[2].alive);
    b.retreat(2, DeathReason::Retreat, true, false);
    b.knock_out(0);
    let dp = b.available_dp(0);
    to(&mut b, 19);
    assert!(!b.actors()[0].alive && !b.actors()[1].alive);
    assert_eq!(b.available_dp(0), dp);
    assert_eq!(b.summon_stock(0), 3.);
    to(&mut b, 25);
    assert!(b.actors()[0].alive && !b.actors()[1].alive);
    b.set_device_stock(0, 3., 0.);
    to(&mut b, 37);
    assert!(!b.actors()[1].alive);
    b.recharge_devices(0, 1.);
    to(&mut b, 43);
    assert!(b.actors()[1].alive && !b.actors()[2].alive);
    assert_eq!(b.summon_stock(0), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn failed_deployment_spends_nothing_and_the_next_piece_can_land() {
    let pack = support::pack();
    let units = json!([
        diy(1, "char_2027_wang", 6),
        token(2, 1, STONE, 9, 5),
        operator(3, "chess_char_4_22_a", 10, 7),
        token(4, 3, BIRD, 9, 6),
        operator(5, "chess_char_1_03_a", 10, 8)
    ]);
    for failure in ["dp", "blocked", "walk enemy"] {
        let mut b = battle(pack, std::slice::from_ref(&units), 0., |spec, data| {
            if failure == "walk enemy" {
                spec["spawns"][0]["time"] = json!(0);
            }
            data["unit"]["units"][0][1]["definition"]["stats"]["cost"] = json!(7);
            data["unit"]["units"][0][3]["definition"]["stats"]["cost"] = json!(5);
        });
        to(&mut b, 1);
        for i in [1, 3] {
            prepare_return(&mut b, i);
        }
        b.set_device_stock(0, 3., 2.);
        b.set_device_stock(2, 3., 2.);
        b.add_dp(0, -100.);
        b.add_dp(0, if failure == "dp" { 6. } else { 20. });
        match failure {
            "blocked" => assert!(b.relocate_ally(4, (9, 5))),
            "walk enemy" => {
                let e = b
                    .actors()
                    .iter()
                    .position(|a| a.is_enemy() && a.alive)
                    .unwrap();
                b.reposition_enemy(e, (5., 9.));
            }
            _ => {}
        }
        let dp = b.available_dp(0);
        to(&mut b, 7);
        assert!(!b.actors()[1].alive && b.actors()[3].alive, "{failure}");
        assert_eq!(b.summon_stock(0), 2.);
        assert_eq!(b.summon_stock(2), 1.);
        assert_eq!(b.available_dp(0), dp - 5.);
        if failure == "blocked" {
            assert!(b.relocate_ally(4, (10, 8)));
        }
        if failure == "walk enemy" {
            let e = b
                .actors()
                .iter()
                .position(|a| a.is_enemy() && a.alive)
                .unwrap();
            b.reposition_enemy(e, (6., 9.));
        }
        b.add_dp(0, 7. - b.available_dp(0));
        b.face_direction(1, "RIGHT");
        to(&mut b, 13);
        assert!(b.actors()[1].alive, "{failure}");
        assert_eq!(b.actors()[1].tile(), (9, 5));
        assert_eq!(b.actors()[1].direction(), "LEFT");
        assert_eq!(b.available_dp(0), 0.);
        assert_eq!(b.summon_stock(0), 1.);
    }
    let overlap = json!([
        operator(1, "chess_char_4_22_a", 10, 5),
        token(2, 1, BIRD, 9, 5),
        token(3, 1, BIRD, 9, 6)
    ]);
    let mut b = battle(pack, &[overlap], 0., |_, data| {
        data["unit"]["units"][0][1]["definition"]["allowOverlap"] = json!(true);
    });
    to(&mut b, 1);
    prepare_return(&mut b, 1);
    let mut passable = Buff::new("test:overlap", Value::Null);
    passable.flags = json!({"deployOverlap":true});
    b.actor_mut(2).put(passable);
    assert!(b.relocate_ally(2, (9, 5)));
    let before = b.available_dp(1);
    to(&mut b, 7);
    assert!(b.actors()[1].alive && !b.actors()[2].alive);
    assert_eq!(b.available_dp(1), before - 5.);

    // With an empty first seat, the interval between these two phase hooks
    // contains the second seat's ordinary scan and no active skill.
    let waiting = json!([
        operator(11, "chess_char_4_22_a", 10, 5),
        token(12, 11, BIRD, 9, 5)
    ]);
    let mut b = battle(pack, &[json!([]), waiting], 0., |_, _| {});
    to(&mut b, 7);
    prepare_return(&mut b, 1);
    b.set_device_stock(0, 3., 0.);
    b.hooks_mut()
        .on_predefined_deployment_poll
        .on(0, false, |_, seat| {
            if seat == 0 {
                ALLOCATIONS.set(Some(0));
            } else {
                assert_eq!(ALLOCATIONS.replace(None), Some(0));
            }
        });
    to(&mut b, 127);
    assert!(!b.actors()[1].alive);
}

/// 望 with S3 running on `rounds` rounds and one stone about to land in range. The follower the stone left at the
/// start holds one of the four tiles beside it, unless a foe has set both off.
fn wang_s3(pack: &Pack, rounds: usize, foe: bool) -> Battle {
    let mut host = diy(1, "char_2027_wang", 4);
    host["skillIndex"] = json!(2);
    host["diy"]["skillIndex"] = json!(2);
    let units = json!([host, token(2, 1, STONE, 10, 6)]);
    let mut b = battle(pack, &[units], 0., |spec, data| {
        let skill = &mut data["unit"]["units"][0][0]["definition"]["skill"];
        assert_eq!(skill["bb"]["trigger_time"], 20.);
        skill["bb"]["trigger_time"] = json!(rounds);
        // As many as the hand holds: none is left over for the board.
        skill["bb"]["cnt"] = json!(7);
        if foe {
            spec["spawns"][0]["time"] = json!(1);
            spec["routes"][0]["start"] = json!([9, 7]);
        }
    });
    to(&mut b, 1);
    if foe {
        // In their own column the foe sets off the stone and its follower together.
        until(&mut b, |b| b.actors().iter().any(|a| a.is_enemy() && !a.hidden));
        let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        b.reposition_enemy(j, (6., 9.));
        until(&mut b, |b| !b.actors()[1].alive);
    } else {
        prepare_return(&mut b, 1);
    }
    b.set_summon_deployment_condition(1, |b, _, _| b.actors()[0].active);
    b.set_device_stock(0, 9., 0.);
    b.add_dp(0, 50.);
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    until(&mut b, |b| b.actors()[0].active);
    assert_eq!(b.actors()[0].skill_rounds(), rounds);
    b
}

fn until(b: &mut Battle, done: impl Fn(&Battle) -> bool) {
    while !done(b) {
        let next = b.tick + 1;
        assert!(next < 900);
        to(b, next);
    }
}

/// 望 S3 pays a round for each follower but the free one; the skill ends once the last of them is built.
/// Followers are built one at a time: the free one 2 s after its stone, then 9 frames each.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_s3_ends_when_its_last_follower_is_built() {
    let pack = support::pack();
    for rounds in [1, 2] {
        let mut b = wang_s3(pack, rounds, false);
        until(&mut b, |b| b.actors()[1].alive);
        assert_eq!(b.actors()[0].skill_rounds(), 0);
        let placed = b.tick;
        until(&mut b, |b| !b.actors()[0].active);
        assert_eq!(b.tick - placed, 12 + 9 * rounds as u32);
    }
}

/// Four followers where all four tiles are free, for three rounds.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_s3_stone_brings_a_free_follower_and_three_paid_ones() {
    let mut b = wang_s3(support::pack(), 20, true);
    until(&mut b, |b| b.actors()[0].skill_rounds() < 20);
    assert_eq!(b.actors()[0].skill_rounds(), 17);
}

/// The hand empty and the last follower built, the rounds left come
/// back as stones and the skill ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_s3_ends_without_a_stone_in_hand() {
    let mut b = wang_s3(support::pack(), 5, false);
    b.set_device_stock(0, 9., 1.);
    until(&mut b, |b| b.actors()[1].alive);
    assert_eq!(b.actors()[0].skill_rounds(), 3);
    assert_eq!(b.summon_stock(0), 0.);
    let placed = b.tick;
    until(&mut b, |b| !b.actors()[0].active);
    assert_eq!(b.tick - placed, 12 + 9 * 2);
    assert_eq!(b.summon_stock(0), 3.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_felled_rally_point_waits_for_its_own_recovery() {
    let pack = support::pack();
    for (host, id, seconds) in [
        (operator(1, "chess_char_6_19_a", 10, 5), "token_10030_mlyss_wtrman", 25),
        (operator(1, "chess_char_3_14_a", 10, 5), "token_10028_vigil_wolf", 25),
        (operator(1, "chess_char_5_21_a", 10, 5), "token_10066_closur_ourbase", 15),
    ] {
        let units = json!([host, token(2, 1, id, 9, 5)]);
        let mut b = battle(pack, &[units], 0., |_, _| {});
        to(&mut b, 450);
        assert!(b.actors()[1].alive, "{id}");
        b.retreat(1, DeathReason::Killed, false, false);
        assert!(!b.actors()[1].alive, "{id}");
        let dp = b.available_dp(0);
        to(&mut b, 450 + seconds * 30 - 1);
        assert!(!b.actors()[1].alive, "{id}");
        to(&mut b, 450 + seconds * 30 + 10);
        assert!(b.actors()[1].alive, "{id}");
        assert!(b.available_dp(0) >= dp, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seaborn_cools_down_from_its_withdrawal() {
    let pack = support::pack();
    let units = json!([
        operator(1, "chess_char_6_03_a", 10, 5),
        token(2, 1, "token_10017_skadi2_dedant", 9, 5)
    ]);
    let mut b = battle(pack, &[units], 0., |_, _| {});
    to(&mut b, 700);
    assert!(b.actors()[1].alive);
    to(&mut b, 1600);
    assert!(!b.actors()[1].alive);
    let dp = b.available_dp(0);
    to(&mut b, 1670);
    assert!(b.actors()[1].alive);
    assert!(b.available_dp(0) < dp);
}
