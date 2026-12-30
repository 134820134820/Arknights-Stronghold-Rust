//! Hits, refills and landings that follow an ability's own clip or clock.
use simcore_engine::engine::{Cadence, First};
use crate::attack_field::{self, defender, op};
use crate::operator_field::{advance, cast, enemy, scenario};
use crate::summon_field::token;
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, DamagePath, Flag};
use simcore_model::combat::{DamageType, Status};

#[derive(Debug, Clone)]
struct Hit {
    frame: u32,
    source: Option<usize>,
    skill: bool,
    attack_type: AttackType,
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
            attack_type: d.attack_type,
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
        #[derive(Debug)]
        struct Launch(u32);
        b.hooks_mut().on_skill_spell.on(0, false, |b, i, _| {
            if i == 0 {
                let tick = b.tick;
                b.content_mut().insert(Launch(tick));
            }
        });
        while frames(&b, |_| true).len() < 15 {
            step_healed(&mut b, 1);
            let count = frames(&b, |_| true).len();
            if count > 0 {
                assert!(b.tick > b.content().get::<Launch>().unwrap().0 + 1);
            }
            assert_eq!(boosted(&b), [false, count == 15]);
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
    // The sixth and seventh bullets were already in flight.
    assert_eq!(frames(&b, |_| true).len(), 7);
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
    b.deal_damage(target, crate::support::ordinary_damage(Some(source), DamageType::True, amount));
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
            b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 200_000.));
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
fn jackie(control: Option<Status>) -> (Vec<u32>, f64) {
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
        b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::Phys, 100.));
    };
    strike(&mut b);
    let interval = b.actors()[0].interval();
    assert!(frames(&b, |_| true).is_empty());
    advance(&mut b, 6);
    strike(&mut b);
    if let Some(status) = control {
        assert!(b.status(j, 0, status, 0.5));
    }
    advance(&mut b, 60);
    let found = frames(&b, |h| h.tags.contains(&"jaksel:counter"));
    (found.iter().map(|f| f - start).collect(), interval)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jackie_counters_on_the_clip_event_one_counter_at_a_time() {
    let (found, interval) = jackie(None);
    let half = (interval * 15.).floor() as u32 + 1;
    assert_eq!(found, [half]);
    assert_eq!(jackie(Some(Status::Disarm)).0, [half]);
    assert_eq!(jackie(Some(Status::Stun)).0, [(interval * 30.).round() as u32]);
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
    let lost = crate::support::ordinary_damage(None, DamageType::True, max * 0.5);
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn branch_first_quake_selects_at_release_and_can_be_interrupted() {
    for interrupt in [false, true] {
        let mut b = scenario("chess_char_1_01_a", 1, 1, None, 45, |s| {
            s["routes"][0]["start"] = json!([9, 10]);
        });
        let j = enemy(&b);
        cast(&mut b);
        advance(&mut b, 6);
        assert!(b.actors()[0].active);
        let (x, y) = b.actors()[0].position();
        b.reposition_enemy(j, (x + 1., y));
        if interrupt {
            stun(&mut b, 0, 1.);
        }
        advance(&mut b, 10);
        assert!(
            b.actors()[j]
                .buffs()
                .iter()
                .find(|f| f.key.starts_with("tremble"))
                .is_none()
        );
        advance(&mut b, 7);
        assert_eq!(
            b.actors()[j]
                .buffs()
                .iter()
                .any(|f| f.key.starts_with("tremble")),
            !interrupt
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn amiya_first_skill_waits_for_skill_begin() {
    for (dir, frames) in [("RIGHT", 5), ("UP", 7)] {
        let mut b = scenario("chess_char_5_26_a", 0, 1, None, 20, |s| {
            s["players"][0]["units"][0]["dir"] = json!(dir);
        });
        cast(&mut b);
        advance(&mut b, frames);
        assert!(!b.actors()[0].active);
        advance(&mut b, 1);
        assert!(b.actors()[0].active);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_recast_selects_twice_and_refreshes_stun() {
    let mut b = scenario("char_1028_texas2", 2, 2, None, 65, |_| {});
    let j = enemy(&b);
    let k = j + 1;
    watch(&mut b);
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    advance(&mut b, 16);
    assert!(frames(&b, |h| h.tags.contains(&"burst")).is_empty());
    advance(&mut b, 5);
    assert!(b.actors()[k].flag(Flag::Stun));
    b.end_status(k, Status::Stun, 0);
    advance(&mut b, 6);
    assert!(b.actors()[k].flag(Flag::Stun));
    assert_eq!(gaps(&frames(&b, |h| h.tags.contains(&"burst"))), [6]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_storm_locks_before_the_burst_and_starts_duration_after_it() {
    let mut b = scenario("char_1028_texas2", 1, 2, None, 65, |_| {});
    let j = enemy(&b);
    let k = j + 1;
    watch(&mut b);
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    advance(&mut b, 4);
    assert!(frames(&b, |h| h.tags.contains(&"burst")).is_empty());
    b.actor_mut(k).set_position((12., 1.));
    advance(&mut b, 4);
    assert_eq!(frames(&b, |h| h.tags.contains(&"burst")).len(), 1);
    assert!(b.actors()[0].time_left() > b.actors()[0].skill_definition().unwrap().duration - 0.15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn poca_binds_when_each_harpoon_reaches_its_target() {
    let mut b = scenario("char_197_poca", 2, 2, None, 35, |s| {
        s["routes"][0]["start"] = json!([9, 9]);
    });
    let j = enemy(&b);
    let (x, y) = b.actors()[0].position();
    b.actor_mut(j + 1).set_position((x + 4.1, y));
    cast(&mut b);
    crate::cast_field::open(&mut b);
    advance(&mut b, 19);
    assert!(b.actors()[j].buff("bind:1").is_none(), "already bound");
    advance(&mut b, 8);
    assert!(b.actors()[j].buff("bind:1").is_some());
    assert!(b.actors()[j + 1].buff("bind:1").is_none());
    advance(&mut b, 6);
    assert!(b.actors()[j + 1].buff("bind:1").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_drizzle_ticks_are_buff_damage() {
    let mut b = scenario("char_1028_texas2", 0, 1, None, 20, |_| {});
    watch(&mut b);
    advance(&mut b, 150);
    let tick = hits(&b).iter().find(|h| h.tags.contains(&"dot")).unwrap();
    assert_eq!(tick.attack_type, AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_first_sword_waits_for_trigger_birth_and_flight() {
    let mut b = scenario("char_1028_texas2", 2, 2, None, 65, |_| {});
    watch(&mut b);
    b.deal_damage(enemy(&b), crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    advance(&mut b, 70);
    let burst = frames(&b, |h| h.tags.contains(&"burst"));
    let rain = frames(&b, |h| h.tags.contains(&"swordRain"));
    for hit in hits(&b).iter().filter(|h| h.tags.contains(&"burst") || h.tags.contains(&"swordRain")) {
        assert_eq!(hit.attack_type, AttackType::Normal);
    }
    assert_eq!(burst.len(), 2, "{:?}", hits(&b));
    assert!(
        (15..=24).contains(&(rain[0] - burst[1])),
        "{burst:?} {rain:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_burn_starts_six_frames_after_each_application() {
    let mut b = scenario("char_1020_reed2", 2, 2, None, 25, |s| {
        s["routes"][0]["start"] = json!([9, 12])
    });
    cast(&mut b);
    advance(&mut b, 20);
    watch(&mut b);
    let j = enemy(&b);
    b.actor_mut(0).set_attack_timing(10., None);
    for t in [j, j + 1] {
        let mut hit = b.unit_attack(0).damage(DamageType::Arts, 50., DamagePath::Ranged, AttackType::Normal);
        hit.is_skill = true;
        b.deal_damage(t, hit);
        advance(&mut b, 3);
    }
    advance(&mut b, 4);
    let dots = frames(&b, |h| h.tags.contains(&"scorch"));
    assert_eq!(dots, [50, 53]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn target_clocks_follow_entry_leave_and_return() {
    let mut b = scenario("char_1044_hsgma2", 1, 2, None, 20, |_| {});
    let j = enemy(&b);
    let mut clocks = simcore_engine::engine::ContactClocks::default();
    let mut pulse = |b: &Battle, targets: Vec<usize>| {
        clocks.due(b, &targets, Cadence::new(1., First::After(0.5)))
    };
    assert!(pulse(&b, vec![j]).is_empty());
    advance(&mut b, 10);
    assert!(pulse(&b, vec![j, j + 1]).is_empty());
    advance(&mut b, 5);
    assert_eq!(pulse(&b, vec![j, j + 1]), [j]);
    assert!(pulse(&b, vec![j]).is_empty());
    advance(&mut b, 10);
    assert!(pulse(&b, vec![j, j + 1]).is_empty());
    advance(&mut b, 15);
    assert_eq!(pulse(&b, vec![j, j + 1]), [j + 1]);
    advance(&mut b, 5);
    assert_eq!(pulse(&b, vec![j, j + 1]), [j]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shield_pulses_on_enter_and_reentry() {
    let mut b = scenario("char_1044_hsgma2", 1, 2, None, 20, |_| {});
    let j = enemy(&b);
    let (x, y) = b.actors()[0].position();
    b.actor_mut(j + 1).set_position((x + 4., y));
    watch(&mut b);
    let pulses = |b: &Battle| frames(b, |h| h.tags.contains(&"hsgma2:shield"));
    for _ in 0..520 {
        advance(&mut b, 1);
        if !pulses(&b).is_empty() {
            break;
        }
    }
    let first = pulses(&b)[0];
    for dx in [4., 1.2, 4., 1.2] {
        b.actor_mut(j + 1).set_position((x + dx, y));
        advance(&mut b, 2);
    }
    assert_eq!(pulses(&b), [first, first + 3, first + 7]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wolf_drone_aura_hits_on_contact() {
    let mut b = scenario("chess_char_6_06_a", 2, 1, None, 30, |_| {});
    let j = enemy(&b);
    watch(&mut b);
    cast(&mut b);
    for _ in 0..150 {
        advance(&mut b, 1);
        if b.actors()[j].buff("whitw2:slow").is_some() {
            let touched = b.tick;
            advance(&mut b, 1);
            assert_eq!(frames(&b, |h| h.tags.contains(&"dot")), [touched]);
            let pulse = hits(&b).iter().find(|h| h.tags.contains(&"dot")).unwrap();
            assert_eq!(pulse.attack_type, AttackType::Normal);
            return;
        }
    }
    panic!("no drone reached the target");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorn_bottles_activate_only_at_the_landing_site() {
    for skill in [0, 1] {
        let mut b = scenario("chess_char_6_01_a", skill, 1, None, 30, |s| {
            neighbour(s, "chess_char_1_10_a", 9, 8);
            s["routes"][0]["start"] = json!([9, 8]);
        });
        b.actor_mut(1).set_current_hp(100.);
        #[derive(Debug)]
        struct Shot(u32);
        b.hooks_mut().on_skill_spell.on(0, false, |b, i, _| {
            if i == 0 {
                let now = b.tick;
                b.content_mut().insert(Shot(now));
            }
        });
        cast(&mut b);
        let target = if skill == 0 { 1 } else { enemy(&b) };
        let key = ["thorn2:bastion:", "thorn2:rot:"][skill];
        for _ in 0..80 {
            advance(&mut b, 1);
            if b.actors()[target]
                .buffs()
                .iter()
                .any(|x| x.key.starts_with(key))
            {
                break;
            }
        }
        let gap = b.tick - b.content().get::<Shot>().unwrap().0;
        assert!((4..=8).contains(&gap), "{skill} {gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_shadow_waits_for_the_harpoon() {
    let mut b = scenario("char_1035_wisdel", 2, 1, None, 25, |s| {
        s["routes"][0]["start"] = json!([9, 9]);
    });
    #[derive(Debug)]
    struct Cast(u32);
    b.hooks_mut().on_skill_open.on(-100, false, |b, i, k| {
        if k.id == "sktok_wisdel_wward" {
            let tick = b.tick;
            b.actor_mut(i).content_mut().insert(Cast(tick));
        }
    });
    watch(&mut b);
    cast(&mut b);
    for _ in 0..360 {
        advance(&mut b, 1);
        if let Some(hit) = hits(&b).iter().find(|h| h.tags.contains(&"wisdel:shadow")) {
            let a = &b.actors()[hit.source.unwrap()];
            assert!(hit.frame > a.content().get::<Cast>().unwrap().0 + 1);
            return;
        }
    }
    panic!("no shadow shot");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_shadow_harpoon_lands_though_the_shadow_is_stunned() {
    let shot = |stunned_at: Option<u32>| {
        let mut b = scenario("char_1035_wisdel", 2, 1, None, 25, |s| {
            s["routes"][0]["start"] = json!([9, 9]);
        });
        watch(&mut b);
        cast(&mut b);
        for _ in 0..360 {
            advance(&mut b, 1);
            if let Some(hit) = hits(&b).iter().find(|h| h.tags.contains(&"wisdel:shadow")) {
                return Some((hit.frame, hit.source.unwrap()));
            }
            if stunned_at == Some(b.tick) {
                let j = enemy(&b);
                let shadows: Vec<_> = (0..b.actors().len())
                    .filter(|&i| b.actors()[i].summon_owner().is_some())
                    .collect();
                for i in shadows {
                    assert!(b.status(j, i, Status::Stun, 5.));
                }
            }
        }
        None
    };
    let (frame, source) = shot(None).unwrap();
    assert_eq!(shot(Some(frame - 2)), Some((frame, source)));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crownslayer_blast_waits_for_the_end_clip() {
    for interrupt in [false, true] {
        let mut b = scenario("char_1502_crosly", 1, 1, None, 1, |_| {});
        watch(&mut b);
        for _ in 0..600 {
            advance(&mut b, 1);
            if b.actors()[0].skill_casts() > 0 && !b.actors()[0].active {
                break;
            }
        }
        let end = b.tick;
        advance(&mut b, 9);
        if interrupt {
            stun(&mut b, 0, 1.);
        }
        advance(&mut b, 15);
        let blasts = frames(&b, |h| h.tags.contains(&"crosly:blast"));
        assert_eq!(blasts.len(), usize::from(!interrupt));
        if !interrupt {
            assert!((18..=20).contains(&(blasts[0] - end)), "{blasts:?} {end}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ling_soul_fires_after_its_own_skill_event() {
    let mut b = attack_field::field(
        vec![
            op("char_2023_ling", 1, 5),
            token("token_10020_ling_soul2", 7),
        ],
        9,
        1,
    );
    watch(&mut b);
    let start = b.tick;
    cast(&mut b);
    advance(&mut b, 35);
    let shot = hits(&b)
        .iter()
        .find(|h| h.tags.contains(&"ling:s2"))
        .unwrap();
    assert!(
        (19..=23).contains(&(shot.frame - start)),
        "{shot:?} {start}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn champagne_waits_for_the_clip_and_spaces_the_second_hit() {
    let mut b = attack_field::field(
        vec![
            op("char_1033_swire2", 1, 5),
            token("token_10031_swire2_gdtrap", 8),
        ],
        12,
        1,
    );
    let j = enemy(&b);
    b.add_dp(0, 30.);
    advance(&mut b, 100);
    watch(&mut b);
    let now = b.tick;
    let trap = b
        .actors()
        .iter()
        .position(|a| a.alive && a.key() == "token_10031_swire2_gdtrap")
        .unwrap();
    let point = b.actors()[trap].position();
    b.reposition_enemy(j, point);
    advance(&mut b, 16);
    let contacts: Vec<_> = hits(&b)
        .iter()
        .filter(|h| h.tags.contains(&"trap") && matches!(h.source, Some(n) if n == trap || n == 0))
        .map(|h| h.frame - now)
        .collect();
    assert_eq!(contacts, [6, 9]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snow_entry_is_normal_and_only_the_second_skill_pulses_are_buff_damage() {
    let mut b = scenario("chess_char_5_07_b", 1, 1, None, 20, |_| {});
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 210);
    let snow = |skill| {
        hits(&b).iter().find(|h| h.skill == skill && h.tags.contains(&"snow")).unwrap().attack_type
    };
    assert_eq!(snow(false), AttackType::Normal);
    assert_eq!(snow(true), AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snow_skill_waits_a_full_period_regardless_of_normal_progress() {
    let first = |start| {
        let mut b = scenario("chess_char_5_07_b", 2, 1, None, start, |_| {});
        let j = enemy(&b);
        let layers = |b: &Battle| b.actors()[j].buff("sbell2:snow").map(|f| f.mods().clone());
        let initial = layers(&b);
        cast(&mut b);
        for frame in 1..=120 {
            advance(&mut b, 1);
            if layers(&b) != initial {
                return frame;
            }
        }
        panic!("no snow");
    };
    let early = first(15);
    let late = first(45);
    assert_eq!(early, late);
    assert!(early > 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_bird_reveals_immediately_and_rehits_after_half_a_second() {
    let mut b = scenario("chess_char_5_08_b", 2, 1, None, 35, |s| {
        s["routes"][0]["start"] = json!([9, 11]);
    });
    let j = enemy(&b);
    cast(&mut b);
    advance(&mut b, 12);
    let (x, y) = b.actors()[0].position();
    b.reposition_enemy(j, (x + 1., y));
    advance(&mut b, 1);
    let left = |b: &Battle| {
        b.actors()[j]
            .buffs()
            .iter()
            .find(|f| f.key.starts_with("reveal"))
            .unwrap()
            .left
    };
    assert!(left(&b) > 0.94);
    advance(&mut b, 12);
    assert!(left(&b) < 0.7);
    advance(&mut b, 4);
    assert!(left(&b) > 0.9);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn burning_shell_requires_a_full_second_of_continuous_contact() {
    let gun = "enemy_10122_uacann_2";
    let mut spec = attack_field::board_spec(vec![defender(6), defender(3)], gun, 9, 1);
    spec["enemyOverrides"][gun]["stats"]["atk"] = json!(1);
    let mut b = attack_field::build_board(spec);
    #[derive(Debug, Default)]
    struct Fire(Vec<(u32, usize)>);
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, d| {
        if d.tags.contains(&"burning") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Fire>().0.push((tick, j));
        }
    });
    for _ in 0..900 {
        advance(&mut b, 1);
        if b.content().get::<Fire>().is_some() {
            break;
        }
    }
    let (first, main) = b.content().get::<Fire>().unwrap().0[0];
    advance(&mut b, 12);
    let p = b.actors()[main].position();
    b.actor_mut(1 - main).set_position(p);
    advance(&mut b, 32);
    let ticks = &b.content().get::<Fire>().unwrap().0;
    let late = ticks.iter().find(|(_, j)| *j != main).unwrap().0;
    assert!((42..=43).contains(&(late - first)), "{ticks:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn archet_sp_clock_restarts_on_the_receivers_deployment() {
    let mut b = attack_field::field(
        vec![op("chess_char_3_16_a", 0, 5), op("chess_char_1_17_a", 0, 3)],
        12,
        1,
    );
    let first = |b: &mut Battle| {
        let initial = b.actors()[1].skill_points();
        for _ in 0..210 {
            advance(b, 1);
            if b.actors()[1].skill_points() > initial {
                return b.tick;
            }
        }
        panic!("no talent SP");
    };
    let early = first(&mut b);
    attack_field::exit(&mut b, 1, true);
    advance(&mut b, 15);
    assert!(b.redeploy_operator(1, None, None));
    let start = b.tick;
    let late = first(&mut b);
    assert!(
        (late - start).abs_diff(early) <= 1,
        "{early} {start} {late}"
    );
}

fn check_sp_handover(id: &str, period: usize) {
    for first in [0, 1] {
        // The recipient deploys first, then column 4, then column 5, regardless of roster order.
        let mut units = vec![op(id, 0, 4), op(id, 0, 5), op("chess_char_1_17_a", 0, 3)];
        units.swap(0, first);
        let mut b = attack_field::field(units, 12, 1);
        advance(&mut b, 20);
        let before = b.actors()[2].skill_points();
        attack_field::exit(&mut b, first, false);
        // The second grant has spent no time ticking while the first was enabled.
        advance(&mut b, period - 1);
        assert_eq!(b.actors()[2].skill_points(), before, "first {first}");
        advance(&mut b, 1);
        assert_eq!(b.actors()[2].skill_points(), before + 1., "first {first}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn archet_waiting_tactics_starts_its_period_when_it_takes_over() {
    check_sp_handover("chess_char_3_16_a", 75);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_waiting_reprimand_starts_its_period_when_it_takes_over() {
    check_sp_handover("char_010_chen", 120);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_sp_clock_restarts_on_the_receivers_deployment() {
    let mut b = attack_field::field(
        vec![op("char_010_chen", 0, 5), op("chess_char_1_17_a", 0, 3)],
        12,
        1,
    );
    let first = |b: &mut Battle| {
        let initial = b.actors()[1].skill_points();
        for _ in 0..210 {
            advance(b, 1);
            if b.actors()[1].skill_points() > initial {
                return b.tick;
            }
        }
        panic!("no talent SP");
    };
    let early = first(&mut b);
    attack_field::exit(&mut b, 1, true);
    advance(&mut b, 15);
    assert!(b.redeploy_operator(1, None, None));
    let start = b.tick;
    let late = first(&mut b);
    assert!(
        (late - start).abs_diff(early) <= 1,
        "{early} {start} {late}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exusiai_radio_bombs_take_nine_frames_to_land() {
    let mut b = scenario("char_1041_angel2", 2, 1, None, 35, |_| {});
    watch(&mut b);
    let now = b.tick;
    let skill = b.actors()[0].skill_definition().unwrap().clone();
    for _ in 0..60 {
        b.emit_ammo_used(0, 1, &skill);
    }
    advance(&mut b, 10);
    assert_eq!(frames(&b, |h| h.tags.contains(&"airstrike"))[0], now + 9);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exusiai_delivery_uses_a_separate_attack_and_flight() {
    let hits_at = |distance: f64| {
        let mut b = scenario("char_1041_angel2", 2, 1, None, 80, |_| {});
        watch(&mut b);
        let marker = b.actors().iter()
            .position(|a| a.key() == "token_10056_angel2_target" && a.alive)
            .unwrap();
        let (x, y) = b.actors()[0].position();
        let j = enemy(&b);
        b.actor_mut(marker).set_position((x + distance, y));
        cast(&mut b);
        for _ in 0..35 {
            b.actor_mut(j).set_position((x + distance, y + 1.6));
            advance(&mut b, 1);
        }
        let shots = frames(&b, |h| h.tags.contains(&"delivery"));
        assert_eq!(shots.len(), 1);
        shots[0] - 80
    };
    let near = hits_at(1.5);
    assert!(near > 5);
    assert_eq!(hits_at(2.5) - near, 3); // One more tile at speed 10.
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_stone_waits_for_its_follower_and_activation() {
    let mut b = attack_field::build_board(attack_field::board_spec(
        vec![
            op("char_2027_wang", 0, 5),
            token("token_10064_wang_stone1", 8),
        ],
        "enemy_1007_slime",
        8,
        1,
    ));
    advance(&mut b, 8);
    let j = enemy(&b);
    let burning = |b: &Battle| b.actors()[j].buff("wang:qushi").is_some();
    assert!(!burning(&b));
    advance(&mut b, 11);
    assert!(!burning(&b));
    advance(&mut b, 8);
    assert!(burning(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_ignores_adjacent_root() {
    let mut b = attack_field::build_board(attack_field::board_spec(
        vec![op("char_2027_wang", 0, 5), token("token_10064_wang_stone1", 8)],
        "enemy_1007_slime", 8, 1,
    ));
    advance(&mut b, 8);
    let j = enemy(&b);
    let (x, y) = b.actors()[1].position();
    for _ in 0..24 {
        b.reposition_enemy(j, (x + 0.58, y));
        advance(&mut b, 1);
        assert!(b.actors()[j].buff("wang:qushi").is_none());
    }
    b.reposition_enemy(j, (x, y));
    advance(&mut b, 2);
    assert!(b.actors()[j].buff("wang:qushi").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_first_tick_and_live_host() {
    let mut b = attack_field::build_board(attack_field::board_spec(
        vec![op("char_2027_wang", 0, 5), token("token_10064_wang_stone1", 8)],
        "enemy_1007_slime", 8, 1,
    ));
    watch(&mut b);
    advance(&mut b, 27);
    let amounts = |b: &Battle| hits(b).iter().filter(|h| h.tags.contains(&"wang:qushi"))
        .map(|h| { assert_eq!(h.source, None); h.amount }).collect::<Vec<_>>();
    assert_eq!(amounts(&b).len(), 1);
    b.actor_mut(0).put(Buff::new("test:gain", json!({"atkPct": 1.})));
    advance(&mut b, 30);
    let ticks = amounts(&b);
    assert_eq!(ticks.len(), 2);
    assert!(ticks[1] > ticks[0] * 1.5, "{ticks:?}");
    advance(&mut b, 180);
    assert_eq!(amounts(&b).len(), 7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas_first_kill_preserves_opening() {
    let mut b = scenario("char_1028_texas2", 2, 2, None, 65, |_| {});
    let j = enemy(&b);
    watch(&mut b);
    b.end_skill(0);
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    advance(&mut b, 20);
    let half = b.actors()[0].max_hp() * 0.5;
    b.actor_mut(0).set_current_hp(half);
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    assert_eq!(b.actors()[0].hp(), half);
    let count = |b: &Battle| frames(b, |h| h.tags.contains(&"burst")).len();
    let first = count(&b);
    assert_eq!(first, 2);
    advance(&mut b, 7);
    assert_eq!(count(&b), first + 1);
    assert!(b.actors()[0].hp() > half);
    advance(&mut b, 28);
    assert_eq!(count(&b), first + 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lessing_gains_attack_when_hit() {
    let mut b = scenario("char_4011_lessng", 0, 1, None, 20, |_| {});
    let j = enemy(&b);
    b.actor_mut(0).remove("talent:lessng:pain");
    b.deal_damage(0, DamageEvent::classified(Some(j), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert!(b.actors()[0].buff("talent:lessng:pain").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hodrer_hits_stunned_targets_harder() {
    let mut b = scenario("chess_char_4_21_b", 0, 1, None, 20, |spec| {
        spec["routes"][0]["start"] = json!([9, 9]);
    });
    let j = enemy(&b);
    watch(&mut b);
    let mut hit = DamageEvent::classified(Some(0), DamageType::Phys, 100., DamagePath::NotApplicable, AttackType::Normal);
    hit = b.unit_attack(0).bind(hit);
    b.deal_damage(j, hit.clone());
    stun(&mut b, j, 5.);
    b.deal_damage(j, hit);
    assert!(hits(&b)[1].amount > hits(&b)[0].amount);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn viviana_refreshes_candle_on_an_incoming_hit() {
    let mut b = scenario("chess_char_5_11_a", 0, 1, None, 20, |_| {});
    let j = enemy(&b);
    b.actor_mut(0).remove("talent:vvana:candle");
    b.deal_damage(0, DamageEvent::classified(Some(j), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert!(b.actors()[0].buff("talent:vvana:candle").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_scales_outgoing_physical_criticals() {
    let mut b = crate::spell_field::setup(
        support::pack(),
        Some(("chess_char_6_04_a", 1)),
        &["enemy_1007_slime"],
        4,
        |data| {
            let bb = &mut data["unit"]["units"][0][0]["definition"]["namedTalents"][0]["bb"];
            bb["prob_normal"] = json!(1.);
            bb["prob_special"] = json!(1.);
            bb["t1_atk_scale"] = json!(2.);
        },
    );
    advance(&mut b, 20);
    let j = enemy(&b);
    watch(&mut b);
    b.deal_damage(j, DamageEvent::classified(Some(0), DamageType::Phys, 100., DamagePath::NotApplicable, AttackType::Normal));
    assert_eq!(hits(&b)[0].amount, 200.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_keeps_her_hp_floor_through_a_second_lethal_hit() {
    let mut b = scenario("char_017_huang", 0, 1, None, 20, |_| {});
    let j = enemy(&b);
    let hit = DamageEvent::classified(Some(j), DamageType::True, 1e7, DamagePath::NotApplicable, AttackType::Normal);
    b.deal_damage(0, hit.clone());
    advance(&mut b, 2);
    assert!(b.actors()[0].hp() > 1.);
    b.deal_damage(0, hit);
    assert!(b.actors()[0].hp() > 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_follows_an_ordinary_hit_with_one_extra_hit() {
    let mut b = scenario("char_1015_aglna2", 2, 1, None, 20, |_| {});
    let j = enemy(&b);
    watch(&mut b);
    b.deal_damage(j, DamageEvent::classified(Some(0), DamageType::True, 10., DamagePath::NotApplicable, AttackType::Normal));
    let extras = hits(&b)
        .iter()
        .filter(|h| h.attack_type == AttackType::Addition && h.tags.contains(&"aglna2:extra"));
    assert_eq!(extras.count(), 1);
}

fn equipment_splash(b: &mut Battle, j: usize) {
    let mut d = DamageEvent::classified(Some(0), DamageType::Phys, 100., DamagePath::NotApplicable, AttackType::Splash);
    d.off_target = true;
    d.tags = vec!["item", "item:kine"];
    b.deal_damage(j, d);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lappland_only_the_funnel_silences() {
    let mut b = scenario("chess_char_6_06_a", 2, 1, None, 10, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1e8);
    });
    let j = enemy(&b);
    let mut pause = Buff::new("test:pause", Value::Null);
    pause.flags = json!({"disarm":true,"noSp":true});
    b.actor_mut(0).put(pause);
    advance(&mut b, 1350);
    assert!(b.actors()[j].is_alive());
    assert!(!b.actors()[j].flag(Flag::Silence));
    equipment_splash(&mut b, j);
    assert!(!b.actors()[j].flag(Flag::Silence));
    b.actor_mut(0).remove("test:pause");
    for _ in 0..150 {
        advance(&mut b, 1);
        if b.actors()[j].flag(Flag::Silence) { return; }
    }
    panic!("her own funnel did not silence");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_equipment_is_not_a_skill_target() {
    let mut b = scenario("char_1020_reed2", 2, 2, None, 20, |_| {});
    let j = enemy(&b);
    cast(&mut b);
    equipment_splash(&mut b, j);
    assert!(b.actors()[j].buff("reed2:diffuse").is_none());
    #[derive(Debug)]
    struct Attached;
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, d| {
        if d.source == Some(0) && d.is_attack() && d.is_skill {
            assert!(b.actors()[j].buff("reed2:diffuse").is_some());
            b.content_mut().insert(Attached);
        }
    });
    advance(&mut b, 120);
    assert!(b.content().get::<Attached>().is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshiguma_counters_and_module_use_the_hammers_penetration() {
    let mut b = scenario("char_1044_hsgma2", 0, 1, Some("uniequip_002_hsgma2"), 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(50);
        spec["players"][0]["units"][0]["items"] = json!(["chess_item_5_07_e_a"]);
    });
    let j = enemy(&b);
    cast(&mut b);
    advance(&mut b, 10);
    assert!(b.actors()[0].buff("hsgma2:karma").is_some());
    assert!(b.actors()[0].buff("hsgma2:moduleCounter").is_some());
    b.apply_palsy(Some(0), j, 1);
    #[derive(Debug, Default)]
    struct Counters(Vec<(bool, bool, f64)>);
    let counter = |d: &DamageEvent| d.tags.contains(&"counter") || d.tags.contains(&"hsgma2:astx");
    b.hooks_mut().on_damage_hit.from_unit(0, 100, false, move |_, _, _, d| {
        if counter(d) { d.amount = 100.; }
    });
    b.hooks_mut().on_damage_landing.from_unit(0, 0, false, move |b, _, _, d, amount| {
        if counter(d) {
            let seen = (d.tags.contains(&"counter"), d.tags.contains(&"module"), amount);
            b.content_mut().get_or_default::<Counters>().0.push(seen);
        }
    });
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 1.));
    let primary = b.unit_attack(0).damage(DamageType::Phys, 1., DamagePath::Melee, AttackType::Normal);
    b.deal_damage(j, primary);
    let hits = &b.content().get::<Counters>().unwrap().0;
    for channel in [(true, false), (true, true), (false, true)] {
        assert!(hits.iter().any(|&(c, m, n)| (c, m) == channel && (n - 65.).abs() < 1e-4), "{hits:?}");
    }
}
