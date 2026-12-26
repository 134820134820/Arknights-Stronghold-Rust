//! The pipe (enemy_9021_acduml) and the string (enemy_9022_acdumm): the frames and the reach of what they throw.
use crate::attack_field::{board_spec, build_board, defender, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use simcore_model::combat::DamageType;

const PIPE: &str = "enemy_9021_acduml";
const STRING: &str = "enemy_9022_acdumm";
const ECHO: &str = "enemy_9023_acdums";
/// The echo stands here, and the operators around it on the same row.
const AT: (f64, f64) = (8., 9.);

/// Frame, target and whether a skill dealt it.
#[derive(Debug, Default)]
struct Hits(usize, Vec<(u32, usize, bool)>);

struct Scene {
    b: Battle,
    boss: usize,
    echo: Option<usize>,
    xs: Vec<f64>,
}

/// `boss` with one echo of the form it plays to (or none), and an operator at each of `xs`.
fn scene(boss: &str, echo: bool, xs: &[f64]) -> Scene {
    let mut spec = board_spec((0..xs.len()).map(|i| defender(3 + i as i32)).collect(), boss, 10, 1);
    spec["enemyOverrides"][boss]["stats"]["atk"] = json!(1);
    spec["enemyOverrides"][ECHO] = json!({"stats":{"atk":0,"maxHp":1000000,"moveSpeed":0.001}});
    if echo {
        spec["spawns"]
            .as_array_mut()
            .unwrap()
            .push(json!({"time":0.1,"enemyKey":ECHO,"count":1,"interval":0.1,"routeIndex":0}));
    }
    let mut b = build_board(spec);
    while enemies(&b).len() < 1 + usize::from(echo) {
        step(&mut b, 1);
    }
    let ids = enemies(&b);
    b.content_mut().insert(Hits(ids[0], Vec::new()));
    b.hooks_mut().on_damage_hit.on(-1000, false, |b, target, d| {
        let tick = b.tick;
        let hits = b.content_mut().get_or_default::<Hits>();
        if d.source == Some(hits.0) {
            hits.1.push((tick, target, d.is_skill));
        }
    });
    for i in 0..xs.len() {
        b.actor_mut(i).set_no_attack(true);
    }
    // Their own attack speed is 20: with this an attack comes every 3 s or 5 s.
    let mut speed = Buff::new("test:speed", json!({"aspd": 80}));
    speed.persist = true;
    b.actor_mut(ids[0]).put(speed);
    let mut scene = Scene { b, boss: ids[0], echo: ids.get(1).copied(), xs: xs.to_vec() };
    scene.pin();
    scene
}

impl Scene {
    fn golden(&self) -> bool {
        let echo = &self.b.actors()[self.echo.unwrap()];
        echo.buffs().iter().any(|f| f.key == "boss:echoForm" && f.mods()["aspd"].as_f64() == Some(50.))
    }

    /// Everyone in place, the echo in the form the boss plays to, and no other echo.
    fn pin(&mut self) {
        for (i, &x) in self.xs.iter().enumerate() {
            self.b.actor_mut(i).set_position((x, AT.1));
        }
        for i in enemies(&self.b) {
            if i != self.boss && Some(i) != self.echo {
                self.b.lose_hp(i, 1e9, None, &[]);
            }
        }
        self.b.actor_mut(self.boss).set_position((AT.0 + 2., AT.1));
        if let Some(echo) = self.echo {
            self.b.actor_mut(echo).set_position(AT);
            while self.golden() != (self.b.actors()[self.boss].key() == STRING) {
                self.b.deal_damage(echo, DamageEvent::new(Some(0), DamageType::Arts, 1.));
            }
        }
    }

    fn step(&mut self) {
        step(&mut self.b, 1);
        self.pin();
    }

    fn hits(&mut self) -> &mut Vec<(u32, usize, bool)> {
        &mut self.b.content_mut().get_or_default::<Hits>().1
    }

    /// Run until the boss casts its next attack.
    fn cast(&mut self) -> u32 {
        let made = self.b.actors()[self.boss].attack_count();
        for _ in 0..400 {
            self.step();
            if self.b.actors()[self.boss].attack_count() > made {
                return self.b.tick;
            }
        }
        panic!("no attack");
    }

    fn slow(&mut self) {
        let mods = json!({"movePct": -0.4, "aspdPct": -0.4});
        self.b.apply_strongest(self.boss, "slowdown", 60., 0.4, mods, None);
    }

    /// Frames from its next attack to the first hit on operator 0.
    fn attack(&mut self) -> u32 {
        let cast = self.cast();
        self.hits().clear();
        while !self.hits().iter().any(|h| h.1 == 0) {
            self.step();
        }
        self.hits()[0].0 - cast
    }
}

fn frames(boss: &str, echo: bool, slowed: bool) -> u32 {
    let mut s = scene(boss, echo, &[AT.0]);
    s.attack();
    if slowed {
        s.slow();
        // the interval under way began at the old speed
        s.attack();
    }
    s.attack()
}

// Over its 3 s interval the pipe plays its 3.333333 s clip 0.9 times as long, slowed to 0.6 1.5 times: the shot
// leaves at 0.75 s, then at 1.25 s. The string's leaves at 0.5 s; slowed, 0.5 / 0.6 s, but at an operator still 0.5 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_slowdown_holds_back_every_shot_but_the_strings_at_an_operator() {
    let delay = |boss, echo| i64::from(frames(boss, echo, true)) - i64::from(frames(boss, echo, false));
    let found = [delay(PIPE, false), delay(PIPE, true), delay(STRING, true), delay(STRING, false)];
    assert_eq!(found, [15, 15, 10, 0]);
}

/// The operators the boss's next attack, or its first skill, hits.
fn reached(boss: &str, skill: bool, xs: &[f64]) -> Vec<usize> {
    let mut s = scene(boss, true, xs);
    s.cast();
    s.hits().clear();
    for _ in 0..60 * 30 {
        s.hits().retain(|h| h.2 == skill);
        if let Some(&(first, ..)) = s.hits().first() {
            let mut found: Vec<_> = s.hits().iter().filter(|h| h.0 == first).map(|h| h.1).collect();
            found.sort_unstable();
            return found;
        }
        s.step();
    }
    panic!("{boss}: no hit");
}

// A body 0.25 wide is in reach up to the radius and that: 1.6 for the string's shot, 1.8 for the pipe's.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_strings_shot_bursts_over_16_and_the_pipes_over_18() {
    let xs = [AT.0 - 1.75, AT.0 - 1.95, AT.0 - 2.2];
    let found = [(STRING, false), (STRING, true), (PIPE, false), (PIPE, true)].map(|(boss, skill)| reached(boss, skill, &xs));
    assert_eq!(found, [vec![0], vec![0], vec![0, 1], vec![0, 1]]);
}

/// Frames from the cast of the boss's first skill to its shots landing on the echo's place.
fn skill(boss: &str, slowed: bool) -> Vec<u32> {
    let mut s = scene(boss, true, &[AT.0]);
    // The first attack due once the skill points, one a second, reach 50 (25 for the string) is the skill.
    let (interval, ready) = if boss == PIPE { (90, 50.) } else { (150, 25.) };
    let mut last = 0;
    while s.b.time() + f64::from(interval) / 30. < ready + 0.1 {
        last = s.cast();
    }
    let mut due = last + interval;
    if slowed {
        s.slow();
        due = last + interval * 10 / 6;
    }
    s.hits().clear();
    for _ in 0..400 {
        s.step();
    }
    let mut found: Vec<_> = s.hits().iter().filter(|h| h.2).map(|h| h.0 - due).collect();
    found.dedup();
    found
}

// The pipe's skill is a clip of its own length: three shots from 1.533333 s, 0.25 s apart, 1 / 0.6 times as long when
// slowed. The string's leaves at 2.033333 s, slowed at 3.388889 s. Each flies two tiles, 6 frames; the frame
// of the cast and the one a shot is thrown on both count.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_skills_shots_leave_on_the_events_of_their_clips() {
    let found = [skill(PIPE, false), skill(PIPE, true), skill(STRING, false), skill(STRING, true)];
    assert_eq!(found, [vec![53, 60, 68], vec![83, 96, 108], vec![67], vec![107]]);
}
