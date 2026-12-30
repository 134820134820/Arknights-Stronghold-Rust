//! Every leader's skills played out on the solo leader levels: the real spawns, routes and ground, at the leader
//! fight's 0.05 s frame. Times are measured from the leader's (or the caster's) entry.
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{DamagePath, Battle, Buff, Flag};
use simcore_model::combat::DamageType;

const PAWN: &str = "chess_char_1_10_a";

#[derive(Clone, Debug)]
struct Hit {
    t: f64,
    from: Option<usize>,
    credit: Option<usize>,
    to: usize,
    amount: f64,
    skill: bool,
    path: DamagePath,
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
        let hit = Hit { t: b.time(), from: d.source, credit: d.credit, to: j, amount: d.amount, skill: d.is_skill, path: d.path };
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

fn no_source(b: &Battle) -> Vec<Hit> {
    b.content().get::<Log>().map_or_else(Vec::new, |log| log.0.iter().filter(|h| h.from.is_none()).cloned().collect())
}

#[track_caller]
fn near(got: f64, want: f64, slack: f64) {
    assert!((got - want).abs() <= slack + 1e-6, "expected {want}, got {got}");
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
    let (atk, blade) = (b.actors()[lion].attack(), b.actors()[sword].attack());
    let strikes = |b: &Battle| hits(b, lion).into_iter().filter(|h| h.skill).collect::<Vec<_>>();
    // Only the cross around (3, 8) is struck.
    assert_eq!(strikes(&b).iter().map(|h| (h.to, h.amount)).collect::<Vec<_>>(), [(0, atk * 2.), (1, atk * 2.)]);
    let gone = wait_for(&mut b, 60., |b| !b.actors()[sword].is_alive()) - born;
    near(gone, 33. + 8.25 + 49. / 30., 0.11);
    let t = b.time();
    run_to(&mut b, t + 1.);
    let strikes = |b: &Battle| b.content().get::<Log>().unwrap().0.iter()
        .filter(|h| h.credit == Some(sword) && h.skill).cloned().collect::<Vec<_>>();
    let last = strikes(&b).pop().unwrap();
    assert_eq!((strikes(&b).len(), last.to, last.amount), (1, 0, blade * 2.));
    assert_eq!(last.from, None);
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
    assert_eq!(held.len(), 11, "{held:?}");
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
    for i in 0..4 {
        let mut unhealed = Buff::new("test:unhealed", json!({"healingTakenMul":0.}));
        unhealed.persist = true;
        b.actor_mut(i).put(unhealed);
    }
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
    let keys = |i: usize| b.actors()[i].buffs().iter().map(|v| v.key.to_string()).collect::<Vec<_>>();
    assert!(has(&b, 0, "stun") && has(&b, 1, "stun") && !has(&b, 2, "stun"), "{:?} {:?}", keys(0), keys(1));
    let burst = wait_for(&mut b, 70., |b| !b.actors()[sword].is_alive());
    near(burst - left, 22. / 30. + 68f64.sqrt() / 0.25, 0.3);
    assert!(has(&b, 0, "boss:bladeDiveDot:enemy_9014_acstma"));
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
    let burn = "boss:bladeDiveDot:enemy_9014_acstma";
    assert!(has(&b, token, burn));
    assert!(!has(&b, 0, burn) && !has(&b, item, burn));
    run_to(&mut b, burst + 12.);
    let burns: Vec<_> = no_source(&b).into_iter().filter(|h| h.to == token && h.t > burst - 0.01 && h.amount == 200.).collect();
    assert_eq!(burns.len(), 10, "{burns:?}");
    near(burns[0].t - burst, 0.05, 0.05);
    near(burns[9].t - burst, 9.05, 0.05);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_helm_calls_drones_of_full_health() {
    const DRONE: &str = "enemy_1005_yokai";
    let mut b = scene("act3autochess_h08_01_s", &[(3, 8), (2, 7)]);
    let helm = enter(&mut b, "enemy_9013_acstmk_2");
    wait_for(&mut b, 60., |b| find(b, DRONE).is_some());
    let drone = find(&b, DRONE).unwrap();
    let scale = b.boss_summon_mods_for(helm, 1.)["hpMul"].as_f64().unwrap_or(1.);
    near(b.actors()[drone].max_hp(), 800. * scale, 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_squad_lands_only_where_an_operator_could_stand() {
    const GEAR: &str = "enemy_9028_acfncb";
    const WAVE: &str = "act3autochess_h08_04_s";
    let probe = scene(WAVE, &[(3, 8)]);
    let ground = |t: (i32, i32)| {
        let grid = probe.battlefield();
        grid.can_stand(t) && grid.low(t) && grid.ground_passable(t)
    };
    let around = |(r, c): (i32, i32)| [(r + 1, c), (r, c + 1), (r - 1, c), (r, c - 1)];
    let mut tried = 0;
    for tile in (1..=5).flat_map(|r| (3..=8).map(move |c| (r, c))).filter(|&t| ground(t)) {
        let mut want: Vec<_> = around(tile).into_iter().filter(|&t| ground(t)).collect();
        let mut b = scene(WAVE, &[tile]);
        enter(&mut b, "enemy_9029_acfnc_2");
        let token = summon(&mut b, SUMMON, (3, 0));
        b.actor_mut(token).put(Buff::new("test:block", json!({"blockCnt":9.})));
        wait_for(&mut b, 6., |b| find(b, GEAR).is_some());
        let mut got: Vec<_> = b.actors().iter().filter(|a| a.is_alive() && a.key() == GEAR).map(|a| a.tile()).collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want, "around {tile:?}");
        tried += 1;
    }
    assert!(tried > 5, "{tried}");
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
    let off = wait_for(&mut b, 30., |b| b.actors()[left].x < 8.);
    near(off - born, 3.467 + 10. + 2.5 + 25. / 30., 0.15);
    run_to(&mut b, off + 4.);
    near(8. - b.actors()[left].x, 2., 0.06);
    near(b.actors()[right].x - 12., 2., 0.06);
    let down = wait_for(&mut b, 40., |b| has(b, left, "reg:flyhold"));
    near(b.actors()[left].x, 3., 0.05);
    assert!(hits(&b, left).is_empty());
    run_to(&mut b, down + 1.2);
    let slam = hits(&b, left);
    assert_eq!(slam.iter().map(|h| h.to).collect::<Vec<_>>(), [3]);
    assert_eq!(slam[0].path, DamagePath::Melee);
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

// Each shot bounces once to another operator within 1.7 tiles at 80% ATK.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_shots_bounce_once_to_a_random_neighbour() {
    #[derive(Debug, Default)]
    struct Shots(Vec<(f64, usize, f64)>);
    let mut b = scene("act3autochess_h08_04_s", &[(3, 8), (3, 7), (2, 8), (4, 8), (3, 4)]);
    let mech = enter(&mut b, "enemy_9029_acfnc_2");
    for i in 0..5 {
        b.actor_mut(i).put(Buff::new("test:dodge", json!({"dodgePhys":1.})));
    }
    b.content_mut().insert(mech);
    b.hooks_mut().on_damage_output.on(0, false, |b, target, hit, _| {
        if hit.source == b.content().get::<usize>().copied() && hit.is_attack() {
            let shot = (b.time(), target, hit.amount);
            b.content_mut().get_or_default::<Shots>().0.push(shot);
        }
    });
    let end = b.time() + 200.;
    run_to(&mut b, end);
    let shots = &b.content().get::<Shots>().unwrap().0;
    let attack = b.actors()[mech].attack();
    let mut seen = std::collections::BTreeSet::new();
    let mut mains = 0;
    for (k, &(t, target, amount)) in shots.iter().enumerate() {
        if (amount - attack).abs() > 1e-6 {
            near(amount, 0.8 * attack, 1e-6);
            continue;
        }
        mains += 1;
        let next = shots.get(k + 1).filter(|s| s.2 < attack && s.0 - t < 1.);
        assert_eq!(next.is_some(), target != 4, "{shots:?}");
        if let Some(&(at, to, _)) = next {
            assert!(to != target && to != 4 && (0.2..0.45).contains(&(at - t)), "{shots:?}");
            seen.insert((target, to));
        }
    }
    assert!(mains > 5 && shots.len() < 2 * mains + 1 && seen.len() > 1, "{shots:?}");
}

// The bounce belongs to the attack that threw the shot, and shares its one hit-rate die.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_bounces_miss_with_their_attack() {
    #[derive(Debug, Default)]
    struct Shots(std::collections::BTreeMap<u32, Vec<bool>>);
    let mut b = scene("act3autochess_h08_04_s", &[(3, 8), (3, 7), (2, 8), (4, 8), (3, 4)]);
    let mech = enter(&mut b, "enemy_9029_acfnc_2");
    b.lower_accuracy(|_, _, _| 0.5);
    b.hooks_mut().on_damage_landing.from_unit(mech, 0, false, |b, _, _, hit, _| {
        if hit.is_attack() {
            let id = hit.source_attack().expect("every bounce belongs to a cast");
            let shots = b.content_mut().get_or_default::<Shots>();
            shots.0.entry(id).or_default().push(hit.missed);
        }
    });
    let end = b.time() + 200.;
    run_to(&mut b, end);
    let shots = &b.content().get::<Shots>().unwrap().0;
    let groups: Vec<_> = shots.values().filter(|hits| hits.len() > 1).collect();
    assert!(groups.iter().all(|hits| hits.iter().all(|&v| v == hits[0])), "{shots:?}");
    for missed in [true, false] {
        assert!(groups.iter().any(|hits| hits[0] == missed), "{shots:?}");
    }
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pipe_low_hp_clock_starts_at_poll_but_evade_does_not_wait() {
    let mut b = scene("act3autochess_h08_03_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let pipe = enter(&mut b, "enemy_9021_acduml_2");
    let born = b.time();
    run_to(&mut b, born + 0.1);
    while b.actors()[pipe].hp_ratio() > 0.49 {
        let before = b.actors()[pipe].hp();
        b.apply_skipped_loss(pipe, 250_000., None, &[]);
        assert!(b.actors()[pipe].hp() < before);
    }
    run_to(&mut b, born + 0.2);
    assert!(b.actors()[pipe].buff("boss:pipeEvade").is_some());
    let count = |b: &Battle| b.actors().iter().filter(|a| a.key().starts_with("enemy_9023_acdums")).count();
    let initial = count(&b);
    let at = wait_for(&mut b, born + 22., |b| count(b) > initial);
    near(at - born, 20.5, 0.11);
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
    let storm: Vec<_> = hits(&b, eel).split_off(before).into_iter()
        .filter(|h| h.skill && h.path == DamagePath::Ranged).collect();
    assert!(!storm.is_empty(), "{:?}", hits(&b, eel).split_off(before));
    near(storm[0].t - born, 30.1, 0.06);
    let struck: Vec<_> = storm.iter().filter(|h| h.t - storm[0].t < 0.1).map(|h| h.to).collect();
    assert_eq!(struck, [0, 1, 2, beside]);
}

// The beast stomps every 2.5 s on whoever is near its patrol and cannot be led off solid ground.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_stomps_along_its_patrol() {
    let mut b = scene("act3autochess_h07_11_s", &[(3, 8), (2, 7), (2, 5), (4, 6), (5, 7)]);
    let beast = enter(&mut b, "enemy_2124_dyjsfg");
    let mut trodden = [false; 5];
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
    assert_eq!(trodden, [true, false, true, true, true]);
}

// As it falls, everyone on the field is struck for twice its attack, 0.75 s later, by no source.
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
    let blows: Vec<_> = no_source(&b).into_iter().filter(|h| h.t > t).collect();
    assert_eq!(blows.iter().map(|h| (h.to, h.amount)).collect::<Vec<_>>(), [0, 1, 2].map(|i| (i, atk * 2.)));
    near(blows[0].t - t, 0.75, 0.06);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_departure_marks_only_the_original_deployments() {
    let mut b = scene("act3autochess_h07_11_s", &[(3, 8), (2, 7), (2, 3)]);
    let beast = enter(&mut b, "enemy_2124_dyjsfg");
    run_to(&mut b, 1.);
    let old = b.deployed_ref(0);
    b.kill_wave_actor(beast, None);
    step(&mut b);
    b.knock_out(0);
    assert!(b.redeploy_home(0, simcore_engine::engine::RedeployCost::Free));
    assert_ne!(b.deployed_ref(0), old);
    run_to(&mut b, 2.);
    let targets: Vec<_> = no_source(&b).into_iter().filter(|h| h.t > 1.).map(|h| h.to).collect();
    assert_eq!(targets, [1, 2]);
}

// The echo's skill comes once it has taken 12 blows; the check runs once a second.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn echo_plays_within_a_second_of_its_twelfth_blow() {
    use simcore_model::combat::DamageType;
    const ECHO: &str = "enemy_9023_acdums";
    let mut b = scene("act3autochess_h08_03_s", &[(5, 8), (2, 3)]);
    wait_for(&mut b, 50., |b| find(b, ECHO).is_some());
    let echo = find(&b, ECHO).unwrap();
    wait_for(&mut b, 60., |b| (b.actors()[echo].x - 8.).hypot(b.actors()[echo].y - 5.) < 0.7);
    let blow = |b: &mut Battle| b.deal_damage(echo, crate::support::ordinary_damage(Some(1), DamageType::True, 1.));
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
    let hit = |kind| crate::support::ordinary_damage(Some(0), kind, 1500.);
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

const TENTACLE: &str = "trap_039_dstnta";

fn quintus_scene() -> (Battle, usize) {
    // The first tentacle comes on (5, 9).
    let mut b = scene("act3autochess_h07_04_s", &[(4, 9), (2, 7)]);
    let quintus = enter(&mut b, "enemy_1521_dslily");
    (b, quintus)
}

// The tentacle comes at its clip's event: growing up before then loses it, growing up after does not.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_growing_up_before_the_tentacle_comes_loses_it() {
    let (mut b, _) = quintus_scene();
    let begun = wait_for(&mut b, 200., |b| find(b, TENTACLE).is_some()) - 20. / 30.;
    let called = |wait: f64| {
        let (mut b, quintus) = quintus_scene();
        run_to(&mut b, begun + wait);
        while b.actors()[quintus].hp_ratio() > 0.6 {
            b.apply_skipped_loss(quintus, 250_000., None, &[]);
        }
        b.deal_damage(quintus, crate::support::ordinary_damage(None, DamageType::True, 1.));
        assert_eq!(b.actors()[quintus].enemy_mode(), 1);
        run_to(&mut b, begun + 1.1);
        find(&b, TENTACLE).is_some()
    };
    assert_eq!((called(0.4), called(0.9)), (false, true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_tentacle_of_quintus_feeds_until_it_is_killed() {
    let (mut b, _) = quintus_scene();
    let came = wait_for(&mut b, 200., |b| find(b, TENTACLE).is_some());
    let t = find(&b, TENTACLE).unwrap();
    assert_eq!((b.actors()[t].hp(), b.actors()[t].attack(), b.actors()[t].defense()), (3000., 150., 0.));
    run_to(&mut b, came + 13.);
    assert!(b.actors()[t].flag(Flag::Stealth) && hits(&b, t).is_empty());
    run_to(&mut b, came + 22.5);
    assert!(!b.actors()[t].flag(Flag::Stealth));
    // The Nerve injury beside each strike is a hit of its own while the gauge is open.
    let strikes = |b: &Battle| hits(b, t).into_iter().filter(|h| h.skill).collect::<Vec<_>>();
    let fed = strikes(&b);
    near(fed[0].t - came, 14. + 0.833333 + 0.1, 0.06);
    assert!(fed.iter().all(|h| h.path == DamagePath::Melee));
    assert_eq!(fed.len(), 8, "{fed:?}");
    assert!(fed.iter().all(|h| h.to == 0 && h.amount == 150.), "{fed:?}");
    assert!(has(&b, 0, "stun"));
    b.deal_damage(t, crate::support::ordinary_damage(Some(1), DamageType::True, 3000.));
    assert!(!b.actors()[t].is_alive());
    run_to(&mut b, came + 26.);
    assert_eq!(strikes(&b).len(), 8);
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

/// Each gun keeps its damage reduction while any unit it marked on arrival survives.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_gun_is_covered_only_by_those_it_marked_as_it_came() {
    const GUN: &str = "enemy_9017_achunt_2";
    const SPRINGS: [&str; 3] = ["enemy_9018_actrpa", "enemy_9019_actrpb", "enemy_9020_actrpc"];
    let kill = |b: &mut Battle, i: usize| {
        b.lose_hp(i, 1e9, None, &["hpLoss"]);
        assert!(!b.actors()[i].is_alive());
        step(b);
    };
    let covered = |b: &Battle, i: usize| has(b, i, "boss:confession");

    let mut b = grouped_scene("act3autochess_h08_02", &[(3, 8)], 267030, "mode_multi_hard", 2);
    let second = enter(&mut b, GUN);
    let early: Vec<_> = SPRINGS.iter().filter_map(|key| find(&b, key)).collect();
    assert_eq!(early.len(), 2);
    let t = b.time();
    run_to(&mut b, t + 1.);
    let first = find(&b, GUN).unwrap();
    assert!(first != second && covered(&b, first) && covered(&b, second));
    let last = SPRINGS.iter().filter_map(|key| find(&b, key)).find(|i| !early.contains(i)).unwrap();
    kill(&mut b, early[0]);
    assert!(covered(&b, second));
    kill(&mut b, early[1]);
    assert!(covered(&b, first) && !covered(&b, second));
    kill(&mut b, last);
    assert!(covered(&b, first) && !covered(&b, second));
    let taken = |b: &mut Battle, i: usize| b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::Phys, 10000.));
    let (shielded, open) = (taken(&mut b, first), taken(&mut b, second));
    near(shielded, open * 0.2, 1e-6);

    let mut b = scene("act3autochess_h08_02_s", &[(3, 8)]);
    let gun = enter(&mut b, GUN);
    step(&mut b);
    for key in SPRINGS {
        assert!(covered(&b, gun));
        let spring = find(&b, key).unwrap();
        kill(&mut b, spring);
    }
    assert!(!covered(&b, gun));
}

/// The operator moves onto the piece `key` lying on the ground, and takes it.
fn pick_up(b: &mut Battle, key: &str, j: usize) {
    let piece = find(b, key).unwrap();
    let tile = b.actors()[piece].tile();
    assert!(b.relocate_ally(j, tile), "{tile:?}");
    step(b);
    step(b);
    assert!(!b.actors()[piece].is_alive() && has(b, j, "boss:equipHeld"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_who_comes_to_the_lions_sword_takes_it() {
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7), (1, 2)]);
    enter(&mut b, "enemy_9032_aclionk");
    wait_for(&mut b, 40., |b| find(b, "enemy_10028_vtswd").is_some());
    let atk = |b: &Battle| b.actors()[3].buffs().iter().any(|v| v.key == "boss:equipHeld");
    assert!(!atk(&b));
    pick_up(&mut b, "enemy_10028_vtswd", 3);
}

// The wand: the first damage its holder puts out after casting a skill, of whatever kind, does 800 Arts from no source
// on top, and so does the rest within 0.1 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_wand_strikes_with_the_first_damage_after_a_skill() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let mut b = scene_from("act3autochess_h07_06_s", &[(3, 8), (3, 7), (2, 7), (1, 2)], 5);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    wait_for(&mut b, 200., |b| find(b, "enemy_10030_vtwand").is_some());
    pick_up(&mut b, "enemy_10030_vtwand", 3);
    let struck = |b: &Battle| no_source(b).iter().filter(|h| h.to == lion).count();
    let poke = |b: &mut Battle| b.deal_damage(lion, crate::support::ordinary_damage(Some(3), DamageType::True, 1.));
    poke(&mut b);
    let before = struck(&b);
    let casts = b.actors()[3].skill_casts();
    b.gain_skill_points(3, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    // It casts beside the lion.
    let (r, c) = b.actors()[lion].tile();
    assert!([(r, c), (r, c - 1), (r, c + 1), (r + 1, c), (r - 1, c)].into_iter().any(|tile| b.relocate_ally(3, tile)));
    wait_for(&mut b, 230., |b| b.actors()[3].skill_casts() > casts);
    poke(&mut b);
    poke(&mut b);
    let after = struck(&b);
    assert!(after >= before + 2, "{before} {after}");
    let t = b.time();
    run_to(&mut b, t + 0.5);
    let late = struck(&b);
    poke(&mut b);
    assert_eq!(struck(&b), late);
}

const GEAR: &str = "enemy_9028_acfncb";
const PLATE: &str = "enemy_9027_acfnca";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_squad_skips_a_mark_that_is_gone_by_its_event() {
    let parts = |meanwhile: fn(&mut Battle)| {
        let mut b = scene("act3autochess_h08_04_s", &[(3, 8)]);
        enter(&mut b, "enemy_9029_acfnc_2");
        let t = b.time();
        run_to(&mut b, t + 1.);
        meanwhile(&mut b);
        run_to(&mut b, t + 3.);
        b.actors().iter().filter(|a| a.is_alive() && a.key() == GEAR).count()
    };
    assert!(parts(|_| {}) > 0);
    assert_eq!(parts(|b| { b.lose_hp(0, 1e9, None, &[]); }), 0);
    assert_eq!(parts(|b| assert!(b.move_redeploy(0, (3, 7), false))), 0);
}

// Stun leaves the squad timer running.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_mech_timers_run_through_a_stun_and_either_skill_goes_first() {
    let first = |seed: u64| {
        let mut b = scene_from("act3autochess_h08_04_s", &[(3, 8)], seed);
        let mech = enter(&mut b, "enemy_9029_acfnc_2");
        wait_for(&mut b, 5., |b| find(b, GEAR).is_some());
        let t = b.time();
        run_to(&mut b, t + 2.);
        let mut hold = Buff::new("test:hold", Value::Null);
        hold.flags = json!({"stun":true});
        hold.persist = true;
        b.actor_mut(mech).put(hold);
        run_to(&mut b, t + 90.);
        b.actor_mut(mech).remove("test:hold");
        let count = |b: &Battle| b.actors().iter().filter(|a| a.key() == GEAR).count();
        let x = |b: &Battle| find(b, PLATE).map(|j| b.actors()[j].position().0);
        let limit = b.time() + 40.;
        loop {
            let (parts, plate) = (count(&b), x(&b));
            step(&mut b);
            assert!(b.time() < limit);
            if count(&b) > parts + 1 {
                return true;
            }
            if x(&b).is_some() && x(&b) != plate {
                return false;
            }
        }
    };
    let squads: Vec<_> = (1..=12).map(first).collect();
    assert!(squads.contains(&true) && squads.contains(&false), "{squads:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ordinary_mech_keeps_its_plates() {
    let mut b = scene("act3autochess_h07_08_s", &[(3, 8), (3, 7), (2, 7)]);
    let mech = enter(&mut b, "enemy_9029_acfnc");
    while b.actors()[mech].hp_ratio() > 0.49 {
        b.apply_skipped_loss(mech, 250_000., None, &[]);
    }
    let came = wait_for(&mut b, 30., |b| find(b, PLATE).is_some());
    let at = |b: &Battle| -> Vec<_> {
        b.actors().iter().filter(|a| a.is_alive() && a.key() == PLATE).map(|a| a.position()).collect()
    };
    let first = at(&b);
    run_to(&mut b, came + 60.);
    assert_eq!((first.len(), at(&b)), (2, first));
}

// Redeployment breaks the lock.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_charge_loses_a_mark_that_is_deployed_anew() {
    let lasts = |moved: bool| {
        let mut b = scene("act3autochess_h07_02_s", &[(3, 4)]);
        let gun = enter(&mut b, "enemy_9017_achunt");
        let began = wait_for(&mut b, 40., |b| has(b, gun, "boss:charge"));
        if moved {
            assert!(b.move_redeploy(0, (3, 3), false));
        }
        wait_for(&mut b, began + 20., |b| !has(b, gun, "boss:charge")) - began
    };
    let (stays, moves) = (lasts(false), lasts(true));
    assert!(moves > stays + 0.5, "{stays} {moves}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_takes_any_of_its_ready_skills() {
    let first = |seed: u64| {
        let mut b = scene_from("act3autochess_h08_02_s", &[(3, 8), (2, 6), (2, 3)], seed);
        let gun = enter(&mut b, "enemy_9017_achunt_2");
        let t = b.time();
        let mut hold = Buff::new("test:hold", Value::Null);
        hold.flags = json!({"stun":true});
        hold.persist = true;
        b.actor_mut(gun).put(hold);
        run_to(&mut b, t + 25.);
        b.actor_mut(gun).remove("test:hold");
        let called = |b: &Battle| find(b, "enemy_9018_actrpa").is_some_and(|i| has(b, i, "boss:dash"));
        wait_for(&mut b, t + 90., |b| has(b, gun, "boss:charge") || called(b));
        called(&b)
    };
    let called: Vec<_> = (1..=12).map(first).collect();
    assert!(called.contains(&true) && called.contains(&false), "{called:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_blow_limit_counts_what_a_leaders_shield_leaves() {
    let mut b = scene("act3autochess_h07_06_s", &[(3, 8)]);
    let lion = enter(&mut b, "enemy_9032_aclionk");
    let blow = |b: &mut Battle, amount: f64| {
        let hp = b.actors()[lion].hp();
        b.deal_damage(lion, crate::support::ordinary_damage(None, DamageType::True, amount));
        hp - b.actors()[lion].hp()
    };
    let shield = |b: &mut Battle, amount: f64| {
        let mut buff = Buff::new("test:shield", serde_json::Value::Null);
        buff.set_absorption(amount);
        b.actor_mut(lion).put(buff);
    };
    assert_eq!(blow(&mut b, 310_000.), 0.);
    shield(&mut b, 50_000.);
    assert!((blow(&mut b, 310_000.) - 260_000.).abs() < 2.);
    shield(&mut b, 50_000.);
    assert_eq!(blow(&mut b, 400_000.), 0.);
    assert!((blow(&mut b, 1_000.) - 1_000.).abs() < 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_keeps_only_its_credit_when_dead() {
    #[derive(Default, Debug)]
    struct Landed(Vec<(Option<usize>, Option<usize>, f64)>);
    let mut b = scene("act3autochess_h08_05_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let i = enter(&mut b, "enemy_9035_acspider_2");
    wait_for(&mut b, 10., |b| b.actors()[i].attack_count() > 0);
    let launch = b.time() + b.actors()[i].attack_swing().unwrap().0;
    run_to(&mut b, launch + 0.05);
    let atk = b.actors()[i].attack();
    b.hooks_mut().on_damage_hit.on(0, false, move |b, _, hit| {
        if hit.credit == Some(i) && hit.is_attack() {
            b.content_mut().get_or_default::<Landed>().0.push((hit.source, hit.killer, hit.amount));
        }
    });
    b.knock_out(i);
    run_to(&mut b, launch + 1.);
    let hits = &b.content().get::<Landed>().expect("spider projectile lands").0;
    assert_eq!(hits[0], (None, None, atk));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_reads_attack_on_impact() {
    let mut b = scene("act3autochess_h08_05_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let i = enter(&mut b, "enemy_9035_acspider_2");
    wait_for(&mut b, 10., |b| b.actors()[i].attack_count() > 0);
    let launch = b.time() + b.actors()[i].attack_swing().unwrap().0;
    run_to(&mut b, launch + 0.05);
    assert!(hits(&b, i).is_empty());
    b.actor_mut(i).put(simcore_engine::engine::Buff::new("test:gain", json!({"atkFlat": 253.})));
    wait_for(&mut b, 10., |b| !hits(b, i).is_empty());
    assert_eq!(hits(&b, i)[0].amount, b.actors()[i].attack());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn echo_waits_for_first_hp_poll() {
    let mut b = scene("act3autochess_h08_03_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    enter(&mut b, "enemy_9021_acduml_2");
    let born = b.time();
    let count = |b: &Battle| b.actors().iter().filter(|a| a.key().starts_with("enemy_9023_acdums")).count();
    let initial = count(&b);
    let at = wait_for(&mut b, born + 42., |b| count(b) > initial);
    near(at - born, 40.5, 0.11);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tentacle_reselects_between_channel_strikes() {
    let (mut b, _) = quintus_scene();
    let came = wait_for(&mut b, 200., |b| find(b, TENTACLE).is_some());
    let t = find(&b, TENTACLE).unwrap();
    run_to(&mut b, came + 15.2);
    let strikes = |b: &Battle| hits(b, t).into_iter().filter(|h| h.skill).map(|h| h.to).collect::<Vec<_>>();
    assert_eq!(strikes(&b), [0]);
    let point = b.actors()[t].position();
    b.actor_mut(1).set_position(point);
    run_to(&mut b, came + 16.2);
    assert_eq!(strikes(&b), [0, 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn redeployment_restarts_the_hunters_ray_clock() {
    let mut b = scene("act3autochess_h08_02_s", &[(3, 8)]);
    let gun = enter(&mut b, "enemy_9017_achunt_2");
    let touch = |b: &mut Battle| {
        let at = b.actors()[gun].position();
        b.actor_mut(0).set_position(at);
        step(b);
    };
    let count = |b: &Battle| hits(b, gun).iter().filter(|h| h.to == 0 && h.amount == 100.).count();
    while count(&b) == 0 && b.time() < 8. {
        touch(&mut b);
    }
    assert_eq!(count(&b), 1, "{:?}", hits(&b, gun));
    for _ in 0..10 { touch(&mut b); }
    b.knock_out(0);
    assert!(b.redeploy_home(0, simcore_engine::engine::RedeployCost::Free));
    for _ in 0..19 { touch(&mut b); }
    assert_eq!(count(&b), 1);
    touch(&mut b);
    assert_eq!(count(&b), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn web_needs_the_spider_as_special_host() {
    let field = || scene("act3autochess_h08_05_s", &[(3, 8), (2, 7), (2, 5), (4, 6)]);
    let web = |b: &Battle| find(b, "enemy_9036_acweb").is_some();
    let first = wait_for(&mut field(), 30., web);
    let mut b = field();
    let spider = enter(&mut b, "enemy_9035_acspider_2");
    let before = first - b.dt();
    run_to(&mut b, before);
    assert!(!web(&b));
    let mut in_flight = false;
    b.edit_projectiles(|shot| {
        in_flight |= shot.source == Some(spider);
        true
    });
    assert!(in_flight);
    b.knock_out(spider);
    run_to(&mut b, first + 0.5);
    assert!(!web(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_bounce_continues_after_the_first_shot_loses_its_launcher() {
    let mut b = scene("act3autochess_h08_04_s", &[(3, 8), (3, 7), (2, 8), (4, 8)]);
    let i = enter(&mut b, "enemy_9029_acfnc_2");
    let atk = b.actors()[i].attack();
    let mut flying = false;
    while !flying && b.time() < 20. {
        step(&mut b);
        b.edit_projectiles(|shot| {
            flying |= shot.source == Some(i);
            true
        });
    }
    assert!(flying);
    let end = b.time() + 2.;
    b.knock_out(i);
    run_to(&mut b, end);
    let hits: Vec<_> = b.content().get::<Log>().unwrap().0.iter()
        .filter(|hit| hit.credit == Some(i) && hit.from.is_none()).collect();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_ne!(hits[0].to, hits[1].to);
    near(hits[0].amount, atk, 1e-6);
    near(hits[1].amount, atk * 0.8, 1e-6);
}
