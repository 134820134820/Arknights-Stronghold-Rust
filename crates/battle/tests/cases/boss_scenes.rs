//! Every leader's skills played out on the solo leader levels: the real spawns, routes and ground, at the leader
//! fight's 0.05 s frame. Times are measured from the leader's (or the caster's) entry.
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use simcore_model::combat::DamageType;

const PAWN: &str = "chess_char_1_10_a";

#[derive(Clone, Debug)]
struct Hit {
    t: f64,
    from: Option<usize>,
    to: usize,
    amount: f64,
    skill: bool,
}
#[derive(Debug, Default)]
struct Log(Vec<Hit>);

/// The leader and its parts of `wave`, against pawns at `units` that hardly die and deal nothing.
fn scene(wave: &str, units: &[(i32, i32)]) -> Battle {
    scene_from(wave, units, 267030)
}

fn scene_from(wave: &str, units: &[(i32, i32)], seed: u64) -> Battle {
    grouped_scene(wave, units, seed, "mode_single_20", 1)
}

fn grouped_scene(wave: &str, units: &[(i32, i32)], seed: u64, mode: &str, first_group: usize) -> Battle {
    let pack = support::pack();
    let template = &support::season().raw()["waves"][wave];
    let hidden = template["kind"] == "hidden";
    let spawns: Vec<Value> = template["spawns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["tag"] == "boss" || s["tag"] == "part")
        .map(|s| json!({"enemyKey":s["key"],"tag":s["tag"],"routeIndex":s["routeIndex"],"time":s["time"],"count":1}))
        .collect();
    let pieces: Vec<_> = units
        .iter()
        .enumerate()
        .map(|(i, (row, col))| json!({"uid":i + 1,"kind":"chess","chessId":PAWN,"row":row,"col":col,"dir":"RIGHT","items":[]}))
        .collect();
    let spec = json!({
        "version":"act3autochess@V3_1_1","stageId":"act3autochess_m01","seed":seed,"modeId":mode,
        "kind":if hidden {"hidden"} else {"boss"},"round":if hidden {15} else {14},
        "rect":{"r0":0,"r1":5,"c0":0,"c1":20},"boss":{"poolMax":9960000,"poolHp":9960000,"firstGroup":first_group},
        "waveId":wave,"bossId":template["bossId"],
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":pieces}],
        "spawns":spawns,"routes":template["routes"]
    });
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    for i in 0..units.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat":1e7,"atkMul":0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        let hit = Hit { t: b.time(), from: d.source, to: j, amount: d.amount, skill: d.is_skill };
        b.content_mut().get_or_default::<Log>().0.push(hit);
    });
    b
}

fn step(b: &mut Battle) {
    support::step(b).unwrap();
}

fn run_to(b: &mut Battle, t: f64) {
    while b.time() < t - 1e-6 {
        step(b);
    }
}

fn wait_for(b: &mut Battle, limit: f64, ready: impl Fn(&Battle) -> bool) -> f64 {
    while !ready(b) {
        assert!(b.time() < limit, "nothing by {limit} s");
        step(b);
    }
    b.time()
}

fn find(b: &Battle, key: &str) -> Option<usize> {
    b.actors().iter().rposition(|a| a.is_alive() && a.key() == key)
}

fn enter(b: &mut Battle, key: &str) -> usize {
    wait_for(b, 10., |b| find(b, key).is_some());
    find(b, key).unwrap()
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|v| v.key == key)
}

/// The hits of `from` on the pawns.
fn hits(b: &Battle, from: usize) -> Vec<Hit> {
    let log = b.content().get::<Log>();
    log.into_iter().flat_map(|l| &l.0).filter(|h| h.from == Some(from) && !b.actors()[h.to].is_enemy()).cloned().collect()
}

#[track_caller]
fn near(got: f64, want: f64, slack: f64) {
    assert!((got - want).abs() <= slack + 1e-6, "{got}, not {want}");
}

// equip: 25 SP, taken at the next attack turn (33 s; a turn is 8.2 s and a frame), the shot 0.9 s in, 0.12 s later its
// blow and a piece left in the cross around the target. store: the next turn (8.25 s on), 1.633 s in the piece goes,
// the sword striking from where it lay.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_strikes_leaves_a_piece_and_wakes_it_on_its_next_turn() {
    const PIECES: [&str; 3] = ["enemy_10028_vtswd", "enemy_10029_vtshld", "enemy_10030_vtwand"];
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7)]);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    let born = b.time();
    let piece = |b: &Battle| PIECES.iter().find_map(|key| find(b, key));
    let came = wait_for(&mut b, 40., |b| piece(b).is_some()) - born;
    near(came, 33. + 1.02, 0.06);
    let sword = piece(&b).unwrap();
    assert_eq!(b.actors()[sword].key(), PIECES[0]);
    let (r, c) = b.actors()[sword].tile();
    assert!((r - 3).abs() + (c - 8).abs() <= 1, "{r} {c}");
    let atk = b.actors()[lion].attack();
    let strikes = |b: &Battle| hits(b, lion).into_iter().filter(|h| h.skill).collect::<Vec<_>>();
    // Only the cross around (3, 8) is struck.
    assert_eq!(strikes(&b).iter().map(|h| (h.to, h.amount)).collect::<Vec<_>>(), [(0, atk * 2.), (1, atk * 2.)]);
    let gone = wait_for(&mut b, 60., |b| !b.actors()[sword].is_alive()) - born;
    near(gone, 33. + 8.25 + 49. / 30., 0.11);
    let t = b.time();
    run_to(&mut b, t + 1.);
    let last = strikes(&b).pop().unwrap();
    assert_eq!((strikes(&b).len(), last.to, last.amount), (3, 0, atk * 2.));
    // One tile at speed 6.
    near(last.t - t, 1. / 6., 0.1);
    // The cast stood in for a basic attack: the next comes an interval after it began.
    let basic = hits(&b, lion).into_iter().filter(|h| !h.skill).count();
    run_to(&mut b, born + 51.);
    assert_eq!(hits(&b, lion).into_iter().filter(|h| !h.skill).count(), basic + 1);
    // The next piece is the shield; the first one covers the front.
    wait_for(&mut b, 90., |b| has(b, lion, "boss:vest"));
}

// A wand turns into the Golden Echo where it lay: 8000 HP, 425 Arts every 3.8 s at the most hated operator within two
// steps. Its clip (1.633 s, the shot at 0.6) stretches over the whole interval, and the shot flies 10 tiles a second.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_turns_a_wand_into_a_golden_echo() {
    const ECHO: &str = "trap_185_vtlntw";
    let mut b = scene_from("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7)], 5);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    wait_for(&mut b, 200., |b| find(b, "enemy_10030_vtwand").is_some());
    let wand = find(&b, "enemy_10030_vtwand").unwrap();
    let tile = b.actors()[wand].tile();
    let woke = wait_for(&mut b, 220., |b| find(b, ECHO).is_some());
    let echo = find(&b, ECHO).unwrap();
    assert!(!b.actors()[wand].is_alive());
    assert_eq!((b.actors()[echo].tile(), b.actors()[echo].hp(), b.actors()[echo].attack()), (tile, 8000., 425.));
    run_to(&mut b, woke + 12.);
    let shots = hits(&b, echo);
    let steps = |to: usize| {
        let (r, c) = b.actors()[to].tile();
        (r - tile.0).abs() + (c - tile.1).abs()
    };
    assert!(shots.len() == 3 && shots.iter().all(|h| h.amount == 425. && !h.skill && steps(h.to) <= 2), "{shots:?}");
    near(shots[0].t - woke, 0.6 * 3.8 / 1.633333 + f64::from(steps(shots[0].to)) / 10., 0.2);
    assert!(shots.windows(2).all(|w| (w[1].t - w[0].t - 3.8).abs() < 0.06), "{shots:?}");
    assert!(b.actors()[lion].is_alive());
}

// lasso: caught 1 s in, ten bites a second apart, no kick while the rope holds, and the next kick after it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_holds_the_lasso_and_kicks_again_once_it_ends() {
    let mut b = scene("act3autochess_h07_07_s", &[(3, 8), (3, 7), (2, 7), (4, 8)]);
    let deer = enter(&mut b, "enemy_9033_acdeer");
    let caught = wait_for(&mut b, 60., |b| has(b, 0, "stun"));
    let atk = b.actors()[deer].attack();
    let freed = wait_for(&mut b, 80., |b| !has(b, 0, "stun"));
    near(freed - caught, 10., 0.06);
    run_to(&mut b, freed + 3.);
    let held: Vec<_> = hits(&b, deer).into_iter().filter(|h| h.t > caught - 0.9 && h.t < freed).collect();
    assert_eq!(held.len(), 10, "{held:?}");
    assert!(held.iter().all(|h| h.to == 0 && (h.amount - atk * 0.2).abs() < 1e-6), "{held:?}");
    assert!(held.windows(2).all(|w| (w[1].t - w[0].t - 1.).abs() < 0.06));
    let next = hits(&b, deer).into_iter().find(|h| h.t >= freed).unwrap();
    assert!((0.667..2.5).contains(&(next.t - freed)) && next.amount == atk, "{next:?}");
}

// S1 replaces an attack and rushes over solid ground to 0.4 tiles of its mark. S2: the leader stands channelling 5 s
// while its springs run to its tile, round every pit, striking whoever they pass.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_gun_charges_and_calls_its_springs_over_solid_ground() {
    let mut b = scene("act3autochess_h08_02_s", &[(3, 8), (2, 6), (2, 3)]);
    let gun = enter(&mut b, "enemy_9017_achunt_2");
    let born = b.time();
    let springs = ["enemy_9018_actrpa", "enemy_9019_actrpb", "enemy_9020_actrpc"].map(|key| find(&b, key).unwrap());
    let on_ground = |b: &Battle, i: usize| {
        let (x, y) = b.actors()[i].position();
        b.ground_at(x, y)
    };
    let began = wait_for(&mut b, 20., |b| has(b, gun, "boss:charge"));
    assert!(began - born >= 10. - 1e-6);
    while has(&b, gun, "boss:charge") {
        step(&mut b);
        assert!(on_ground(&b, gun));
    }
    let (x, y) = b.actors()[gun].position();
    assert!((x - 8.).hypot(y - 3.) <= 0.45, "{x} {y}");
    let rushed: Vec<_> = hits(&b, gun).into_iter().filter(|h| h.skill && h.t >= began - 1e-6).collect();
    assert_eq!((rushed.len(), rushed[0].to), (1, 0), "{rushed:?}");

    let called = wait_for(&mut b, 40., |b| has(b, springs[0], "boss:dash"));
    assert!(called - born >= 20. - 1e-6);
    let at = b.actors()[gun].position();
    let dashing = springs.map(|i| b.actors()[i].movement_speed());
    while has(&b, springs[0], "boss:dash") {
        step(&mut b);
        for i in springs {
            assert!(on_ground(&b, i), "{:?}", b.actors()[i].position());
        }
    }
    near(b.time() - called, 5., 0.06);
    // Nine times the spring's own speed.
    for (i, fast) in springs.into_iter().zip(dashing) {
        near(fast, 9. * b.actors()[i].movement_speed(), 1e-6);
    }
    assert_eq!(b.actors()[gun].position(), at);
    let atk = b.actors()[gun].attack();
    assert!(!hits(&b, gun).iter().any(|h| h.t > called && !h.skill && h.amount >= atk), "attacked while channelling");
    for i in springs {
        let (px, py) = b.actors()[i].position();
        assert!((px - at.0.round()).abs().max((py - at.1.round()).abs()) <= 0.45, "{px} {py}");
        let struck = hits(&b, i).into_iter().filter(|h| h.skill && h.t >= called - 0.06 && h.to == 0);
        assert!(struck.count() >= 1, "{i}");
    }
}

// The charge strikes on contact: once however long the contact lasts, and again when the unit comes back into it. The
// springs' dash does the same.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charge_strikes_again_whoever_it_touches_again() {
    let mut b = scene("act3autochess_h08_02_s", &[(3, 8), (2, 6), (2, 3)]);
    let gun = enter(&mut b, "enemy_9017_achunt_2");
    let springs = ["enemy_9018_actrpa", "enemy_9019_actrpb", "enemy_9020_actrpc"].map(|key| find(&b, key).unwrap());
    let mut passes = |runner: usize, buff: &str| {
        wait_for(&mut b, 60., |b| has(b, runner, buff));
        let began = b.time();
        let mut stay = |at: (f64, f64)| {
            for _ in 0..4 {
                b.actor_mut(runner).set_position(at);
                step(&mut b);
                assert!(has(&b, runner, buff));
            }
            hits(&b, runner).into_iter().filter(|h| h.skill && h.t >= began && h.to == 2).count()
        };
        [(5., 2.), (3., 2.), (5., 2.), (3., 2.)].map(&mut stay)
    };
    assert_eq!(passes(gun, "boss:charge"), [0, 1, 1, 2]);
    for spring in springs {
        assert_eq!(passes(spring, "boss:dash"), [0, 1, 1, 2]);
    }
}

// Only the charge cannot be blocked. Where it ends an operator holds the leader, and the blocked attack takes that one
// before the highest DEF, which the free attack picks again once nobody holds it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_is_held_after_its_charge_and_shoots_its_blocker_first() {
    let mut b = scene("act3autochess_h07_02_s", &[(3, 8), (3, 7)]);
    let gun = enter(&mut b, "enemy_9017_achunt");
    let armor = |b: &mut Battle, i: usize, def: f64| {
        let mut buff = Buff::new("test:armor", json!({"defFlat":def}));
        buff.persist = true;
        b.actor_mut(i).put(buff);
    };
    armor(&mut b, 0, 1000.);
    wait_for(&mut b, 40., |b| has(b, gun, "boss:charge"));
    while has(&b, gun, "boss:charge") {
        assert_eq!(b.actors()[gun].blocker(), None);
        step(&mut b);
    }
    let held = b.time();
    run_to(&mut b, held + 0.2);
    assert_eq!(b.actors()[gun].blocker(), Some(0));
    armor(&mut b, 1, 5000.);
    run_to(&mut b, held + 12.);
    let shots = |b: &Battle, from: f64| hits(b, gun).into_iter().filter(|h| !h.skill && h.t > from).map(|h| h.to).collect::<Vec<_>>();
    let on_blocker = shots(&b, held);
    assert!(on_blocker.len() >= 3 && on_blocker.iter().all(|&to| to == 0), "{on_blocker:?}");
    let mut free = Buff::new("test:free", Value::Null);
    free.flags = json!({"unblockable":true});
    free.persist = true;
    b.actor_mut(gun).put(free);
    let freed = b.time();
    run_to(&mut b, freed + 10.);
    let after = shots(&b, freed + 1.5);
    assert!(!after.is_empty() && after.iter().all(|&to| to == 1), "{after:?}");
}

// The free and the blocked attack each have a cooldown of their own: a unit that blocks the gun just after a free shot
// is shot at once. The end of its charge readies both.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_shoots_its_blocker_at_once_after_a_free_shot() {
    let mut b = scene("act3autochess_h07_02_s", &[(3, 8)]);
    let gun = enter(&mut b, "enemy_9017_achunt");
    let mut open = Buff::new("test:open", Value::Null);
    open.flags = json!({"noBlock":true});
    open.persist = true;
    b.actor_mut(0).put(open);
    let shots = |b: &Battle| hits(b, gun).into_iter().filter(|h| !h.skill && h.amount >= 700.).map(|h| h.t).collect::<Vec<_>>();
    wait_for(&mut b, 10., |b| !shots(b).is_empty());
    let first = shots(&b)[0];
    run_to(&mut b, first + 1.5);
    b.actor_mut(gun).set_position((8.5, 3.));
    b.actor_mut(0).remove("test:open");
    let blocked = wait_for(&mut b, 5., |b| b.actors()[gun].blocker() == Some(0));
    let next = wait_for(&mut b, 20., |b| shots(b).len() == 2);
    assert!(next - blocked < 1.5, "{blocked} {next}");
    let charge = wait_for(&mut b, 40., |b| has(b, gun, "boss:charge"));
    let over = wait_for(&mut b, charge + 20., |b| !has(b, gun, "boss:charge"));
    let count = shots(&b).len();
    let next = wait_for(&mut b, over + 10., |b| shots(b).len() > count);
    assert!(next - over < 1.5, "{over} {next}");
}

// The sword leaves its place 41/30 s into Skill 1 for the far corner, waits 22/30 s, dives at 0.25 tiles a second to its
// mark's tile, bursts there, and a new one comes back to the leader's side. The shell goes off on the most crowded tile.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_helm_sends_its_sword_across_and_its_shell_to_the_mark() {
    const SWORD: &str = "enemy_9014_acstma";
    let mut b = scene("act3autochess_h08_01_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let sword = enter(&mut b, SWORD);
    assert_eq!(b.actors()[sword].position(), (12., 3.));
    let shell = wait_for(&mut b, 40., |b| find(b, "enemy_9016_acstmr").is_some());
    let bomb = find(&b, "enemy_9016_acstmr").unwrap();
    assert!((20. ..25.).contains(&shell), "{shell}");
    let left = wait_for(&mut b, 40., |b| has(b, sword, "boss:sortie"));
    assert_eq!(b.actors()[sword].position(), (16., 5.));
    run_to(&mut b, left + 0.65);
    assert_eq!(b.actors()[sword].position(), (16., 5.));
    run_to(&mut b, left + 22. / 30. + 4.);
    let (x, y) = b.actors()[sword].position();
    near((x - 16.).hypot(y - 5.), 1., 0.05);
    // It reaches its mark and stuns whoever stands round it.
    wait_for(&mut b, 45., |b| !b.actors()[bomb].is_alive());
    near((b.actors()[bomb].x - 8.).hypot(b.actors()[bomb].y - 3.), 0., 0.3);
    assert!(has(&b, 0, "stun") && has(&b, 1, "stun") && !has(&b, 2, "stun"));
    let burst = wait_for(&mut b, 70., |b| !b.actors()[sword].is_alive());
    near(burst - left, 22. / 30. + 68f64.sqrt() / 0.25, 0.3);
    assert!(has(&b, 0, "boss:bladeDiveDot"));
    let new = wait_for(&mut b, burst + 1., |b| find(b, SWORD).is_some());
    assert!(new - burst < 0.2);
    assert_eq!(b.actors()[find(&b, SWORD).unwrap()].position(), (12., 3.));
}

const SUMMON: &str = "test:summon";
/// 黑键's 残响, a trap-or-item summon.
const ITEM: &str = "token_10024_ebnhlz_rcube";

/// A summon on `tile` as light in attack as the pawns, and the latest to come.
fn summon(b: &mut Battle, id: &str, tile: (i32, i32)) -> usize {
    use simcore_engine::engine::SummonPlacement;
    let data = crate::resolve(&crate::base_spec());
    let mut token = simcore_units::from_data(&data["unit"]["units"][0][0], "full").unwrap();
    token.id = id.into();
    token.profession = "TOKEN".into();
    let at = SummonPlacement::Mobile { x: tile.1.into(), y: tile.0.into() };
    let j = b.spawn_token(std::rc::Rc::new(token), json!(id), Some(0), tile, at).unwrap();
    let mut tank = Buff::new("test:tank", json!({"hpFlat":1e7,"atkMul":0}));
    tank.persist = true;
    b.actor_mut(j).put(tank);
    j
}

// The sword's mark is whoever has the least attack, a summon included but no trap or item. Its burst hurts at once
// and each second after: ten times over its 10 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_helm_sword_dives_on_a_summon_and_burns_from_the_first_moment() {
    const SWORD: &str = "enemy_9014_acstma";
    let mut b = scene("act3autochess_h08_01_s", &[(3, 8), (2, 7)]);
    let sword = enter(&mut b, SWORD);
    let token = summon(&mut b, SUMMON, (4, 11));
    let item = summon(&mut b, ITEM, (1, 7));
    wait_for(&mut b, 40., |b| has(b, sword, "boss:sortie"));
    let burst = wait_for(&mut b, 80., |b| !b.actors()[sword].is_alive());
    assert!(has(&b, token, "boss:bladeDiveDot"));
    assert!(!has(&b, 0, "boss:bladeDiveDot") && !has(&b, item, "boss:bladeDiveDot"));
    let helm = find(&b, "enemy_9013_acstmk_2").unwrap();
    run_to(&mut b, burst + 12.);
    let burns: Vec<_> = hits(&b, helm).into_iter().filter(|h| h.to == token && h.t > burst - 0.01 && h.amount == 200.).collect();
    assert_eq!(burns.len(), 10, "{burns:?}");
    near(burns[0].t - burst, 0.05, 0.05);
    near(burns[9].t - burst, 9.05, 0.05);
}

// The shell's clip stretches under a slowdown, and its mark is whoever has the most attack as it leaves the gun.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_shell_slows_with_the_leader_and_picks_its_mark_as_it_leaves() {
    const SHELL: &str = "enemy_9016_acstmr";
    let field = || {
        let mut b = scene("act3autochess_h08_01_s", &[(3, 8), (2, 7)]);
        let helm = enter(&mut b, "enemy_9013_acstmk_2");
        (b, helm)
    };
    let mark = |b: &Battle| b.actors()[find(b, SHELL).unwrap()].spawn_input()["route"]["end"].clone();
    let (mut b, _) = field();
    let begun = wait_for(&mut b, 40., |b| find(b, SHELL).is_some()) - 37. / 30.;
    let first = mark(&b);

    let (mut b, _) = field();
    run_to(&mut b, begun + 0.6);
    let other = if first == json!([3, 8]) { 1 } else { 0 };
    let mut strong = Buff::new("test:strong", json!({"hpFlat":1e7,"atkFlat":100}));
    strong.persist = true;
    b.actor_mut(other).remove("test:tank");
    b.actor_mut(other).put(strong);
    wait_for(&mut b, 40., |b| find(b, SHELL).is_some());
    let (r, c) = b.actors()[other].tile();
    assert_eq!(mark(&b), json!([r, c]));

    let (mut b, helm) = field();
    run_to(&mut b, begun - 0.1);
    b.apply_strongest(helm, "slowdown", 30., 0.4, json!({"movePct":-0.4}), None);
    near(wait_for(&mut b, 40., |b| find(b, SHELL).is_some()) - begun, 37. / 30. / 0.6, 0.16);
}

// At half its life the ordinary mech plays its call (2.5 s, longer when slowed) before its plates come, whatever holds
// it meanwhile; an attack of its own within that time brings them at once. The change of form readies its attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_plates_come_after_a_cast_or_with_its_next_attack() {
    let field = || {
        let mut b = scene("act3autochess_h07_08_s", &[(3, 8), (3, 7), (2, 7)]);
        let mech = enter(&mut b, "enemy_9029_acfnc");
        let first = wait_for(&mut b, 20., |b| b.actors()[mech].attack_count() == 1);
        (b, mech, first)
    };
    // The time from half its life to the plates.
    let plates = |b: &mut Battle, mech: usize| {
        let half = b.time();
        while b.actors()[mech].hp_ratio() > 0.49 {
            b.apply_skipped_loss(mech, 250_000., None, &[]);
        }
        wait_for(b, half + 8., |b| find(b, "enemy_9027_acfnca").is_some()) - half
    };
    let (mut b, mech, first) = field();
    run_to(&mut b, first + 1.);
    stun(&mut b, mech);
    let took = plates(&mut b, mech);
    assert!((2.5..=3.05).contains(&took), "{took}");
    assert_eq!((b.actors()[mech].attack_count(), b.actors()[mech].enemy_mode()), (1, 1));
    assert!(wait_for(&mut b, 40., |b| b.actors()[mech].attack_count() == 2) < first + 8.);

    let (mut b, mech, first) = field();
    run_to(&mut b, first + 1.);
    b.apply_strongest(mech, "slowdown", 30., 0.4, json!({"movePct":-0.4}), None);
    let took = plates(&mut b, mech);
    assert!((2.5 / 0.6..=2.5 / 0.6 + 0.55).contains(&took), "{took}");

    let (mut b, mech, first) = field();
    run_to(&mut b, first + 8.5);
    let took = plates(&mut b, mech);
    near(took, 1.5, 0.11);
    assert_eq!(b.actors()[mech].attack_count(), 2);
}

// The hidden mech opens with its squad (parts out at 2 s), launches both plates at the next turn, and they fly at
// 0.5 tiles a second. With nobody further on they come down, slam 1.1 s later and bind from 3 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_mech_plates_fly_slowly_land_past_the_last_operator_and_bind() {
    const PLATE: &str = "enemy_9027_acfnca";
    let mut b = scene("act3autochess_h08_04_s", &[(3, 8), (3, 7), (2, 5), (4, 3)]);
    let mech = enter(&mut b, "enemy_9029_acfnc_2");
    let born = b.time();
    let gears = |b: &Battle| b.actors().iter().filter(|a| a.is_alive() && a.key() == "enemy_9028_acfncb").count();
    near(wait_for(&mut b, 5., |b| gears(b) > 0) - born, 2., 0.06);
    let plates: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].key() == PLATE).collect();
    let [left, right] = plates[..] else { panic!("{plates:?}") };
    assert_eq!((b.actors()[left].x, b.actors()[right].x), (8., 12.));
    // Squad 3.467, the attack interval of 10, the event at 0.833 and the plate's own 0.833.
    let off = wait_for(&mut b, 30., |b| b.actors()[left].x < 8.);
    near(off - born, 3.467 + 10. + 2. * 25. / 30., 0.15);
    run_to(&mut b, off + 4.);
    near(8. - b.actors()[left].x, 2., 0.06);
    near(b.actors()[right].x - 12., 2., 0.06);
    let down = wait_for(&mut b, 40., |b| has(b, left, "reg:flyhold"));
    near(b.actors()[left].x, 3., 0.05);
    assert!(hits(&b, left).is_empty());
    run_to(&mut b, down + 1.2);
    let slam = hits(&b, left);
    assert_eq!(slam.iter().map(|h| h.to).collect::<Vec<_>>(), [3]);
    near(slam[0].t - down, 1.1, 0.1);
    assert!(!has(&b, 0, "reg:bound") && has(&b, left, "reg:hold"));
    run_to(&mut b, down + 3.1);
    // Everyone between the two is bound, the plates are open to damage, and the leader never moved.
    assert!(has(&b, 0, "reg:bound") && has(&b, 1, "reg:bound") && !has(&b, left, "reg:hold"));
    assert_eq!(b.actors()[mech].position(), (10., 3.));
    // A target-free unit is bound like the rest; a trap or item is not.
    let hidden = summon(&mut b, SUMMON, (3, 6));
    let mut hide = Buff::new("test:hide", Value::Null);
    hide.persist = true;
    hide.flags = json!({"untargetable":true});
    b.actor_mut(hidden).put(hide);
    let item = summon(&mut b, ITEM, (3, 5));
    run_to(&mut b, down + 3.5);
    assert!(has(&b, hidden, "reg:bound") && !has(&b, item, "reg:bound"));
}

// A plate comes down once it has passed enough operators. The summons it passes do not count.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_plates_count_only_the_operators_they_pass() {
    let landing = |summons: &[(i32, i32)]| {
        let mut b = scene("act3autochess_h08_04_s", &[(3, 8), (3, 7), (2, 5), (4, 3)]);
        enter(&mut b, "enemy_9029_acfnc_2");
        for &tile in summons {
            summon(&mut b, SUMMON, tile);
        }
        let left = (0..b.actors().len()).find(|&j| b.actors()[j].key() == "enemy_9027_acfnca").unwrap();
        wait_for(&mut b, 70., |b| has(b, left, "reg:flyhold"));
        b.actors()[left].x
    };
    near(landing(&[(2, 7), (4, 7), (2, 6), (3, 6), (4, 6), (3, 5), (4, 5)]), landing(&[]), 1e-9);
}

// Three beats 0.25 s apart every 15.05 s from the pipe, the string every 25 s, both on the tile of the most hated.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_pipe_and_string_keep_their_own_beats() {
    let mut b = scene("act3autochess_h08_03_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let pipe = enter(&mut b, "enemy_9021_acduml_2");
    let born = b.time();
    run_to(&mut b, born + 34.);
    let string = find(&b, "enemy_9022_acdumm").unwrap();
    let beats: Vec<_> = hits(&b, pipe).into_iter().filter(|h| h.to == 0).map(|h| h.t - born).collect();
    assert_eq!(beats.len(), 9, "{beats:?}");
    for (n, beat) in beats.iter().enumerate() {
        near(beat - beats[0], (n / 3) as f64 * 15.05 + (n % 3) as f64 * 0.25, 0.06);
    }
    let plucks: Vec<_> = hits(&b, string).into_iter().filter(|h| h.to == 0).map(|h| h.t).collect();
    assert_eq!(plucks.len(), 2, "{plucks:?}");
    near(plucks[1] - plucks[0], 25., 0.06);
}

// Its shot goes round all four every 2.5 s; the nets bind each in place; the rain falls on the player's side alone,
// summons included but no trap or item.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_spider_nets_everyone_and_rains_on_the_players_side_only() {
    let mut b = scene("act3autochess_h08_05_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let spider = enter(&mut b, "enemy_9035_acspider_2");
    let born = b.time();
    let webs = |b: &Battle| b.actors().iter().filter(|a| a.is_alive() && a.key() == "enemy_9036_acweb").count();
    let netted = wait_for(&mut b, 30., |b| webs(b) == 3) - born;
    assert!((15. ..18.).contains(&netted), "{netted}");
    let shots = hits(&b, spider).into_iter().filter(|h| h.amount == 500. && h.t - born < 2.4).map(|h| h.to).collect::<Vec<_>>();
    assert_eq!(shots, [0, 1, 3, 2]);
    let units = [summon(&mut b, SUMMON, (3, 6)), summon(&mut b, ITEM, (3, 7))];
    let mut wet = [false; 2];
    let mut soaked = [false; 2];
    while b.time() < born + 60. {
        step(&mut b);
        for a in b.actors().iter().filter(|a| a.is_alive() && a.buffs().iter().any(|v| v.key == "reg:acid")) {
            wet[usize::from(a.is_enemy())] = true;
        }
        for (soaked, &j) in soaked.iter_mut().zip(&units) {
            *soaked |= has(&b, j, "reg:acid");
        }
    }
    assert_eq!(wet, [true, false]);
    assert_eq!(soaked, [true, false]);
}

// Shocks on a turn, the shield up while it walks and the storm at half its shield's time; the ground under it is solid.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_eel_walks_its_patrol_and_keeps_shocking() {
    let mut b = scene("act3autochess_h08_06_s", &[(3, 8), (2, 7), (2, 5), (4, 6), (2, 3)]);
    let eel = enter(&mut b, "enemy_9037_aceel_2");
    let born = b.time();
    let mut shields = 0;
    let mut up = false;
    while b.time() < born + 65. {
        step(&mut b);
        let now = has(&b, eel, "reg:shield");
        shields += i32::from(now && !up);
        up = now;
        let (x, y) = b.actors()[eel].position();
        assert!(b.ground_at(x, y), "{x} {y}");
    }
    assert_eq!(shields, 3);
    let shocks: Vec<_> = hits(&b, eel).into_iter().filter(|h| h.skill).collect();
    assert!(shocks.iter().any(|h| h.to == 4) && shocks.iter().any(|h| h.to == 2), "{shocks:?}");
    assert!(has(&b, 4, "neuralBurst"));
}

// Every 30 s the storm falls on the tile of a unit with the most operators on it and beside it, summons not counted, and
// strikes everyone two tiles along its row and column 0.15 s later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_eel_storm_falls_on_the_thickest_stand() {
    // Three in a row and a fourth a gap away. From the row's end all four are within two tiles, and with the summons
    // beside it that end would be the thickest too; the middle has the most operators.
    let mut b = scene("act3autochess_h08_06_s", &[(5, 4), (5, 5), (5, 6), (5, 8), (2, 3)]);
    let beside = summon(&mut b, SUMMON, (5, 7));
    summon(&mut b, SUMMON, (4, 6));
    let eel = enter(&mut b, "enemy_9037_aceel_2");
    let born = b.time();
    run_to(&mut b, born + 29.);
    let before = hits(&b, eel).len();
    run_to(&mut b, born + 30.5);
    let storm: Vec<_> = hits(&b, eel).split_off(before).into_iter().filter(|h| h.skill).collect();
    assert_eq!(storm.iter().map(|h| h.to).collect::<Vec<_>>(), [0, 1, 2, beside]);
    near(storm[0].t - born, 30.1, 0.06);
}

// The beast stomps every 2.5 s on whoever is near its patrol and cannot be led off solid ground.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_stomps_along_its_patrol() {
    let mut b = scene("act3autochess_h07_11_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let beast = enter(&mut b, "enemy_2124_dyjsfg");
    let mut trodden = [false; 4];
    while b.time() < 80. {
        step(&mut b);
        let (x, y) = b.actors()[beast].position();
        assert!(b.ground_at(x, y), "{x} {y}");
    }
    let stomps = hits(&b, beast);
    for h in &stomps {
        trodden[h.to] = true;
        let beat = (h.t - stomps[0].t) / 2.5;
        near(beat, beat.round(), 0.03);
    }
    assert_eq!(trodden, [true; 4]);
}

// As it falls, everyone on the field is struck for twice its attack, 0.75 s later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_goes_out_with_a_late_blow() {
    let mut b = scene("act3autochess_h07_11_s", &[(3, 8), (2, 7), (2, 3)]);
    let beast = enter(&mut b, "enemy_2124_dyjsfg");
    run_to(&mut b, 1.);
    let atk = b.actors()[beast].attack();
    b.kill_wave_actor(beast, None);
    let t = b.time();
    while b.time() < t + 1.2 && b.result.is_none() {
        step(&mut b);
    }
    let blows = hits(&b, beast);
    assert_eq!(blows.iter().map(|h| (h.to, h.amount)).collect::<Vec<_>>(), [0, 1, 2].map(|i| (i, atk * 2.)));
    near(blows[0].t - t, 0.75, 0.06);
}

// The echo's skill comes once it has taken 12 blows; the check runs once a second.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn echo_plays_within_a_second_of_its_twelfth_blow() {
    use simcore_engine::engine::DamageEvent;
    use simcore_model::combat::DamageType;
    const ECHO: &str = "enemy_9023_acdums";
    let mut b = scene("act3autochess_h08_03_s", &[(5, 8), (2, 3)]);
    wait_for(&mut b, 50., |b| find(b, ECHO).is_some());
    let echo = find(&b, ECHO).unwrap();
    wait_for(&mut b, 60., |b| (b.actors()[echo].x - 8.).hypot(b.actors()[echo].y - 5.) < 0.7);
    let blow = |b: &mut Battle| b.deal_damage(echo, DamageEvent::new(Some(1), DamageType::True, 1.));
    let mut tank = Buff::new("test:tank", json!({"hpFlat":1e6}));
    tank.flags = json!({"noMove":true});
    tank.persist = true;
    b.actor_mut(echo).put(tank);
    let played = |b: &Battle| {
        let atk = b.actors()[echo].attack();
        hits(b, echo).into_iter().filter(|h| h.skill && h.amount >= atk - 1e-6).count()
    };
    for _ in 0..8 {
        blow(&mut b);
    }
    assert_eq!(played(&b), 0);
    for _ in 0..4 {
        blow(&mut b);
    }
    let t = b.time();
    run_to(&mut b, t + 1.05);
    assert_eq!(played(&b), 1, "{:?}", hits(&b, echo));
}

// Every change at a share of the leader's life comes within a second of it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leaders_change_as_their_life_falls_past_the_mark() {
    for (wave, key, ratio, sign) in [
        ("act3autochess_h07_06_s", "enemy_9032_aclionk", 0.5, "boss:advance"),
        ("act3autochess_h07_07_s", "enemy_9033_acdeer", 0.5, "boss:madness"),
        ("act3autochess_h08_03_s", "enemy_9021_acduml_2", 0.5, "boss:pipeEvade"),
        ("act3autochess_h08_05_s", "enemy_9035_acspider_2", 0.75, "reg:evade"),
        ("act3autochess_h08_01_s", "enemy_9013_acstmk_2", 0.2, "boss:helmGuard"),
        ("act3autochess_h07_11_s", "enemy_2124_dyjsfg", 0.5, "reg:overload"),
    ] {
        let mut b = scene(wave, &[(3, 8), (3, 7), (2, 7), (4, 8)]);
        let boss = enter(&mut b, key);
        // One blow past 300000 is void against a shared pool.
        let lower = |b: &mut Battle, to: f64| {
            while b.actors()[boss].hp_ratio() > to + 1e-9 {
                let left = b.actors()[boss].hp() - b.actors()[boss].max_hp() * to;
                b.apply_skipped_loss(boss, left.min(250_000.), None, &[]);
            }
        };
        lower(&mut b, ratio + 0.01);
        run_to(&mut b, 5.);
        assert!(!has(&b, boss, sign), "{key} early");
        lower(&mut b, ratio - 0.01);
        let t = b.time();
        run_to(&mut b, t + 1.05);
        assert!(has(&b, boss, sign), "{key}");
        if key == "enemy_9033_acdeer" {
            // Mad, it kicks down two columns and lassos two.
            run_to(&mut b, 8.);
            assert_eq!(hits(&b, boss).iter().filter(|h| h.t > 6.).map(|h| h.to).collect::<Vec<_>>(), [3, 0, 1, 2]);
            wait_for(&mut b, 60., |b| has(b, 0, "stun") && has(b, 3, "stun"));
        }
    }
}

// Advancing is a change of form: the lion's next attack comes at once.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_strikes_at_once_as_it_advances() {
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7)]);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    let basic = |b: &Battle| hits(b, lion).iter().filter(|h| !h.skill).count();
    wait_for(&mut b, 20., |b| basic(b) == 1);
    let t = b.time();
    run_to(&mut b, t + 1.);
    while b.actors()[lion].hp_ratio() > 0.49 {
        b.apply_skipped_loss(lion, 250_000., None, &[]);
    }
    let t = b.time();
    // The shot leaves 1.27 s into the clip, then flies.
    near(wait_for(&mut b, 20., |b| basic(b) == 2) - t, 1.5, 0.11);
}

// The shield cuts physical and arts damage from its side by 80%, and true damage not at all; its 5000 absorb any kind.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_shield_cuts_physical_and_arts_but_not_true_damage() {
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7)]);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    let hit = |kind| DamageEvent::new(Some(0), kind, 1500.);
    let open = [DamageType::Phys, DamageType::Arts, DamageType::True].map(|kind| (kind, b.deal_damage(lion, hit(kind))));
    // The first shield covers the front, where its target stands.
    wait_for(&mut b, 90., |b| has(b, lion, "boss:vest"));
    let left = |b: &Battle| b.actors()[lion].buffs().iter().find(|v| v.key == "boss:vest").unwrap().absorption();
    for ((kind, bare), share) in open.into_iter().zip([0.2, 0.2, 1.]) {
        let before = left(&b);
        b.deal_damage(lion, hit(kind));
        near(before - left(&b), bare * share, 0.01);
    }
}

/// The lion that has just begun to throw, and whether the blow has come.
fn throwing_lion() -> (Battle, usize, impl Fn(&Battle) -> bool) {
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7)]);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    let born = b.time();
    run_to(&mut b, born + 32.8);
    (b, lion, move |b: &Battle| hits(b, lion).iter().any(|h| h.skill))
}

fn stun(b: &mut Battle, i: usize) {
    let mut buff = Buff::new("test:stun", Value::Null);
    buff.flags = json!({"stun":true});
    buff.left = 0.2;
    b.actor_mut(i).put(buff);
}

// A stun before the shot leaves stops the throw, and the SP comes back from there: 25 s and the next attack turn. One
// after it stops nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_throw_is_lost_to_a_stun_only_before_its_shot_leaves() {
    let (mut b, lion, struck) = throwing_lion();
    let begun = b.time() + 0.2;
    run_to(&mut b, begun + 1.);
    assert!(!struck(&b));
    stun(&mut b, lion);
    run_to(&mut b, begun + 1.1);
    assert!(struck(&b));

    let (mut b, lion, struck) = throwing_lion();
    run_to(&mut b, begun + 0.7);
    stun(&mut b, lion);
    run_to(&mut b, begun + 0.7 + 25.);
    assert!(!struck(&b));
    // Its attack turns go on every 8.25 s from the throw it lost.
    near(wait_for(&mut b, begun + 60., struck) - begun, 4. * 8.25 + 1.02, 0.11);
}

// Slowed to 0.6 the throw's clip plays 1 / 0.6 as long; the shot, once out, does not slow.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_throw_stretches_under_a_slowdown() {
    let (mut b, lion, struck) = throwing_lion();
    let begun = b.time() + 0.2;
    b.apply_strongest(lion, "slowdown", 30., 0.4, json!({"movePct":-0.4}), None);
    near(wait_for(&mut b, begun + 5., struck) - begun, 0.9 / 0.6 + 0.05 + 0.12, 0.06);
}

/// Quintus alone with two pawns, and the time her first tentacle comes and she has just begun to call it.
fn calling_quintus() -> (Battle, usize, f64) {
    let field = || {
        // The first tentacle comes on (5, 9).
        let mut b = scene("act3autochess_h07_04_s", &[(4, 9), (2, 7)]);
        let quintus = enter(&mut b, "enemy_1521_dslily");
        (b, quintus)
    };
    let tentacle = |b: &Battle, boss| hits(b, boss).iter().any(|h| h.amount == 150.);
    let (mut b, quintus) = field();
    let first = wait_for(&mut b, 200., |b| tentacle(b, quintus));
    // It strikes 14 s after it comes, which is 20 / 30 s into the call.
    let begun = first - 14. - 20. / 30.;
    let (mut b, quintus) = field();
    run_to(&mut b, begun + 0.3);
    (b, quintus, begun)
}

// The tentacle comes at its clip's event: growing up before then loses it, growing up after does not.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_growing_up_before_the_tentacle_comes_loses_it() {
    let struck = |wait: f64| {
        let (mut b, quintus, begun) = calling_quintus();
        run_to(&mut b, begun + wait);
        while b.actors()[quintus].hp_ratio() > 0.6 {
            b.apply_skipped_loss(quintus, 250_000., None, &[]);
        }
        b.deal_damage(quintus, DamageEvent::new(None, DamageType::True, 1.));
        assert_eq!(b.actors()[quintus].enemy_mode(), 1);
        run_to(&mut b, begun + 15.1);
        hits(&b, quintus).iter().any(|h| h.amount == 150.)
    };
    assert_eq!((struck(0.4), struck(0.9)), (false, true));
}

/// While a pair of seats is left, every co-op leader field, a lone seat's included, holds both leaders. Otherwise it
/// holds one.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_first_leader_group_decides_whether_a_lone_seat_faces_both_leaders() {
    for (level, key) in [
        ("h07_02", "enemy_9017_achunt"),
        ("h07_10", "enemy_9037_aceel"),
        ("h07_11", "enemy_2124_dyjsfg"),
        ("h08_02", "enemy_9017_achunt_2"),
        ("h08_06", "enemy_9037_aceel_2"),
    ] {
        for (mode, suffix, first_group, leaders) in
            [("mode_multi_hard", "", 2, 2), ("mode_multi_hard", "", 1, 1), ("mode_single_20", "_s", 1, 1)]
        {
            let wave = format!("act3autochess_{level}{suffix}");
            let mut b = grouped_scene(&wave, &[(3, 8)], 267030, mode, first_group);
            enter(&mut b, key);
            let t = b.time();
            run_to(&mut b, t + 3.);
            let ends: std::collections::BTreeSet<_> = b
                .actors()
                .iter()
                .filter(|a| a.is_alive() && a.key() == key)
                .map(|a| a.spawn_input()["route"]["end"].to_string())
                .collect();
            assert_eq!(ends.len(), leaders, "{level} {mode} {first_group} {ends:?}");
        }
    }
}
