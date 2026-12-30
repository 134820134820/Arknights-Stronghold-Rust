//! Skill projectiles that fly before they act: Tin Man's and Podenco's bottles, Weedy's and her cannon's
//! liquid-nitrogen shells, Logos' execution splash and talent shots.
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, Flag, Frame, SpGainOptions, SpSource};
use simcore_model::combat::Status;

const DT: f64 = Frame::FIELD.seconds;

const SLIME: &str = "enemy_1007_slime";

fn op(id: &str, skill: usize, col: i32) -> Value {
    json!({"kind":"chess","chessId":id,"row":9,"col":col,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":6})
}

fn token(id: &str, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":1,"row":9,"col":col,"dir":"RIGHT","items":[]})
}

/// `units` on row 9 (the first is actor 0), `count` slimes from (9, `spawn`) that barely move and cannot be pushed.
fn board(units: Vec<Value>, spawn: i32, count: usize) -> Battle {
    let mut spec = crate::base_spec();
    let mut units = units;
    for (i, u) in units.iter_mut().enumerate() {
        u["uid"] = json!(i + 1);
    }
    spec["players"][0]["units"] = json!(units);
    spec["routes"][0]["start"] = json!([9, spawn]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] =
        json!([{"time":0.1,"enemyKey":SLIME,"count":count,"interval":0.1,"routeIndex":0}]);
    // too heavy to push, so Weedy's cannon cannot knock it out of her range
    spec["enemyOverrides"] = json!({(SLIME):{"stats":{
        "atk":0,"maxHp":10_000_000,"def":0,"res":0,"moveSpeed":0.0001,"massLevel":20
    }}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 14);
    assert_eq!(enemies(&b).len(), count);
    b
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn enemies(b: &Battle) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
        .collect()
}

#[derive(Debug, Default)]
struct Log {
    /// (time, skill) of actor 0's spells.
    spells: Vec<(f64, String)>,
    /// Ground distance from actor 0 to each enemy at its first spell.
    reach: Vec<(usize, f64)>,
    /// (enemy, time, tags) of every damage landing on an enemy.
    hits: Vec<(usize, f64, Vec<&'static str>)>,
}

fn watch(b: &mut Battle) {
    b.content_mut().insert(Log::default());
    b.hooks_mut().on_skill_spell.on(0, false, |b, i, k| {
        if i == 0 {
            let now = b.time();
            let (x, y) = b.actors()[0].position();
            let reach: Vec<_> = enemies(b)
                .into_iter()
                .map(|j| {
                    let (ex, ey) = b.actors()[j].position();
                    (j, (ex - x).hypot(ey - y))
                })
                .collect();
            let log = b.content_mut().get_or_default::<Log>();
            if log.spells.is_empty() {
                log.reach = reach;
            }
            log.spells.push((now, k.id.clone()));
        }
    });
    b.hooks_mut()
        .on_damage_applied
        .on(0, false, |b, j, d, _, _| {
            if b.actors()[j].is_enemy() {
                let now = b.time();
                b.content_mut()
                    .get_or_default::<Log>()
                    .hits
                    .push((j, now, d.tags.clone()));
            }
        });
}

fn log(b: &Battle) -> &Log {
    b.content().get::<Log>().unwrap()
}

/// Whole frames from `a` to `b`.
fn frames(a: f64, b: f64) -> i64 {
    ((b - a) * 30.).round() as i64
}

/// Frames a projectile at `speed` tiles a second takes to enemy `j` from actor 0 (at the first spell).
fn flight_to(b: &Battle, j: usize, speed: f64) -> i64 {
    let d = log(b).reach.iter().find(|r| r.0 == j).unwrap().1;
    (d * 30. / speed - 1e-9).ceil() as i64
}

/// Charge actor `i` and run until actor 0 spells; the spell's time.
fn first_spell(b: &mut Battle, i: usize, skill: &str) -> f64 {
    b.gain_skill_points(i, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    for _ in 0..600 {
        if let Some((t, id)) = log(b).spells.first() {
            assert_eq!(id, skill);
            return *t;
        }
        step(b, 1);
    }
    panic!("{skill} did not spell");
}

/// The first time each tick from now on, for `frames` frames, that `has` holds.
fn first_when(b: &mut Battle, n: usize, has: impl Fn(&Battle) -> bool) -> Option<f64> {
    let mut seen = None;
    for _ in 0..n {
        if seen.is_none() && has(b) {
            seen = Some(b.time());
        }
        step(b, 1);
    }
    seen
}

fn weakened(b: &Battle, j: usize) -> bool {
    b.actors()[j]
        .buffs()
        .iter()
        .any(|f| f.status_key() == Status::Weaken.key())
}

fn first_hit(b: &Battle, j: usize, tag: &str) -> Option<f64> {
    log(b)
        .hits
        .iter()
        .find(|(k, _, tags)| *k == j && tags.contains(&tag))
        .map(|h| h.1)
}

fn hit_times(b: &Battle, j: usize, tag: &str) -> Vec<f64> {
    log(b)
        .hits
        .iter()
        .filter(|(k, _, tags)| *k == j && tags.contains(&tag))
        .map(|h| h.1)
        .collect()
}

const TINMAN: &str = "chess_char_2_15_a";

// S1 and S2 throw a bottle at 3 tiles a second to where the target stood at the spell. The zone starts
// when it lands and lasts its full duration from there. A tile takes 10 frames.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tinman_zone_starts_when_the_bottle_lands() {
    let mut b = board(vec![op(TINMAN, 0, 3)], 6, 1);
    watch(&mut b);
    let j = enemies(&b)[0];
    let spell = first_spell(&mut b, 0, "skchr_tinman_1");
    let weak = first_when(&mut b, 60, |b| weakened(b, j)).expect("the zone weakens");
    let flight = frames(spell, weak);
    let expected = flight_to(&b, j, 3.);
    assert!(expected >= 20, "{expected}");
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
    // the zone's 8 s run from the landing
    let still = first_when(&mut b, 7 * 30 + 15, |b| !weakened(b, j)).expect("the zone ends");
    let lasted = frames(weak, still);
    assert!((8 * 30 - 2..=8 * 30 + 9).contains(&lasted), "{lasted}");

    let mut b = board(vec![op(TINMAN, 1, 3)], 6, 1);
    watch(&mut b);
    let j = enemies(&b)[0];
    let spell = first_spell(&mut b, 0, "skchr_tinman_2");
    let at = b.actors()[j].position();
    // the slime walks off once the bottle is out: the bottle keeps to the point it was thrown at
    let mut moved = false;
    let flights = fly(&mut b, 75, |b, flights| {
        if !moved && !flights.is_empty() {
            moved = true;
            b.actor_mut(j).set_position((9., 9.));
        }
    });
    let bottle = flights
        .iter()
        .find(|f| f.source == Some(0) && f.speed == 3.)
        .unwrap_or_else(|| panic!("{flights:?}"));
    assert_eq!(bottle.target, None);
    // where it stood at the spell (it creeps a hair a frame)
    assert!(
        (bottle.to.0 - at.0).hypot(bottle.to.1 - at.1) < 0.01,
        "{at:?} {bottle:?}"
    );
    let expected = flight_to(&b, j, 3.);
    let flight = frames(spell, bottle.last);
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
}

// Each enemy in the zone draws its own first tick from U(0, 1) s, then ticks every 1 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tinman_first_skill_ticks_each_enemy_on_its_own_clock() {
    let mut b = board(vec![op(TINMAN, 0, 3)], 6, 2);
    watch(&mut b);
    let js = enemies(&b);
    let spell = first_spell(&mut b, 0, "skchr_tinman_1");
    let land = first_when(&mut b, 60, |b| weakened(b, js[0])).expect("the zone weakens");
    step(&mut b, 4 * 30);
    let firsts: Vec<f64> = js
        .iter()
        .map(|&j| first_hit(&b, j, "zone").expect("the zone hurts"))
        .collect();
    for (&j, &first) in js.iter().zip(&firsts) {
        let delay = frames(land, first);
        assert!((-1..=30).contains(&delay), "{spell} {land} {firsts:?}");
        let times = hit_times(&b, j, "zone");
        for w in times.windows(2) {
            assert_eq!(frames(w[0], w[1]), 30, "{times:?}");
        }
    }
    assert_ne!(frames(firsts[0], firsts[1]), 0, "{firsts:?}");
}

/// Tin Man's first skill on one slime: from the frame its zone first weakens the slime, for `total` frames, the slime
/// is out of the zone from frame `out` to frame `back` of `away`. The battle random values taken from the spell to the
/// end, read against a second run that reads the stream at the spell.
fn tinman_zone_draws(away: Option<(usize, usize)>, total: usize) -> usize {
    let run = |probe: bool| {
        let mut b = board(vec![op(TINMAN, 0, 3)], 6, 1);
        watch(&mut b);
        let j = enemies(&b)[0];
        let home = b.actors()[j].position();
        first_spell(&mut b, 0, "skchr_tinman_1");
        if probe {
            return (0..16).map(|_| b.rng_draw()).collect::<Vec<_>>();
        }
        while !weakened(&b, j) {
            step(&mut b, 1);
        }
        for f in 0..total {
            match away {
                Some((out, _)) if f == out => b.actor_mut(j).set_position((9., 9.)),
                Some((_, back)) if f == back => b.actor_mut(j).set_position(home),
                _ => {}
            }
            step(&mut b, 1);
        }
        vec![b.rng_draw()]
    };
    let (probe, end) = (run(true), run(false));
    probe
        .iter()
        .position(|&v| v == end[0])
        .unwrap_or_else(|| panic!("{probe:?} {end:?}"))
}

// S1 draws an entering enemy's first tick once: staying in draws nothing more, leaving and coming back draws
// again, and nothing is drawn once the zone is gone. The bottle lands on the frame the slime is first weakened,
// and the zone lasts 8 s (240 frames) from there.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tinman_zone_draws_once_per_entry() {
    assert_eq!(tinman_zone_draws(None, 280), 1);
    assert_eq!(tinman_zone_draws(Some((60, 75)), 280), 2);
    // back for the zone's last frame, or for the frame it is gone
    assert_eq!(tinman_zone_draws(Some((200, 238)), 280), 2);
    assert_eq!(tinman_zone_draws(Some((200, 239)), 280), 1);
}

/// Tin Man's second skill with no ground enemy in range: one slime at `first` (flying if `flying`) and a ground
/// witness at (6.4, 9), just out of range. Whether the witness, 1.4 tiles from the farthest front tile, ever takes the
/// zone's damage.
fn tinman_second_skill_without_ground_target(first: (f64, f64), flying: bool) -> bool {
    let mut b = board(vec![op(TINMAN, 1, 3)], 6, 2);
    watch(&mut b);
    let js = enemies(&b);
    b.actor_mut(js[0]).set_position(first);
    if flying {
        b.actor_mut(js[0]).set_enemy_flight(true);
    }
    b.actor_mut(js[1]).set_position((6.4, 9.));
    assert!(b.current_range_targets(0, true, true, None, 1).is_empty());
    first_spell(&mut b, 0, "skchr_tinman_2");
    step(&mut b, 90);
    first_hit(&b, js[1], "zone").is_some()
}

// With no ground enemy in range, S2 targets the farthest tile straight ahead, two
// tiles in front of Tin Man here. It never aims at a flying enemy.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tinman_second_skill_throws_ahead_with_no_ground_target() {
    assert!(tinman_second_skill_without_ground_target((9., 9.), false));
    assert!(tinman_second_skill_without_ground_target((4., 9.), true));
}

const PODENCO: &str = "chess_char_2_13_a";

// S2 throws a bottle at 10 tiles a second at its target; the spores act from the landing. A tile takes
// 3 frames.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_spores_wait_for_the_bottle() {
    let mut b = board(vec![op(PODENCO, 1, 3)], 6, 1);
    watch(&mut b);
    let j = enemies(&b)[0];
    let spell = first_spell(&mut b, 0, "skchr_podego_2");
    step(&mut b, 6 * 30 + 20);
    let hits = hit_times(&b, j, "zone");
    assert!(!hits.is_empty());
    let flight = frames(spell, hits[0]);
    let expected = flight_to(&b, j, 10.);
    assert!(expected >= 6, "{expected}");
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
    assert_eq!(hits.len(), 5, "{hits:?}");
}

// An enemy is hit when it first touches the spores and again 1 s after its own last hit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_spores_hit_a_late_enemy_when_it_enters() {
    let mut b = board(vec![op(PODENCO, 1, 3)], 6, 2);
    watch(&mut b);
    let js = enemies(&b);
    let (resident, late) = (js[0], js[1]);
    b.actor_mut(late).set_position((9., 9.));
    let spell = first_spell(&mut b, 0, "skchr_podego_2");
    for _ in 0..40 {
        if first_hit(&b, resident, "zone").is_some() {
            break;
        }
        step(&mut b, 1);
    }
    assert!(first_hit(&b, resident, "zone").is_some());
    // half-way to the resident's next hit
    step(&mut b, 15);
    let at = b.actors()[resident].position();
    b.actor_mut(late).set_position(at);
    let entered = b.time();
    step(&mut b, 6 * 30);
    let first = hit_times(&b, resident, "zone");
    let times = hit_times(&b, late, "zone");
    assert!(!times.is_empty(), "{spell} {first:?}");
    let delay = frames(entered, times[0]);
    assert!((0..=2).contains(&delay), "{entered} {first:?} {times:?}");
    for w in times.windows(2) {
        assert_eq!(frames(w[0], w[1]), 30, "{times:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_spores_let_go_of_an_enemy_that_leaves() {
    let mut b = board(vec![op(PODENCO, 1, 3)], 6, 1);
    watch(&mut b);
    let j = enemies(&b)[0];
    first_spell(&mut b, 0, "skchr_podego_2");
    for _ in 0..40 {
        if first_hit(&b, j, "zone").is_some() {
            break;
        }
        step(&mut b, 1);
    }
    let held = |b: &Battle| (b.actors()[j].flag(Flag::Silence), b.actors()[j].buffs().iter().any(|v| v.key == "sluggish"));
    let at = b.actors()[j].position();
    step(&mut b, 1);
    assert_eq!(held(&b), (true, true));
    step(&mut b, 3);
    b.actor_mut(j).set_position((9., 9.));
    step(&mut b, 1);
    assert_eq!(held(&b), (false, false));
    // Back before the second is up: nothing until its next hit.
    step(&mut b, 5);
    b.actor_mut(j).set_position(at);
    step(&mut b, 5);
    assert_eq!(held(&b), (false, false));
    step(&mut b, 20);
    assert_eq!(held(&b), (true, true));
    // The cloud ends 5 s after the landing.
    step(&mut b, 6 * 30);
    assert_eq!(held(&b), (false, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_throws_where_a_target_dead_in_the_windup_fell() {
    let mut b = board(vec![op(PODENCO, 1, 3)], 6, 2);
    watch(&mut b);
    b.hooks_mut().on_skill_open.on(-1, false, |b, i, _| {
        if let Some(&j) = b.spell_targets(i).first().filter(|_| i == 0) {
            let hp = b.actors()[j].hp();
            b.lose_hp(j, hp, None, &[]);
        }
    });
    first_spell(&mut b, 0, "skchr_podego_2");
    step(&mut b, 60);
    let js: Vec<usize> = (0..b.actors().len())
        .filter(|&j| b.actors()[j].is_enemy())
        .collect();
    let dead: Vec<usize> = js
        .iter()
        .copied()
        .filter(|&j| !b.actors()[j].alive)
        .collect();
    assert_eq!(dead.len(), 1, "{js:?}");
    let other = js.into_iter().find(|&j| b.actors()[j].alive).unwrap();
    assert!(first_hit(&b, other, "zone").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_spores_hold_their_statuses_and_follow_her_attack() {
    let mut b = board(vec![op(PODENCO, 1, 3)], 6, 1);
    watch(&mut b);
    let j = enemies(&b)[0];
    first_spell(&mut b, 0, "skchr_podego_2");
    b.actor_mut(0).set_attack_timing(10., None);
    let slowed = |b: &Battle| {
        let a = &b.actors()[j];
        (a.flag(Flag::Silence), a.buffs().iter().any(|f| f.key == "sluggish"))
    };
    while !b.actors()[j].flag(Flag::Silence) {
        step(&mut b, 1);
        assert!(b.time() < 30.);
    }
    let landed = b.time();
    let home = b.actors()[j].position();
    b.actor_mut(j).set_position((12., 9.));
    step(&mut b, 2);
    assert_eq!(slowed(&b), (false, false));
    b.actor_mut(j).set_position(home);
    step(&mut b, 1);
    assert_eq!(slowed(&b), (false, false));
    step(&mut b, 30);
    assert_eq!(slowed(&b), (true, true));
    while b.time() < landed + 1.5 {
        step(&mut b, 1);
    }
    let hp = b.actors()[j].hp();
    step(&mut b, 30);
    let plain = hp - b.actors()[j].hp();
    b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct":1.})));
    let hp = b.actors()[j].hp();
    step(&mut b, 30);
    let doubled = hp - b.actors()[j].hp();
    assert!(plain > 0. && doubled > plain * 1.5, "{plain} {doubled}");
    while b.time() < landed + 5.2 {
        step(&mut b, 1);
    }
    assert_eq!(slowed(&b), (false, false));
}

const WEEDY: &str = "chess_char_4_05_a";
const CANNON: &str = "token_10009_weedy_cannon";

fn distance(b: &Battle, i: usize, j: usize) -> f64 {
    let (x, y) = b.actors()[i].position();
    let (ex, ey) = b.actors()[j].position();
    (ex - x).hypot(ey - y)
}

/// Frames a projectile at `speed` tiles a second takes over `d` tiles.
fn flight_over(d: f64, speed: f64) -> i64 {
    (d * 30. / speed - 1e-9).ceil() as i64
}

/// Weedy (actor 0) on (9, 3), with her cannon on (9, 4) if `cannon`, one slime from (9, 6), until her third skill
/// opens: the time it opened and the cannon.
fn weedy(cannon: bool) -> (Battle, f64, Option<usize>) {
    let mut units = vec![op(WEEDY, 2, 3)];
    if cannon {
        units.push(token(CANNON, 4));
    }
    let mut b = board(units, 6, 1);
    watch(&mut b);
    let found =
        (0..b.actors().len()).find(|&k| b.actors()[k].alive && b.actors()[k].key() == CANNON);
    assert_eq!(found.is_some(), cannon);
    b.hooks_mut().on_skill_open.on(0, false, |b, i, k| {
        if i == 0 && k.id == "skchr_weedy_3" {
            let now = b.time();
            b.content_mut()
                .get_or_default::<Opened>()
                .0
                .get_or_insert(now);
        }
    });
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    for _ in 0..600 {
        if let Some(t) = b.content().get::<Opened>().and_then(|o| o.0) {
            return (b, t, found);
        }
        step(&mut b, 1);
    }
    panic!(
        "skchr_weedy_3 did not open {:?}",
        b.actors()
            .iter()
            .map(|a| (a.key().to_string(), a.alive, a.position(), a.skill_points()))
            .collect::<Vec<_>>()
    );
}

#[derive(Debug, Default)]
struct Opened(Option<f64>);

// 温蒂 S3's shell chases its target at 8 tiles a second; it pushes and wounds everyone within 1.2 tiles
// only when it arrives.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_nitrogen_shell_acts_when_it_arrives() {
    let (mut b, _, _) = weedy(false);
    let j = enemies(&b)[0];
    step(&mut b, 60);
    let (spell, id) = log(&b).spells.first().cloned().expect("the spell");
    assert_eq!(id, "skchr_weedy_3");
    let hit = first_hit(&b, j, "weedy:nitro").expect("the shell hits");
    let expected = flight_to(&b, j, 8.);
    assert!(expected >= 6, "{expected}");
    let flight = frames(spell, hit);
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
}

/// A shot seen in flight: who threw it at whom, and the battle time after the frame it left (`born`) and after the last
/// frame it flew, which is the time of the frame it lands (`last`).
#[derive(Debug, Clone, Copy)]
struct Flight {
    source: Option<usize>,
    target: Option<usize>,
    /// Where it was headed on its last frame.
    to: (f64, f64),
    speed: f64,
    born: f64,
    last: f64,
}

/// Steps `n` frames, keeping every shot in flight by its id; `each` runs after every frame.
fn fly(b: &mut Battle, n: usize, mut each: impl FnMut(&mut Battle, &[Flight])) -> Vec<Flight> {
    let mut seen: Vec<(u64, Flight)> = Vec::new();
    for _ in 0..n {
        step(b, 1);
        let now = b.time();
        let mut live = Vec::new();
        b.edit_projectiles(|shot| {
            live.push((
                shot.id,
                shot.source,
                shot.target,
                (shot.target_x, shot.target_y),
                shot.speed,
            ));
            true
        });
        for (id, source, target, to, speed) in live {
            match seen.iter_mut().find(|(k, _)| *k == id) {
                Some((_, f)) => (f.last, f.to) = (now, to),
                None => seen.push((
                    id,
                    Flight {
                        source,
                        target,
                        to,
                        speed,
                        born: now,
                        last: now,
                    },
                )),
            }
        }
        let flights: Vec<Flight> = seen.iter().map(|s| s.1).collect();
        each(b, &flights);
    }
    seen.into_iter().map(|s| s.1).collect()
}

/// The cannon's shell among `flights`: its first shot (its normal attacks come later).
fn cannon_shell(flights: &[Flight], cannon: usize) -> Flight {
    *flights
        .iter()
        .filter(|f| f.source == Some(cannon))
        .min_by(|a, b| a.born.total_cmp(&b.born))
        .unwrap_or_else(|| panic!("{flights:?}"))
}

// The cannon: Weedy's third skill makes her cannon cast sktok_weedy_token, which fires the same shell from the cannon;
// it acts where it arrives.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_shell_acts_when_it_arrives() {
    let (mut b, _, cannon) = weedy(true);
    let cannon = cannon.unwrap();
    let j = enemies(&b)[0];
    let mut reach = None;
    let flights = fly(&mut b, 60, |b, flights| {
        if reach.is_none() && flights.iter().any(|f| f.source == Some(cannon)) {
            reach = Some(distance(b, cannon, j));
        }
    });
    let shell = cannon_shell(&flights, cannon);
    assert_eq!(shell.target, Some(j));
    let hits = hit_times(&b, j, "weedy:nitro");
    assert!(
        hits.iter().any(|&t| frames(shell.last, t) == 0),
        "{shell:?} {hits:?}"
    );
    let expected = flight_over(reach.unwrap(), 8.);
    assert!(expected >= 4, "{expected}");
    let flight = frames(shell.born, shell.last) + 1;
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
}

// The cannon fires 11 frames after its cast starts, as Weedy's third skill opens.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_fires_on_its_attack_event() {
    let (mut b, open, cannon) = weedy(true);
    let cannon = cannon.unwrap();
    let shell = cannon_shell(&fly(&mut b, 60, |_, _| {}), cannon);
    // a shot is first seen after the frame it leaves
    assert!(
        (10..=12).contains(&frames(open, shell.born)),
        "{open} {shell:?}"
    );
}

// The cannon's cast is a 26-frame clip, but lasts until its shell is gone when the shell flies longer,
// here after a target that has moved off.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_cannon_casts_until_its_shell_lands() {
    let (mut b, open, cannon) = weedy(true);
    let cannon = cannon.unwrap();
    let j = enemies(&b)[0];
    let mut moved = false;
    let mut casting = Vec::new();
    let flights = fly(&mut b, 90, |b, flights| {
        if !moved && flights.iter().any(|f| f.source == Some(cannon)) {
            moved = true;
            b.actor_mut(j).set_position((10., 9.));
        }
        casting.push((b.time(), b.actors()[cannon].in_skill_state()));
    });
    let shell = cannon_shell(&flights, cannon);
    let landed = shell.last + DT;
    assert!(frames(open, landed) > 26 + 3, "{open} {shell:?}");
    let end = casting.iter().find(|c| c.0 > open + 0.1 && !c.1).unwrap().0;
    assert!(
        (0..=2).contains(&frames(landed, end)),
        "{open} {landed} {end}"
    );
}

const LOGOS: &str = "chess_char_6_08_a";

/// (time, distance to the nearest enemy) of actor 0's attacks.
#[derive(Debug, Default)]
struct Attacks(Vec<(f64, f64)>);

/// Logos (actor 0) on (9, 3) with `skill`, two slimes from (9, 5).
fn logos(skill: usize) -> Battle {
    let mut b = board(vec![op(LOGOS, skill, 3)], 5, 2);
    watch(&mut b);
    b.content_mut().insert(Attacks::default());
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            let d = enemies(b)
                .into_iter()
                .map(|j| distance(b, 0, j))
                .fold(f64::INFINITY, f64::min);
            b.content_mut().get_or_default::<Attacks>().0.push((now, d));
        }
    });
    b
}

// The talent: an attack may emit a shot, born after a random 0 to 0.3 s and flying at 8 tiles a second;
// its damage and slow come on the hit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_talent_shots_fly_before_they_hurt() {
    // both slimes walk together, so either target is as far
    let mut b = logos(0);
    step(&mut b, 15 * 30);
    let attacks = b.content().get::<Attacks>().unwrap().0.clone();
    let shots: Vec<f64> = log(&b)
        .hits
        .iter()
        .filter(|h| h.2.contains(&"logosLexicon"))
        .map(|h| h.1)
        .collect();
    assert!(shots.len() >= 3, "{attacks:?} {shots:?}");
    let mut delays = vec![];
    for &t in &shots {
        let (cast, d) = *attacks.iter().rev().find(|a| a.0 <= t + 1e-9).unwrap();
        let expected = flight_over(d, 8.);
        assert!(expected >= 4, "{expected}");
        let delay = frames(cast, t);
        assert!(
            (expected - 1..=expected + 9 + 3).contains(&delay),
            "{delay} {expected} {attacks:?} {shots:?}"
        );
        delays.push(delay - expected);
    }
    // the birth delay is random
    assert!(delays.iter().any(|&d| d != delays[0]), "{delays:?}");
}

// The execution: on a kill S1 emits a projectile from the dead enemy at 3 tiles a second; the HP the
// enemy had left lands as arts damage on the hit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_execution_splash_flies_from_the_dead() {
    let mut b = logos(0);
    let js = enemies(&b);
    let (dead, other) = (js[0], js[1]);
    b.actor_mut(other).set_position((6., 9.));
    first_spell(&mut b, 0, "skchr_logos_1");
    step(&mut b, 5);
    let hp = b.actors()[dead].hp();
    b.lose_hp(dead, hp - 50., None, &[]);
    step(&mut b, 60);
    assert!(!b.actors()[dead].alive);
    let kill = first_hit(&b, dead, "execute").expect("the execution");
    let splash = first_hit(&b, other, "logosPerish").expect("the splash");
    // the dead stay where they fell; the other slime has walked a little closer since
    let expected = flight_over(distance(&b, dead, other), 3.);
    assert!(expected >= 6, "{expected}");
    let flight = frames(kill, splash);
    assert!(
        (expected - 1..=expected + 3).contains(&flight),
        "{flight} {expected}"
    );
}

/// (time, amount) of every talent-shot hit.
#[derive(Debug, Default)]
struct Lexicon(Vec<(f64, f64)>);

/// Logos with his attack doubled for 15 s; with `drop`, the bonus goes a frame after each attack and comes back 0.9 s
/// later, while his talent shots of that attack fly. His attack with and without the bonus, and the talent hits.
fn lexicon_under_a_bonus(drop: bool) -> (f64, f64, Vec<(f64, f64)>) {
    let mut b = logos(0);
    let base = b.actors()[0].attack();
    b.actor_mut(0)
        .put(Buff::new("test:atk", json!({"atkMul": 2.})));
    let buffed = b.actors()[0].attack();
    b.content_mut().insert(Lexicon::default());
    b.hooks_mut()
        .on_damage_applied
        .on(0, false, |b, _, d, amount, _| {
            if d.tags.contains(&"logosLexicon") {
                let now = b.time();
                b.content_mut()
                    .get_or_default::<Lexicon>()
                    .0
                    .push((now, amount));
            }
        });
    if drop {
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                b.after_effect(DT, false, |b| b.actor_mut(0).remove("test:atk"));
                b.after_effect(0.9, false, |b| {
                    b.actor_mut(0)
                        .put(Buff::new("test:atk", json!({"atkMul": 2.})))
                });
            }
        });
    }
    step(&mut b, 15 * 30);
    let hits = b.content().get::<Lexicon>().unwrap().0.clone();
    (base, buffed, hits)
}

// The talent shot's damage uses the source's ATK at the hit while the source is there: a bonus that ends
// while the shot flies is gone from its damage.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_talent_shots_hurt_with_the_attack_at_the_hit() {
    let (base, buffed, kept) = lexicon_under_a_bonus(false);
    let (_, _, dropped) = lexicon_under_a_bonus(true);
    assert!(buffed > base * 1.5, "{base} {buffed}");
    assert!(!kept.is_empty());
    // the bonus does not touch the random stream: the same shots land at the same time
    assert_eq!(
        kept.iter().map(|h| frames(0., h.0)).collect::<Vec<_>>(),
        dropped.iter().map(|h| frames(0., h.0)).collect::<Vec<_>>()
    );
    // every shot loses the same share, its scale of the bonus
    let lost: Vec<f64> = kept.iter().zip(&dropped).map(|(k, d)| k.1 - d.1).collect();
    assert!(lost[0] > 0.1 * kept[0].1, "{kept:?} {dropped:?}");
    assert!(
        lost.iter().all(|l| (l - lost[0]).abs() < 1e-6 * lost[0]),
        "{kept:?} {dropped:?}"
    );
}

/// Logos' attacks so far, and the battle random values taken at the one being probed.
#[derive(Debug, Default)]
struct Probe {
    attacks: usize,
    seen: Option<Vec<f64>>,
}

/// How many battle random values Logos' attack number `n` (from 0) takes: one run reads the stream just before his
/// own attack hooks, a second identical run just after them.
fn logos_attack_draws(n: usize) -> usize {
    let runs = [true, false].map(|before| {
        let mut b = logos(0);
        b.content_mut().insert(Probe::default());
        let priority = if before { 1 } else { -1 };
        b.hooks_mut()
            .on_attack
            .on(priority, false, move |b, i, _, _, _| {
                let probe = b.content_mut().get_or_default::<Probe>();
                if i != 0 || probe.seen.is_some() {
                    return;
                }
                probe.attacks += 1;
                if probe.attacks == n + 1 {
                    let seen = (0..if before { 16 } else { 1 })
                        .map(|_| b.rng_draw())
                        .collect();
                    b.content_mut().get_or_default::<Probe>().seen = Some(seen);
                }
            });
        for _ in 0..40 * 30 {
            if b.content().get::<Probe>().unwrap().seen.is_some() {
                break;
            }
            step(&mut b, 1);
        }
        b.content()
            .get::<Probe>()
            .unwrap()
            .seen
            .clone()
            .expect("the attack")
    });
    runs[0]
        .iter()
        .position(|&v| v == runs[1][0])
        .unwrap_or_else(|| panic!("{runs:?}"))
}

// The talent draws from the battle's random stream in this order: the dice on the attack, then for its
// one shot the target, the launch point (one of 6) and the birth delay. One value when the dice fails,
// four when it fires.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_talent_draws_dice_target_mount_and_birth() {
    let draws: Vec<usize> = (0..6).map(logos_attack_draws).collect();
    assert!(draws.contains(&1) && draws.contains(&4), "{draws:?}");
    assert!(draws.iter().all(|&d| d == 1 || d == 4), "{draws:?}");
}

// The execution checks the enemy after the blow: one that lives on brings neither the talent nor the
// splash.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_execution_splashes_only_on_a_kill() {
    let mut b = logos(0);
    let js = enemies(&b);
    let (spared, other) = (js[0], js[1]);
    b.actor_mut(other).set_position((6., 9.));
    first_spell(&mut b, 0, "skchr_logos_1");
    step(&mut b, 5);
    // too tough for the execution's blow to finish it
    b.actor_mut(spared)
        .put(Buff::new("test:tough", json!({"dmgTakenMul": 1e-9})));
    let hp = b.actors()[spared].hp();
    b.lose_hp(spared, hp - 50., None, &[]);
    step(&mut b, 60);
    assert!(b.actors()[spared].alive);
    assert!(first_hit(&b, spared, "execute").is_some());
    assert_eq!(first_hit(&b, other, "logosPerish"), None);
}

/// Frames from unit 0's attacks to their first hits, with the tiles in between, for up to three attacks.
fn attack_flights(id: &str, skill: usize, open: bool) -> Vec<(i64, f64)> {
    #[derive(Debug, Default)]
    struct Flights {
        sent: Option<(f64, f64)>,
        landed: Option<f64>,
        done: Vec<(i64, f64)>,
    }
    let mut b = crate::spell_field::field(id, skill);
    if open {
        crate::spell_field::cast(&mut b);
    }
    b.content_mut().insert(Flights::default());
    b.hooks_mut().on_attack.on(0, false, move |b, i, targets, skill, _| {
        if i == 0 && !targets.is_empty() && skill == open {
            let ((x, y), (ex, ey)) = (b.actors()[0].position(), b.actors()[targets[0]].position());
            let sent = (b.time(), (ex - x).hypot(ey - y));
            let f = b.content_mut().get_mut::<Flights>().unwrap();
            // A hit without a projectile lands before the attack is reported.
            if f.landed == Some(sent.0) {
                f.done.push((0, sent.1));
            } else {
                f.sent.get_or_insert(sent);
            }
        }
    });
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
        if d.source == Some(0) && d.is_attack() && !d.off_target {
            let now = b.time();
            let f = b.content_mut().get_mut::<Flights>().unwrap();
            if let Some((at, reach)) = f.sent.take() {
                f.done.push((frames(at, now), reach));
                f.landed = None;
            } else {
                f.landed = Some(now);
            }
        }
    });
    for _ in 0..900 {
        step(&mut b, 1);
        if b.content().get::<Flights>().unwrap().done.len() == 3 {
            break;
        }
    }
    let flights = b.content().get::<Flights>().unwrap().done.clone();
    assert!(!flights.is_empty(), "{id} {skill}");
    flights
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn attacks_launch_their_configured_projectiles() {
    for (id, skill, open, speed) in [
        ("chess_char_2_02_a", 0, false, 10.),
        ("chess_char_3_09_a", 0, false, 6.),
        ("char_2027_wang", 0, false, 8.),
        ("chess_char_5_23_a", 0, false, 10.),
        ("chess_char_5_18_a", 0, false, 10.),
        ("chess_char_5_18_a", 0, true, 15.),
        ("chess_char_4_02_a", 2, false, 10.),
        ("chess_char_4_02_a", 2, true, 6.),
        ("chess_char_6_08_a", 2, false, 10.),
        ("chess_char_6_02_a", 1, false, 10.),
        ("chess_char_6_02_a", 1, true, 99.),
    ] {
        for (flight, reach) in attack_flights(id, skill, open) {
            let expected = (reach * 30. / speed - 1e-9).ceil() as i64;
            assert!((flight - expected).abs() <= 1, "{id} {skill} {open}: {flight}, {reach} tiles");
        }
    }
    for id in ["char_103_angel", "char_1013_chen2"] {
        let flights = attack_flights(id, 0, false);
        assert!(flights.iter().all(|f| f.0 == 0), "{id} {flights:?}");
    }
    for (id, skill, open, wait) in [("char_172_svrash", 1, false, 0.22), ("chess_char_6_02_a", 2, true, 0.3)] {
        for (flight, _) in attack_flights(id, skill, open).into_iter().take(1) {
            assert!((flight as f64 - wait * 30.).abs() <= 1., "{id}: {flight}");
        }
    }
}
