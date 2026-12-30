use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Attr, Battle, Buff, DeathReason};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    time: f64,
    source: Option<usize>,
    target: usize,
    amount: f64,
    attack: bool,
    skill: bool,
    /// Her ATK as it landed.
    atk: f64,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let hit = Hit {
            time: b.time(),
            source: d.source,
            target,
            amount,
            attack: d.is_attack(),
            skill: d.is_skill,
            atk: d.source.map_or(0., |i| b.actors()[i].attack()),
            tags: d.tags.to_vec(),
        };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

/// Hits of unit 0 so far.
fn hits(b: &Battle) -> Vec<Hit> {
    let all = &b.content().get::<Hits>().unwrap().0;
    all.iter().filter(|h| h.source == Some(0)).cloned().collect()
}

#[derive(Debug, Default)]
struct Shots(Vec<f64>);

/// Times of unit 0's attacks.
fn watch_shots(b: &mut Battle) {
    b.content_mut().insert(Shots::default());
    b.hooks_mut().on_attack.on(999, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            b.content_mut().get_or_default::<Shots>().0.push(now);
        }
    });
}

fn shots(b: &Battle) -> Vec<f64> {
    b.content().get::<Shots>().unwrap().0.clone()
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn bare(spec: &mut Value) {
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(0);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(0);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(10_000_000);
}

fn join(spec: &mut Value, mut unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn chess(id: &str, row: i32, col: i32) -> Value {
    json!({"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6})
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn hold_fire(b: &mut Battle) {
    b.actor_mut(0).set_attack_timing(1000., None);
}

/// Damage the enemy does to `j`.
fn strike(b: &mut Battle, j: usize, amount: f64) {
    let foe = foes(b)[0];
    b.deal_damage(j, crate::support::ordinary_damage(Some(foe), DamageType::True, amount));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_splash_takes_the_most_hated_first() {
    let mut b = scenario("chess_char_6_11_a", 0, 3, None, 20, |spec| {
        bare(spec);
        spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    });
    let all = foes(&b);
    // The one farthest from her stands nearest to the exit.
    for (j, x) in all.iter().zip([6.2, 6.6, 5.]) {
        b.reposition_enemy(*j, (x, 9.));
    }
    assert!(b.enemy_hatred(all[2]) > b.enemy_hatred(all[0]));
    cast(&mut b);
    crate::cast_field::open(&mut b);
    watch(&mut b);
    b.apply_skipped_loss(0, b.actors()[0].max_hp() * 0.5, None, &[]);
    b.heal(0, 0, 100., false);
    let struck: Vec<_> = hits(&b).iter().filter(|h| h.tags.contains(&"haruka:s2")).map(|h| h.target).collect();
    assert_eq!(struck.len(), 2, "{struck:?}");
    assert_eq!(struck[0], all[2], "{all:?} {struck:?}");
}

fn bubbled(b: &mut Battle) -> usize {
    for _ in 0..200 {
        if let Some(j) = (b.initial_roster()).find(|&j| has(b, j, "haruka:bubble")) {
            return j;
        }
        advance(b, 1);
    }
    panic!("no bubble");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_bubble_does_not_stack_with_another_shelter() {
    let mut b = scenario("chess_char_6_11_a", 0, 1, None, 20, |spec| join(spec, chess("chess_char_1_01_a", 9, 5)));
    let j = bubbled(&mut b);
    let taken = |b: &Battle| b.actors()[j].mul(Attr::PhysTakenMul);
    close(taken(&b), 0.7);
    b.lease_protect([j], 1, |_, _| Some(0.2));
    close(taken(&b), 0.7);
    b.lease_protect([j], 1, |_, _| Some(0.5));
    close(taken(&b), 0.5);
    strike(&mut b, j, 1.);
    advance(&mut b, 10);
    assert!(has(&b, j, "haruka:bubble"));
    b.lease_protect([j], 1, |_, _| None);
    close(taken(&b), 0.7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_bubble_heals_by_her_attack_as_it_breaks() {
    #[derive(Debug, Default)]
    struct Healed(Option<f64>);
    let healed = |raised: bool| {
        let mut b = scenario("chess_char_6_11_a", 0, 1, None, 20, |_| {});
        let j = bubbled(&mut b);
        hold_fire(&mut b);
        advance(&mut b, 20);
        let base = b.actors()[0].attack();
        if raised {
            b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": 1.0})));
        }
        let now = b.actors()[0].attack();
        b.apply_skipped_loss(j, b.actors()[j].max_hp() * 0.8, None, &[]);
        assert!(has(&b, j, "haruka:bubble"));
        strike(&mut b, j, 1.);
        b.hooks_mut().on_heal.observe_all(-999, false, |b, source, _, amount, opts| {
            if source == Some(0) && !opts.regen {
                let amount = *amount;
                b.content_mut().get_or_default::<Healed>().0.get_or_insert(amount);
            }
        });
        advance(&mut b, 20);
        (b.content().get::<Healed>().unwrap().0.unwrap(), now / base)
    };
    let (plain, _) = healed(false);
    let (raised, ratio) = healed(true);
    assert!(ratio > 1.5);
    close(raised / plain, ratio);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slent2_drones_save_an_ally_from_its_own_damage() {
    let mut b = scenario("chess_char_4_20_a", 2, 1, None, 20, |_| {});
    cast(&mut b);
    crate::cast_field::open(&mut b);
    advance(&mut b, 5);
    let hp = b.actors()[0].max_hp() * 2.;
    b.apply_skipped_loss(0, hp, Some(0), &[]);
    assert!(b.actors()[0].alive && has(&b, 0, "slent2:grave"), "{:?}", b.actors()[0].buffs().iter().map(|f| &f.key).collect::<Vec<_>>());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aglina_second_skill_scales_every_damage_of_hers() {
    let mut b = scenario("chess_char_4_25_a", 1, 1, None, 20, bare);
    watch(&mut b);
    let j = foes(&b)[0];
    let probe = |b: &mut Battle| {
        let before = hits(b).len();
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.));
        hits(b)[before].amount
    };
    close(probe(&mut b), 1000.);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    close(probe(&mut b), 350.);
    let before = hits(&b).len();
    advance(&mut b, 60);
    let shot = hits(&b)[before..].iter().find(|h| h.attack).unwrap().clone();
    close(shot.amount / shot.atk, 0.35);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_second_skill_carries_her_trait() {
    let mut b = scenario("chess_char_2_05_a", 1, 1, None, 20, bare);
    hold_fire(&mut b);
    watch(&mut b);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let j = foes(&b)[0];
    assert!(b.status(0, j, Status::Stun, 5.));
    advance(&mut b, 60);
    let bolts: Vec<_> = hits(&b).into_iter().filter(|h| h.tags.contains(&"snhunt")).collect();
    assert_eq!(bolts.len(), 2);
    close(bolts[1].amount / bolts[1].atk, 1.85 * 1.2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_second_skill_bolts_fly_at_ten_tiles_a_second() {
    let landed = |x: f64| {
        let mut b = scenario("chess_char_2_05_a", 1, 1, None, 20, bare);
        hold_fire(&mut b);
        let j = foes(&b)[0];
        b.reposition_enemy(j, (x, 9.));
        advance(&mut b, 1);
        watch(&mut b);
        cast(&mut b);
        let start = b.time();
        advance(&mut b, 60);
        hits(&b).iter().find(|h| h.tags.contains(&"snhunt")).unwrap().time - start
    };
    let gap = landed(9.) - landed(7.);
    assert!((gap - 0.2).abs() < 0.04, "{gap}");
}

/// Shots of 雪猎 at an enemy that never leaves, without her skill.
fn snhunt_shots(id: &str, edit: impl Fn(&mut Battle)) -> Vec<f64> {
    let mut b = scenario(id, 1, 1, None, 0, bare);
    watch_shots(&mut b);
    edit(&mut b);
    for _ in 0..900 {
        b.actor_mut(0).clear_skill_points();
        advance(&mut b, 1);
    }
    shots(&b)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_reloads_in_place_of_an_attack() {
    let gaps = |shots: &[f64]| shots.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
    // Six rounds, then a reload before each shot.
    let one = gaps(&snhunt_shots("chess_char_2_05_a", |_| {}));
    assert!(one[..5].iter().all(|g| *g < 2.), "{one:?}");
    assert!(one[5..].iter().all(|g| *g > 2.9), "{one:?}");
    // Eight rounds; the module adds a round to a reload from empty.
    let two = gaps(&snhunt_shots("chess_char_2_05_b", |_| {}));
    assert!(two[..7].iter().all(|g| *g < 2.), "{two:?}");
    assert!(two[7] > 2.9 && two[8] < 2. && two[9] > 2.9, "{two:?}");
    // Attack speed does not shorten the reload.
    let fast = gaps(&snhunt_shots("chess_char_2_05_a", |b| {
        b.actor_mut(0).put(Buff::new("test:aspd", json!({"aspd": 100.})));
    }));
    assert!(fast[..5].iter().all(|g| *g < 1.), "{fast:?}");
    assert!(fast[6] > 2.2 && fast[6] < 2.7, "{fast:?}");
}

fn ray(uid: usize, skill: usize, row: i32, col: i32) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":"chess_char_6_diy1_b","row":row,"col":col,"dir":"RIGHT","items":[],
        "skillIndex":skill,"potential":6,"diy":{"charId":"char_4117_ray","skillIndex":skill}})
}

fn beast(owner: usize, row: i32, col: i32) -> Value {
    json!({"kind":"token","tokenId":"token_10034_ray_sndbst","ownerUid":owner,"row":row,"col":col,"dir":"RIGHT","items":[]})
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_hits_harder_in_the_area_of_another_rays_beast() {
    let ratio = |other: bool| {
        let mut b = scenario("char_4117_ray", 0, 1, None, 0, |spec| {
            bare(spec);
            spec["players"][0]["units"][0] = ray(1, 0, 9, 4);
            join(spec, ray(2, 0, 3, 2));
            if other {
                join(spec, beast(2, 9, 7));
            }
        });
        watch(&mut b);
        advance(&mut b, 120);
        let hit = hits(&b).into_iter().find(|h| h.attack && !h.skill).unwrap();
        hit.amount / hit.atk
    };
    close(ratio(true) / ratio(false), 1.15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_aims_first_into_the_area_of_another_rays_beast() {
    let mut b = scenario("char_4117_ray", 0, 2, None, 0, |spec| {
        bare(spec);
        spec["players"][0]["units"][0] = ray(1, 0, 9, 4);
        join(spec, ray(2, 0, 3, 2));
        join(spec, beast(2, 9, 8));
    });
    watch(&mut b);
    advance(&mut b, 8);
    let all = foes(&b);
    // The one outside is nearer to the exit.
    b.reposition_enemy(all[0], (5., 9.));
    b.reposition_enemy(all[1], (7.5, 9.));
    advance(&mut b, 120);
    // The first shot was under way before they moved.
    assert_eq!(hits(&b)[1].target, all[1], "{:?}", hits(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_beast_returns_only_the_rounds_of_her_second_skill() {
    let mut b = scenario("char_4117_ray", 1, 1, None, 0, |spec| {
        bare(spec);
        spec["players"][0]["units"][0] = ray(1, 1, 9, 6);
        join(spec, beast(1, 9, 8));
    });
    watch_shots(&mut b);
    let mut gone = None;
    for _ in 0..1200 {
        b.actor_mut(0).clear_skill_points();
        advance(&mut b, 1);
        if gone.is_none() && b.time() > 5. && !b.actors()[1].alive {
            gone = Some(b.time());
        }
    }
    assert!(!b.actors()[0].active);
    let gone = gone.unwrap();
    // Empty by then: every shot takes a reload first.
    let after: Vec<_> = shots(&b).into_iter().filter(|t| *t > gone).collect();
    let gaps: Vec<_> = after.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.len() > 1 && gaps.iter().all(|g| *g > 2.5), "{gone} {gaps:?}");
}

fn first_skill_scale(id: &str, module: Option<&str>, skill: usize, scale: f64) {
    let mut b = scenario(id, skill, 1, module, 0, |spec| {
        bare(spec);
        spec["players"][0]["units"][0]["col"] = json!(5);
    });
    watch(&mut b);
    advance(&mut b, 8);
    let j = foes(&b)[0];
    b.reposition_enemy(j, (7., 9.));
    let own = |h: &&Hit| h.attack && h.tags.iter().all(|t| *t != "addition");
    advance(&mut b, 150);
    let plain = hits(&b).iter().filter(own).find(|h| !h.skill).unwrap().clone();
    close(plain.amount / plain.atk, 0.8);
    use simcore_engine::engine::{SpGainOptions, SpSource};
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    advance(&mut b, 200);
    let shot = hits(&b).iter().filter(own).find(|h| h.skill).unwrap().clone();
    close(shot.amount / shot.atk, scale);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lords_first_skills_hit_afar_at_full_strength() {
    first_skill_scale("char_172_svrash", None, 0, 2.25);
    first_skill_scale("chess_char_1_13_a", None, 0, 1.2);
    first_skill_scale("chess_char_4_23_a", None, 0, 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn svrash_second_skill_strikes_the_ground_in_melee() {
    const FLYER: &str = "enemy_1005_yokai";
    let struck = |id: &str, y: f64| {
        let mut b = scenario("char_172_svrash", 1, 1, None, 0, |spec| {
            spec["spawns"][0]["enemyKey"] = json!(id);
            spec["enemyOverrides"] = json!({(id):{"stats":{"atk":0,"def":0,"res":0,"maxHp":1.0e8,"moveSpeed":0.001}}});
        });
        advance(&mut b, 8);
        let j = foes(&b)[0];
        b.reposition_enemy(j, (6., y));
        cast(&mut b);
        crate::cast_field::open(&mut b);
        advance(&mut b, 30);
        watch(&mut b);
        advance(&mut b, 120);
        assert!(b.actors()[0].active);
        hits(&b).into_iter().find(|h| h.attack)
    };
    assert!(struck(FLYER, 9.).is_none());
    let side = struck("enemy_1007_slime", 10.).unwrap();
    close(side.amount / side.atk, 1.);
}

const SVRASH_MODULE: Option<&str> = Some("uniequip_002_svrash");

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn svrash_module_raises_damage_to_elites() {
    let scale = |id: &str| {
        let mut b = scenario("char_172_svrash", 2, 1, SVRASH_MODULE, 20, |spec| {
            spec["spawns"][0]["enemyKey"] = json!(id);
            spec["enemyOverrides"] = json!({(id):{"stats":{"atk":0,"def":0,"res":0,"maxHp":1.0e8,"moveSpeed":0.001}}});
        });
        watch(&mut b);
        advance(&mut b, 120);
        let hit = hits(&b).into_iter().find(|h| h.attack && !h.tags.contains(&"addition")).unwrap();
        (hit.amount / hit.atk, b.actors()[hit.target].elite_or_boss())
    };
    let (plain, elite) = (scale("enemy_1007_slime"), scale("enemy_1006_shield"));
    assert_eq!((plain.1, elite.1), (false, true));
    close(elite.0 / plain.0, 1.15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn svrash_module_shortens_redeployment_around_him() {
    let field = |module| {
        let mut b = scenario("char_172_svrash", 2, 1, module, 0, |spec| {
            for (row, col) in [(9, 5), (9, 4)] {
                join(spec, chess("chess_char_1_01_a", row, col));
            }
        });
        advance(&mut b, 10);
        b
    };
    let mul = |b: &Battle, i: usize| b.actors()[i].mul(Attr::RedeployMul);
    let plain = field(None);
    let mut b = field(SVRASH_MODULE);
    assert!((0..3).all(|i| b.actors()[i].alive), "{:?}", [0, 1, 2].map(|i| b.actors()[i].alive));
    close(mul(&b, 0) / mul(&plain, 0), 0.9);
    close(mul(&b, 1) / mul(&plain, 1), 0.9);
    close(mul(&b, 2) / mul(&plain, 2), 1.);
    b.retreat(0, DeathReason::Retreat, false, false);
    advance(&mut b, 1);
    for i in [0, 1] {
        close(mul(&b, i) / mul(&plain, i), 1.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn qiubai_second_skill_opens_its_stance_after_the_first_cut() {
    let mut b = scenario("chess_char_4_23_a", 1, 1, None, 20, bare);
    hold_fire(&mut b);
    let j = foes(&b)[0];
    watch(&mut b);
    let base = b.actors()[0].attack();
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let start = b.time();
    let (mut raised, mut lowered, mut ended) = (None, None, None);
    for _ in 0..240 {
        advance(&mut b, 1);
        hold_fire(&mut b);
        let t = b.time() - start;
        let up = b.actors()[0].attack() > base * 1.5;
        if up {
            raised.get_or_insert(t);
        } else if raised.is_some() {
            lowered.get_or_insert(t);
        }
        if !b.actors()[0].active {
            ended.get_or_insert(t);
        }
    }
    let near = |t: Option<f64>, x: f64| assert!((t.unwrap() - x).abs() < 0.08, "{raised:?} {lowered:?} {ended:?}");
    near(raised, 1.1667);
    near(lowered, 1.1667 + 4.88);
    near(ended, 1.1667 + 5.);
    let cuts: Vec<_> = hits(&b).into_iter().filter(|h| h.target == j && h.tags == ["skill"]).collect();
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    close(cuts[0].amount / base, 1.95);
    close(cuts[1].amount / base, 1.95 * 1.75);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn qiubai_second_skill_ends_when_its_first_cut_is_interrupted() {
    for (frames, goes_on) in [(22, false), (45, true)] {
        let mut b = scenario("chess_char_4_23_a", 1, 1, None, 20, bare);
        hold_fire(&mut b);
        let base = b.actors()[0].attack();
        cast(&mut b);
        crate::cast_field::open(&mut b);
        advance(&mut b, frames);
        crate::cast_field::control(&mut b);
        advance(&mut b, 2);
        assert_eq!(b.actors()[0].active, goes_on);
        advance(&mut b, 30);
        close(b.actors()[0].attack() / base, if goes_on { 1.75 } else { 1. });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slent2_samples_low_hp_before_starting_regeneration() {
    let first = |frames| {
        let mut b = scenario("chess_char_4_20_b", 0, 1, None, frames, |_| {});
        b.lose_hp(0, b.actors()[0].max_hp() * 0.8, None, &[]);
        for _ in 0..38 {
            advance(&mut b, 1);
            if has(&b, 0, "talent:slent2:regen#1") { return b.tick; }
        }
        panic!("no regeneration for HP change after {frames} frames");
    };
    let mut ticks = (21..=24).map(first).collect::<Vec<_>>();
    ticks.dedup();
    assert_eq!(ticks.len(), 2, "{ticks:?}");
    assert_eq!(ticks[1] - ticks[0], 3);
}
