// An enemy that changes its form has the attacks of the new one ready at once, whatever was left of the old one's
// cooldown. Every scene lets the enemy strike, changes its form while most of the interval is still to run, and times
// its next attack.
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, PushDirection};
use simcore_model::combat::{DamageType, Status};

struct Scene {
    key: &'static str,
    /// Nothing can block the enemy, and the operator stands beside its route.
    free: bool,
    /// The ground is originium.
    originium: bool,
}

const fn blocked(key: &'static str) -> Scene {
    Scene { key, free: false, originium: false }
}

const fn free(key: &'static str) -> Scene {
    Scene { free: true, ..blocked(key) }
}

const fn on_originium(key: &'static str) -> Scene {
    Scene { originium: true, ..blocked(key) }
}

fn flagged(key: &str, flags: Value) -> Buff {
    let mut buff = Buff::new(key, Value::Null);
    buff.persist = true;
    buff.flags = flags;
    buff
}

fn sturdy_buff() -> Buff {
    let mut buff = Buff::new("test:sturdy", json!({"physTakenMul": 0, "artsTakenMul": 0}));
    buff.persist = true;
    buff
}

/// The enemies of `scene`, in the order of `spawns` (seconds). Nothing takes damage but by `lose_hp`.
fn field(scene: &Scene, spawns: &[(&str, f64)]) -> (Battle, Vec<usize>) {
    let mut spec = crate::base_spec();
    spec["spawns"] = spawns
        .iter()
        .map(|(key, time)| json!({"time": time, "enemyKey": key, "count": 1, "interval": 0.5, "routeIndex": 0}))
        .collect();
    crate::apply_unit(&mut spec, if scene.free { json!({"row": 10, "col": 8}) } else { json!({}) });
    let mut data = crate::resolve(&spec);
    if scene.originium {
        data["tileTerrain"] = data["tileTerrain"].as_array().unwrap().iter().map(|_| json!("infection")).collect();
    }
    let mut b = support::build(&spec, &data).unwrap();
    loop {
        step(&mut b);
        let found: Vec<_> = (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect();
        for i in 0..b.actors().len() {
            b.actor_mut(i).put(sturdy_buff());
        }
        if found.len() == spawns.len() {
            if scene.free {
                b.actor_mut(found[0]).put(flagged("test:free", json!({"unblockable": true, "noMove": true})));
            }
            return (b, found);
        }
    }
}

fn step(b: &mut Battle) {
    support::step(b).unwrap();
}

/// Attacks made.
fn attacks(b: &Battle, i: usize) -> u32 {
    b.actors()[i].attack_count()
}

#[track_caller]
fn run_until(b: &mut Battle, seconds: u32, ready: impl Fn(&Battle) -> bool) -> u32 {
    for frame in 0..seconds * 30 {
        if ready(b) {
            return frame;
        }
        step(b);
    }
    panic!("nothing in {seconds} s");
}

/// Frames the enemy's cooldown still had to run when `change` came, just after its first strike, and those until it
/// began its next attack.
fn next_attack(scene: Scene, change: fn(&mut Battle, usize)) -> (u32, u32) {
    let (mut b, found) = field(&scene, &[(scene.key, 0.)]);
    let i = found[0];
    run_until(&mut b, 60, |b| attacks(b, i) > 0);
    let left = cooldown(&b, i);
    change(&mut b, i);
    (left, begins(&mut b, i))
}

fn cooldown(b: &Battle, i: usize) -> u32 {
    (b.actors()[i].attack_cooldown() * 30.).round() as u32
}

/// Frames until the enemy begins an attack: its cooldown is set anew.
fn begins(b: &mut Battle, i: usize) -> u32 {
    let mut before = b.actors()[i].attack_cooldown();
    for frame in 1..60 * 30 {
        step(b);
        let now = b.actors()[i].attack_cooldown();
        if now > before {
            return frame;
        }
        before = now;
    }
    panic!("{}: no attack", b.actors()[i].key());
}

/// Frames until the enemy begins its next `n` attacks, each from the one before.
fn beats(b: &mut Battle, i: usize, n: usize) -> Vec<u32> {
    let opening = usize::from(cooldown(b, i) > 0);
    let mut times = vec![0; opening];
    times.extend((opening..n).map(|_| begins(b, i)));
    times
}

fn strike(b: &mut Battle, i: usize, kind: DamageType, amount: f64) {
    b.actor_mut(i).remove("test:sturdy");
    b.deal_damage(i, crate::support::ordinary_damage(Some(0), kind, amount));
    b.actor_mut(i).put(sturdy_buff());
}

fn hurt(b: &mut Battle, i: usize) {
    b.lose_hp(i, b.actors()[i].max_hp() * 0.6, Some(0), &[]);
    strike(b, i, DamageType::True, 1.);
}

// Changed from outside: by its life falling past a mark (the skull shredder, W, the tombstone, Quintus), by its shield
// giving out (the rat king), by its first silence (the mirror), by twelve blows (the echo) or by a push (the snow child).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_new_form_attacks_at_once() {
    let silence: fn(&mut Battle, usize) = |b, i| {
        b.status(0, i, Status::Silence, 9.);
    };
    let found = [
        next_attack(blocked("enemy_1500_skulsr"), hurt),
        next_attack(blocked("enemy_1504_cqbw"), hurt),
        next_attack(blocked("enemy_2008_flking"), hurt),
        next_attack(blocked("enemy_1521_dslily"), hurt),
        next_attack(blocked("enemy_1509_mousek"), |b, i| (0..3).for_each(|_| strike(b, i, DamageType::Arts, 8000.))),
        next_attack(blocked("enemy_9011_acrefr"), silence),
        next_attack(blocked("enemy_9023_acdums"), |b, i| {
            for _ in 0..12 {
                b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1.));
            }
        }),
        next_attack(blocked("enemy_10138_xdsnow"), |b, i| {
            b.push_enemy(0, i, 3., PushDirection::Away, false);
        }),
    ];
    // Quintus and the echo change on the blow itself; the snow child waits out the 0.1 s it is off balance.
    assert_eq!(found, [(28, 2), (110, 2), (91, 2), (93, 1), (60, 2), (149, 2), (73, 1), (128, 5)]);
    // Neighbour: a wound that crosses no mark changes nothing.
    let (left, waited) = next_attack(blocked("enemy_1500_skulsr"), |b, i| {
        b.lose_hp(i, 1., Some(0), &[]);
    });
    assert_eq!(left, waited);
}

// Changed by its own attack: the one that throws the last blade or the snowball goes on to its clip's end, and the next
// comes on its heels.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_attack_that_changes_the_form_plays_out_first() {
    let beats = |key, n| {
        let (mut b, found) = field(&blocked(key), &[(key, 0.)]);
        beats(&mut b, found[0], n)
    };
    let found = [
        beats("enemy_1207_sfji", 6),
        beats("enemy_1207_sfji_2", 6),
        beats("enemy_1388_wingnt", 3),
        beats("enemy_1388_wingnt_2", 3),
    ];
    // The fourth blade's clip lasts 40 frames of the 66, the snowball's 42 of the 90; the next attack is a frame behind either.
    assert_eq!(found, [vec![0, 67, 67, 67, 41, 67], vec![0, 67, 67, 67, 41, 67], vec![0, 43, 91], vec![0, 43, 91]]);
}

/// The enemy is blocked `seconds` after the last of its `shots`, all fired free: the frames its cooldown had left then,
/// and those until its next attack.
fn after_the_last_shot(key: &'static str, shots: u32, seconds: f64) -> (u32, u32) {
    let (mut b, found) = field(&free(key), &[(key, 0.)]);
    let i = found[0];
    run_until(&mut b, 60, |b| attacks(b, i) == shots);
    for _ in 0..(seconds * 30.) as u32 {
        step(&mut b);
    }
    let left = cooldown(&b, i);
    b.actor_mut(i).remove("test:free");
    (left, begins(&mut b, i))
}

// Out of shots, the gunner and the courier go back to their close attack as soon as nobody blocks them; the sniper only
// as it begins its next attack, once the shot's cooldown has run out.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_gun_put_away_leaves_the_close_attack_ready() {
    let found = [
        after_the_last_shot("enemy_1216_cansld", 2, 1.5),
        after_the_last_shot("enemy_1219_mtrbty", 1, 1.),
        after_the_last_shot("enemy_1213_mtrsnp", 1, 1.),
    ];
    // Their intervals are 135, 81 and 90 frames; the shots were 45, 30 and 30 frames ago.
    assert_eq!(found, [(0, 3), (0, 2), (44, 45)]);
}

// The jazzman attacks from the check that finds it seen, one every 0.3 s, whatever it did before it hid.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_jazzman_attacks_as_it_is_seen_again() {
    let (mut b, found) = field(&blocked("enemy_10034_cnvsax"), &[("enemy_10034_cnvsax", 0.)]);
    let i = found[0];
    run_until(&mut b, 60, |b| attacks(b, i) == 1);
    let free = flagged("test:free", json!({"unblockable": true, "noMove": true}));
    b.actor_mut(i).put(free);
    run_until(&mut b, 1, |b| b.actors()[i].enemy_mode() == 0);
    assert!(b.actors()[i].stealthed());
    let left = cooldown(&b, i);
    b.actor_mut(i).remove("test:free");
    // Its cover gives way before the next check, nine frames after the last; the attack begins the frame after.
    assert_eq!((left, begins(&mut b, i)), (0, 10));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn infected_ground_changes_no_form() {
    let beats = |scene: Scene, n| {
        let (mut b, found) = field(&scene, &[(scene.key, 0.)]);
        let beats = beats(&mut b, found[0], n);
        assert_eq!(b.actors()[found[0]].enemy_mode(), 0);
        beats
    };
    let found = [
        beats(on_originium("enemy_1422_lrsldr"), 3),
        beats(on_originium("enemy_1427_lrnazg"), 3),
        beats(on_originium("enemy_1425_lrcmra"), 3),
        beats(blocked("enemy_1422_lrsldr"), 3),
    ];
    assert_eq!(found, [[0, 76, 76], [0, 126, 126], [0, 126, 126], [0, 91, 91]]);
}

// Back from the air, from its run or from its spin, or down for good, an enemy starts with a ready attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_form_that_ends_leaves_the_attack_ready() {
    let change = |scene: Scene, mode: usize, prepare: fn(&mut Battle, usize)| {
        let (mut b, found) = field(&scene, &[(scene.key, 0.)]);
        let i = found[0];
        run_until(&mut b, 60, |b| attacks(b, i) == 1);
        prepare(&mut b, i);
        run_until(&mut b, 60, |b| b.actors()[i].enemy_mode() == 1);
        run_until(&mut b, 70, |b| b.actors()[i].enemy_mode() == mode);
        cooldown(&b, i)
    };
    let found = [
        change(blocked("enemy_2004_balloon"), 0, |_, _| ()),
        change(blocked("enemy_10116_ymgtop"), 0, |_, _| ()),
        change(blocked("enemy_10001_trslim"), 1, hurt),
        change(free("enemy_2025_syufo"), 1, |b, i| {
            b.status(0, i, Status::Stun, 0.2);
        }),
    ];
    assert_eq!(found, [0; 4]);
}

// The avenger's rush: caught in it, it strikes its blocker at once, and again as the rush ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_rush_begins_and_ends_with_a_ready_attack() {
    let mut spec = crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": 9, "col": 4,
        "dir": "RIGHT", "items": []}]);
    spec["routes"] = json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] = json!([{"time": 0, "enemyKey": "enemy_1539_reid", "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut b = support::build(&spec, &crate::resolve(&spec)).unwrap();
    b.actor_mut(0).put(sturdy_buff());
    let reid = |b: &Battle| b.actors().iter().position(|a| a.key() == "enemy_1539_reid");
    run_until(&mut b, 60, |b| reid(b).is_some());
    let i = reid(&b).unwrap();
    b.actor_mut(i).put(sturdy_buff());
    run_until(&mut b, 60, |b| b.actors()[i].enemy_mode() == 1);
    run_until(&mut b, 60, |b| b.actors()[i].blocker().is_some());
    let caught = cooldown(&b, i);
    let before = std::cell::Cell::new(0);
    run_until(&mut b, 60, |b| {
        let rushing = b.actors()[i].enemy_mode() == 1;
        if rushing {
            before.set(cooldown(b, i));
        }
        !rushing
    });
    assert_eq!((caught, before.get(), cooldown(&b, i)), (75, 43, 75));
}

// A convict that frees the others ends their attacks and readies the next; its own liberty comes with its attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn freed_prisoners_attack_at_once() {
    let (mut b, found) =
        field(&blocked("enemy_1121_lifbos"), &[("enemy_1121_lifbos", 0.), ("enemy_1116_liprr", 8.6)]);
    let (boss, other) = (found[0], found[1]);
    let freed = |b: &Battle, i: usize| b.actors()[i].buffs().iter().any(|buff| buff.key == "ab:liberty");
    let mut before = (0, 0);
    while !freed(&b, other) {
        before = (cooldown(&b, boss), cooldown(&b, other));
        step(&mut b);
    }
    // The convict's fourth attack was to begin on this frame, and begins on the next one in the new form. The other,
    // with 81 frames still to wait, begins an attack of 60 on this one: it had made three of the four that would have
    // freed it.
    assert_eq!((before, cooldown(&b, boss), cooldown(&b, other), attacks(&b, other)), ((0, 81), 0, 60, 3));
    step(&mut b);
    assert!(cooldown(&b, boss) > 60);
}

// The wolf reborn has one attack with one cooldown, blocked or free.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_wolf_reborn_has_one_attack() {
    let (mut b, found) = field(&blocked("enemy_1535_wlfmster"), &[("enemy_1535_wlfmster", 0.)]);
    let i = found[0];
    run_until(&mut b, 60, |b| attacks(b, i) == 1);
    b.lose_hp(i, 1e9, Some(0), &[]);
    run_until(&mut b, 90, |b| b.actors()[i].enemy_mode() == 1);
    let begun = cooldown(&b, i); // its first attack, on the frame it is reborn
    let made = attacks(&b, i);
    run_until(&mut b, 60, |b| attacks(b, i) == made + 1);
    let left = cooldown(&b, i);
    b.actor_mut(i).put(flagged("test:free", json!({"unblockable": true, "noMove": true})));
    for _ in 0..10 {
        step(&mut b);
    }
    assert_eq!((begun, left, b.actors()[i].blocker(), cooldown(&b, i)), (75, 51, None, 41));
}

// Operators facing the tombstone keep their ATK and DEF, their DP recovery and their redeployment time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_tombstone_leaves_the_operators_alone() {
    let read = |key| {
        let (mut b, _) = field(&free(key), &[(key, 0.)]);
        let dp = b.available_dp(0);
        for _ in 0..90 {
            step(&mut b);
        }
        let a = &b.actors()[0];
        (a.attack(), a.defenses(), b.available_dp(0) - dp, a.buffs().iter().any(|buff| buff.key.starts_with("ab:tomb")))
    };
    let found = read("enemy_2008_flking");
    assert!(found.2 > 0. && !found.3);
    assert_eq!(found, read("enemy_1007_slime"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_headshot_that_loses_its_target_is_spent() {
    let (mut b, found) = field(&free("enemy_1219_mtrbty"), &[("enemy_1219_mtrbty", 0.)]);
    let i = found[0];
    run_until(&mut b, 60, |b| attacks(b, i) == 1);
    b.retreat(0, simcore_model::combat::DeathReason::Retreat, false, false);
    for _ in 0..60 { step(&mut b); }
    assert_eq!(b.actors()[i].enemy_mode(), 0);
}
