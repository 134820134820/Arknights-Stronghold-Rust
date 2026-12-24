//! Hits, refills and landings that follow an ability's own clip or clock.
use crate::attack_field::{self, defender, op};
use crate::operator_field::{advance, cast, enemy, scenario};
use crate::summon_field::token;
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag};
use simcore_model::combat::{DamageType, Status};

#[derive(Debug, Clone)]
struct Hit {
    frame: u32,
    source: Option<usize>,
    skill: bool,
    tags: Vec<&'static str>,
    amount: f64,
}

#[derive(Debug, Default)]
struct Log(Vec<Hit>);

fn frame(b: &Battle) -> u32 {
    (b.time() * 30.).round() as u32
}

fn watch(b: &mut Battle) {
    b.content_mut().insert(Log::default());
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
        if d.kind == DamageType::Element {
            return;
        }
        let hit = Hit {
            frame: frame(b),
            source: d.source,
            skill: d.is_skill,
            tags: d.tags.clone(),
            amount: d.amount,
        };
        b.content_mut().get_or_default::<Log>().0.push(hit);
    });
}

fn hits(b: &Battle) -> &[Hit] {
    &b.content().get::<Log>().unwrap().0
}

/// The frames of unit 0's hits that `pick` accepts.
fn frames(b: &Battle, pick: impl Fn(&Hit) -> bool) -> Vec<u32> {
    let own = hits(b).iter().filter(|h| h.source == Some(0) && pick(h));
    own.map(|h| h.frame).collect()
}

fn gaps(frames: &[u32]) -> Vec<u32> {
    frames.windows(2).map(|w| w[1] - w[0]).collect()
}

fn stun(b: &mut Battle, target: usize, seconds: f64) {
    let j = enemy(b);
    assert!(b.status(j, target, Status::Stun, seconds));
}

fn neighbour(spec: &mut Value, chess: &str, row: i32, col: i32) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    units.push(json!({"uid":2,"kind":"chess","chessId":chess,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
}

fn haak(skill: usize) -> Battle {
    let mut b = scenario("char_225_haak", skill, 1, None, 20, |spec| {
        neighbour(spec, "chess_char_1_10_a", 9, 7);
    });
    watch(&mut b);
    cast(&mut b);
    b
}

fn step_healed(b: &mut Battle, frames: usize) {
    for _ in 0..frames {
        support::step(b).unwrap();
        b.heal(1, 1, 1e6, true);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aak_fires_fifteen_shots_one_frame_apart_and_the_drug_follows() {
    for skill in [1, 2] {
        let mut b = haak(skill);
        let boosted = |b: &Battle| {
            [0, 1].map(|j| b.actors()[j].buffs().iter().any(|x| x.key.starts_with("haak:s")))
        };
        while frames(&b, |_| true).len() < 15 {
            step_healed(&mut b, 1);
            assert_eq!(boosted(&b), [false; 2]);
            assert!(b.time() < 10.);
        }
        assert_eq!(gaps(&frames(&b, |_| true)), [1; 14]);
        step_healed(&mut b, 12);
        assert_eq!(boosted(&b), [true; 2]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aak_stunned_mid_volley_fires_no_more_and_gives_no_drug() {
    let mut b = haak(2);
    while frames(&b, |_| true).len() < 5 {
        step_healed(&mut b, 1);
    }
    stun(&mut b, 0, 2.);
    step_healed(&mut b, 60);
    assert_eq!(frames(&b, |_| true).len(), 5);
    assert!(b.actors()[1].buffs().iter().all(|x| !x.key.starts_with("haak:s")));
}

fn crawler() -> (Battle, usize) {
    let mut b = attack_field::field(
        vec![
            op("chess_char_3_21_b", 1, 6),
            token("token_10041_cathy_catsld", 7),
            defender(8),
        ],
        10,
        1,
    );
    attack_field::step(&mut b, 50);
    let patients = [0, 2].map(|j| (shield(&b, j) > 0.).then_some(j));
    let patient = patients.into_iter().flatten().next().unwrap();
    (b, patient)
}

fn shield(b: &Battle, j: usize) -> f64 {
    let buffs = b.actors()[j].buffs();
    buffs.iter().find(|x| x.key == "cathy:shield").map_or(0., |x| x.absorption())
}

fn strike(b: &mut Battle, target: usize, amount: f64) {
    let source = enemy(b);
    b.deal_damage(target, DamageEvent::new(Some(source), DamageType::True, amount));
}

/// The frames, counted from now, on which the patient's shield grows.
fn refills(b: &mut Battle, patient: usize, frames: u32) -> Vec<u32> {
    let mut out = vec![];
    for f in 1..=frames {
        let before = shield(b, patient);
        support::step(b).unwrap();
        if shield(b, patient) > before {
            out.push(f);
        }
    }
    out
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn catherine_crawler_refills_six_seconds_after_the_latest_hit() {
    for offset in [0, 7, 19] {
        for amount in [300., 1500.] {
            let (mut b, patient) = crawler();
            attack_field::step(&mut b, 40);
            strike(&mut b, patient, 200.);
            attack_field::step(&mut b, 100 + offset);
            strike(&mut b, patient, amount);
            let found = refills(&mut b, patient, 215);
            assert!((180..=181).contains(&found[0]), "{offset} {amount}: {found:?}");
            assert_eq!(found[1] - found[0], 30);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn catherine_second_skill_refills_at_once_and_every_second_through_hits() {
    let (mut b, patient) = crawler();
    attack_field::step(&mut b, 40);
    let left = shield(&b, patient);
    strike(&mut b, patient, left + 1.);
    attack_field::step(&mut b, 11);
    attack_field::cast(&mut b);
    crate::cast_field::open(&mut b);
    let mut found = refills(&mut b, patient, 40);
    assert!(found[0] <= 3, "{found:?}");
    strike(&mut b, patient, 100.);
    found.extend(refills(&mut b, patient, 40).iter().map(|f| f + 40));
    assert_eq!(gaps(&found), [30, 30]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_third_skill_cuts_from_one_point_four_seconds_and_bursts_at_nine() {
    let mut b = scenario("char_017_huang", 2, 1, None, 30, |_| {});
    cast(&mut b);
    crate::cast_field::open(&mut b);
    watch(&mut b);
    let start = frame(&b);
    advance(&mut b, 330);
    let found: Vec<u32> = frames(&b, |h| h.skill).iter().map(|f| f + 1 - start).collect();
    assert_eq!(found, [42, 72, 102, 132, 162, 192, 222, 252, 270]);
}

/// Frames from the end of the skill to the first normal attack.
fn angelina_lands(skill: usize, stunned: bool) -> u32 {
    let mut b = scenario("char_1015_aglna2", skill, 1, None, 80, |_| {});
    if !b.actors()[0].active {
        cast(&mut b);
        crate::cast_field::open(&mut b);
    }
    advance(&mut b, 100);
    // Leave no cooldown to hide the landing.
    b.actor_mut(0).reset_attack_cooldown();
    b.end_skill(0);
    watch(&mut b);
    let end = frame(&b);
    if stunned {
        advance(&mut b, 5);
        stun(&mut b, 0, 0.2);
    }
    advance(&mut b, 80);
    frames(&b, |h| !h.skill)[0] - end
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_lands_for_a_second_before_attacking_after_each_skill() {
    for skill in 0..3 {
        let first = angelina_lands(skill, false);
        // The clip, the wind-up of a fresh attack and the shot's flight.
        assert!((43..=47).contains(&first), "{skill}: {first}");
        // A stun cuts the clip short.
        assert!(angelina_lands(skill, true) < first);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necrass_stunned_mid_swing_swallows_a_skeleton_at_once_and_spends_the_swing() {
    let skeletons = |b: &Battle| {
        let all = b.actors().iter();
        all.filter(|a| a.alive && a.key() == "token_10043_necras_skeltn").count()
    };
    // The first swing runs from frame 24 to 72 and strikes on 42.
    for (at, crowns) in [(30, 0), (50, 1)] {
        let mut b = scenario("char_450_necras", 2, 5, None, 20, |_| {});
        let enemies: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
        for &j in &enemies[..4] {
            b.deal_damage(j, DamageEvent::new(Some(0), DamageType::True, 200_000.));
        }
        advance(&mut b, 30);
        assert_eq!(skeletons(&b), 3);
        cast(&mut b);
        watch(&mut b);
        let hit = |b: &Battle| frames(b, |h| h.tags.contains(&"necras:s3")).len();
        advance(&mut b, at);
        assert_eq!((skeletons(&b), hit(&b)), (3, crowns));
        let j = enemies[4];
        assert!(b.status(j, 0, Status::Stun, 2.));
        advance(&mut b, 1);
        assert_eq!(skeletons(&b), 2, "{at}");
        advance(&mut b, 60);
        assert_eq!((skeletons(&b), hit(&b)), (2, crowns));
        assert!(b.actors()[0].active);
        // The second swing follows the stun and is the last.
        advance(&mut b, 48);
        assert_eq!((skeletons(&b), hit(&b)), (1, crowns + 1));
        advance(&mut b, 3);
        assert!(!b.actors()[0].active);
    }
}

/// Executor's double attacks: frames between the two shots.
fn executor_pairs(skill: usize, active: bool, aspd: f64) -> Vec<u32> {
    let mut b = scenario("char_1032_excu2", skill, 1, None, 20, |_| {});
    b.actor_mut(0).put(Buff::new("test:aspd", json!({ "aspd": aspd })));
    if active {
        cast(&mut b);
        crate::cast_field::open(&mut b);
    }
    watch(&mut b);
    for _ in 0..900 {
        support::step(&mut b).unwrap();
        if active != b.actors()[0].active {
            break;
        }
    }
    let shots = frames(&b, |h| !h.tags.contains(&"verdict"));
    let mut pairs: Vec<u32> = gaps(&shots).into_iter().filter(|&g| g < 10).collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn executor_second_shot_follows_each_clip_and_the_attack_speed() {
    assert_eq!(executor_pairs(2, false, 0.), [2]);
    assert_eq!(executor_pairs(0, true, 0.), [2]);
    assert_eq!(executor_pairs(1, true, 0.), [4]);
    // S3 attacks every 1.8 s and its 1.63 s clip stretches with it.
    assert_eq!(executor_pairs(2, true, 0.), [4]);
    // The clip plays twice as fast.
    assert_eq!(executor_pairs(1, true, 100.), [2]);
}

/// Executor's third skill down to its last bullet: the frame that spent it and the one that closed the skill.
fn executor_last_bullet() -> (Battle, u32, u32) {
    let mut b = scenario("char_1032_excu2", 2, 2, None, 20, |_| {});
    cast(&mut b);
    crate::cast_field::open(&mut b);
    advance(&mut b, 30);
    b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - 1, None);
    watch(&mut b);
    let mut last = 0;
    while b.actors()[0].active {
        support::step(&mut b).unwrap();
        if last == 0 && b.actors()[0].skill_rounds() == 0 {
            last = frame(&b);
        }
        assert!(b.time() < 20.);
    }
    let end = frame(&b);
    (b, last, end)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn executor_final_verdict_falls_in_the_ending_clip() {
    let verdicts = |b: &Battle| frames(b, |h| h.tags.contains(&"verdict"));
    let (mut b, last, end) = executor_last_bullet();
    assert!(end - last >= 30, "{last} {end}");
    assert!(verdicts(&b).is_empty());
    let atk = b.actors()[0].attack();
    advance(&mut b, 32);
    assert_eq!(verdicts(&b), [end + 12; 2]);
    let amounts = hits(&b).iter().filter(|h| h.tags.contains(&"verdict"));
    assert!(amounts.into_iter().all(|h| h.amount > atk * 1.5));
    assert!(b.actors()[0].attack() * 2.5 < atk);
    // The default attack goes on afterwards.
    advance(&mut b, 45);
    assert!(frames(&b, |h| !h.skill).iter().any(|&f| f > end + 12));

    // A stun inside the clip takes the verdict away; one before it only delays it.
    let (mut b, _, _) = executor_last_bullet();
    advance(&mut b, 5);
    stun(&mut b, 0, 1.);
    advance(&mut b, 90);
    assert!(verdicts(&b).is_empty());
}

/// Jackie's second skill with every melee hit dodged, struck on frames 0 and 6.
fn jackie(stunned: bool) -> (Vec<u32>, f64) {
    let mut b = scenario("chess_char_1_12_b", 1, 1, None, 20, |_| {});
    let dodge = Buff::new("test:dodge", json!({"dodgePhys": 1.}));
    b.actor_mut(0).put(dodge);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    advance(&mut b, 10);
    watch(&mut b);
    let start = frame(&b);
    let j = enemy(&b);
    let strike = |b: &mut Battle| {
        b.deal_damage(0, DamageEvent::new(Some(j), DamageType::Phys, 100.));
    };
    strike(&mut b);
    let interval = b.actors()[0].interval();
    assert!(frames(&b, |_| true).is_empty());
    advance(&mut b, 6);
    strike(&mut b);
    if stunned {
        stun(&mut b, 0, 0.5);
    }
    advance(&mut b, 60);
    let found = frames(&b, |h| h.tags.contains(&"jaksel:counter"));
    (found.iter().map(|f| f - start).collect(), interval)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jackie_counters_on_the_clip_event_one_counter_at_a_time() {
    let (found, interval) = jackie(false);
    // The strike stands half way through a clip that plays over the attack interval.
    let half = (interval * 15.).floor() as u32 + 1;
    assert_eq!(found, [half]);
    assert!(jackie(true).0.is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mostima_time_lock_damages_with_its_stun_and_then_every_second() {
    let mut b = scenario("char_213_mostma", 1, 1, None, 20, |_| {});
    cast(&mut b);
    watch(&mut b);
    let j = enemy(&b);
    let mut stunned = None;
    for _ in 0..200 {
        let now = frame(&b);
        support::step(&mut b).unwrap();
        if stunned.is_none() && b.actors()[j].flag(Flag::Stun) {
            stunned = Some(now);
        }
    }
    let ticks = frames(&b, |h| h.tags.contains(&"timeLock"));
    assert_eq!(Some(ticks[0]), stunned);
    // One a second through the skill's six, the last with less than a second to go.
    assert_eq!(b.actors()[0].skill_definition().unwrap().duration, 6.);
    assert_eq!(gaps(&ticks), [30; 5]);
}

/// SilverAsh (Alter) S1 with a 29-cost sniper and a 31-cost caster waiting; returns which card his skill cut.
fn silverash_cuts(raise: Option<f64>) -> usize {
    let units = vec![
        op("chess_char_5_08_b", 0, 6),
        op("chess_char_3_17_a", 0, 4),
        op("chess_char_4_24_a", 0, 3),
    ];
    let mut b = attack_field::field(units, 9, 1);
    for j in [1, 2] {
        attack_field::exit(&mut b, j, true);
    }
    let cost = |b: &Battle, j: usize| b.actors()[j].redeployment_cost();
    // His talent already cut the cheaper card once.
    if let Some(raise) = raise {
        b.actor_mut(1).set_card_cost_override(raise);
    }
    let before = [cost(&b, 1), cost(&b, 2)];
    assert_eq!(before[0] < before[1], raise.is_none(), "{before:?}");
    cast(&mut b);
    advance(&mut b, 60);
    let cut = [1, 2].map(|j| cost(&b, j) < before[j - 1]);
    assert_ne!(cut[0], cut[1], "{cut:?}");
    if cut[0] { 1 } else { 2 }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_picks_the_nearest_card_by_its_current_cost() {
    assert_eq!(silverash_cuts(None), 1);
    assert_eq!(silverash_cuts(Some(45.)), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vigil_gift_heals_the_wolves_as_their_next_attack_lands() {
    let mut b = scenario("chess_char_3_14_b", 1, 1, None, 0, |_| {});
    watch(&mut b);
    let wolf = |b: &Battle| {
        let key = "token_10028_vigil_wolf";
        b.actors().iter().position(|a| a.key() == key && a.is_alive())
    };
    while wolf(&b).is_none_or(|w| b.actors()[w].blocked_enemies().is_empty()) {
        advance(&mut b, 1);
        assert!(b.time() < 10.);
    }
    let w = wolf(&b).unwrap();
    let max = b.actors()[w].max_hp();
    let lost = DamageEvent::new(None, DamageType::True, max * 0.5);
    b.deal_damage(w, lost);
    assert_eq!(b.actors()[w].hp(), max * 0.5);
    let landed = |b: &Battle| hits(b).iter().filter(|h| h.source == Some(w)).count();
    cast(&mut b);
    let ratio = |b: &Battle| b.actors()[w].hp() / max;
    let mut healed = Vec::new();
    for _ in 0..3 {
        let (before, waiting) = (landed(&b), ratio(&b));
        while landed(&b) == before {
            assert_eq!(ratio(&b), waiting);
            advance(&mut b, 1);
            assert!(b.time() < 20.);
        }
        healed.push(((ratio(&b) - waiting) * 100.).round());
    }
    assert_eq!(healed, [15., 0., 0.]);
}
