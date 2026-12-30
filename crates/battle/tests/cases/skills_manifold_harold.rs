use crate::attack_field::exit;
use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    source: Option<usize>,
    target: usize,
    amount: f64,
    pierce: f64,
    kind: DamageType,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let hit = Hit {
            source: d.source,
            target,
            amount,
            pierce: d.def_ignore_flat,
            kind: d.kind,
            tags: d.tags.to_vec(),
        };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn hits(b: &mut Battle) -> Vec<Hit> {
    std::mem::take(&mut b.content_mut().get_mut::<Hits>().unwrap().0)
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn join(spec: &mut Value, mut unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn chess(id: &str, row: i32, col: i32) -> Value {
    json!({"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1})
}

fn token(id: &str, row: i32, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":1,"row":row,"col":col,"dir":"RIGHT","items":[]})
}

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn hurt(b: &mut Battle, i: usize, amount: f64) {
    b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::True, amount));
}

/// The skill cast and under way.
fn open(b: &mut Battle) {
    cast(b);
    while !b.actors()[0].active {
        advance(b, 1);
    }
}

fn secs(b: &mut Battle, seconds: f64) {
    let frames = (seconds / b.dt()).round() as usize;
    advance(b, frames);
}

const FLOW: &str = "token_10030_mlyss_wtrman";
const YAK: &str = "chess_char_1_06_b";

fn flows(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].alive && b.actors()[i].key() == FLOW).collect()
}

/// 缪尔赛思 on (9, 6) with her manifold on (9, 7): it copies the yak behind it if there is one, else herself.
fn manifold(skill: usize, melee: bool, enemies: usize) -> Battle {
    scenario("chess_char_6_19_b", skill, enemies, None, 20, |spec| {
        join(spec, token(FLOW, 9, 7));
        if melee {
            join(spec, chess(YAK, 11, 7));
        }
    })
}

fn park(b: &mut Battle) {
    for e in foes(b) {
        if let Some(holder) = b.actors()[e].blocker() {
            b.release_held(holder);
        }
        b.reposition_enemy(e, (2., 12.));
        flags(b, e, json!({"noMove":true}));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_ranged_manifold_splits_onto_all_five_tiles_as_the_third_skill_starts() {
    let mut b = manifold(2, false, 1);
    park(&mut b);
    secs(&mut b, 7.);
    assert_eq!(flows(&b), [1]);
    hurt(&mut b, 1, 100.);
    open(&mut b);
    advance(&mut b, 2);
    // her own tile is taken
    let mut free = vec![(8, 7), (9, 8), (10, 7)];
    free.retain(|&p| b.battlefield().can_stand_ranged(p));
    let mut on: Vec<_> = flows(&b)[1..].iter().map(|&i| b.actors()[i].tile()).collect();
    on.sort();
    assert!(!free.is_empty());
    assert_eq!(on, free);
    assert_eq!(b.actors()[1].hp(), b.actors()[1].max_hp());
    for i in flows(&b) {
        assert!(has(&b, i, "mlyss:s3"), "{i}");
    }
    secs(&mut b, 20.);
    let old = flows(&b);
    assert_eq!(old.len(), free.len() + 1);
    open(&mut b);
    secs(&mut b, 10.);
    assert_eq!(flows(&b), old);
    secs(&mut b, 17.);
    assert_eq!(flows(&b), [1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_ranged_manifold_splits_to_its_front_first() {
    let mut b = manifold(0, false, 1);
    let e = foes(&b)[0];
    b.reposition_enemy(e, (7.4, 10.));
    flags(&mut b, e, json!({"noMove":true}));
    for _ in 0..40 {
        secs(&mut b, 1.);
        if flows(&b).len() > 1 {
            break;
        }
    }
    let clone = flows(&b)[1];
    assert_eq!(b.actors()[clone].tile(), (9, 8));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_melee_manifold_stuns_what_it_blocks_exactly_as_long_as_it_blocks() {
    let mut b = manifold(2, true, 2);
    let [near, far] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(far, (2., 12.));
    flags(&mut b, far, json!({"noMove":true}));
    secs(&mut b, 7.);
    assert_eq!(b.actors()[near].blocker(), Some(1));
    let stunned = |b: &Battle, e: usize| b.actors()[e].buffs().iter().any(|x| x.status_key() == "stun");
    open(&mut b);
    secs(&mut b, 1.);
    assert!(stunned(&b, near));
    b.reposition_enemy(far, (7., 9.));
    advance(&mut b, 3);
    assert_eq!(b.actors()[far].blocker(), Some(1));
    assert!(stunned(&b, far));
    while b.actors()[0].active {
        assert!(stunned(&b, near));
        advance(&mut b, 1);
    }
    advance(&mut b, 3);
    assert!(!stunned(&b, near) && !stunned(&b, far));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_felled_manifold_stands_up_in_the_form_it_had() {
    let mut b = manifold(0, true, 1);
    secs(&mut b, 15.);
    let hp = b.actors()[1].max_hp();
    let atk = b.actors()[1].attack();
    assert!(has(&b, 1, "mlyss:stolen"));
    park(&mut b);
    exit(&mut b, 1, true);
    secs(&mut b, 26.);
    let [flow] = flows(&b)[..] else { panic!() };
    assert_eq!(b.actors()[flow].max_hp(), hp);
    assert_eq!(b.actors()[flow].attack(), atk);
    assert!(b.actors()[flow].skill_points() < 3., "{}", b.actors()[flow].skill_points());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_manifold_fights_and_blocks_before_it_copies() {
    let mut b = scenario("chess_char_6_19_a", 0, 1, None, 5, |spec| {
        join(spec, token(FLOW, 9, 7));
        join(spec, chess(YAK, 11, 7));
    });
    watch(&mut b);
    secs(&mut b, 4.);
    let e = foes(&b)[0];
    assert_eq!(b.actors()[1].max_hp(), 1600.);
    assert_eq!(b.actors()[e].blocker(), Some(1));
    let own: Vec<_> = hits(&mut b).into_iter().filter(|h| h.source == Some(1)).collect();
    assert!(!own.is_empty());
    assert!(own.iter().all(|h| h.kind == DamageType::Arts), "{own:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_manifold_copies_again_once_its_sp_is_back() {
    let mut b = manifold(0, true, 1);
    park(&mut b);
    secs(&mut b, 7.);
    assert!(!b.actors()[1].active);
    hurt(&mut b, 1, 500.);
    secs(&mut b, 1.);
    assert!(b.actors()[1].hp() < b.actors()[1].max_hp());
    b.gain_skill_points(1, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    secs(&mut b, 1.);
    assert_eq!(b.actors()[1].hp(), b.actors()[1].max_hp());
}

const CAR: &str = "token_10037_mitm_trshrb";

fn cars(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].alive && b.actors()[i].key() == CAR).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_tactician_trait_counts_every_summon_of_hers() {
    let mut b = scenario("chess_char_2_17_a", 0, 1, None, 5, |spec| {
        join(spec, token(CAR, 9, 8));
    });
    let e = foes(&b)[0];
    b.reposition_enemy(e, (8., 9.));
    secs(&mut b, 1.);
    assert_eq!(b.actors()[e].blocker(), Some(1));
    watch(&mut b);
    secs(&mut b, 3.);
    let own = |b: &mut Battle| hits(b).into_iter().find(|h| h.source == Some(0)).unwrap().amount;
    let held = own(&mut b);
    b.reposition_enemy(e, (7., 9.));
    exit(&mut b, 1, true);
    secs(&mut b, 1.);
    let wreck = b.actors()[e].blocker().expect("a wreck on (9, 7)");
    assert_ne!(wreck, 1);
    hits(&mut b);
    secs(&mut b, 3.);
    close(own(&mut b), held);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_car_that_comes_back_during_the_skill_is_neither_strengthened_nor_withdrawn() {
    let mut b = scenario("chess_char_2_17_b", 1, 1, None, 5, |spec| {
        join(spec, token(CAR, 9, 8));
    });
    park(&mut b);
    exit(&mut b, 1, true);
    secs(&mut b, 5.);
    open(&mut b);
    while !b.actors()[1].alive {
        assert!(b.actors()[0].active);
        advance(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    secs(&mut b, 1.);
    assert!(!has(&b, 1, "mitm:s2"));
    while b.actors()[0].active {
        advance(&mut b, 1);
    }
    advance(&mut b, 3);
    assert!(cars(&b).contains(&1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_wolf_pack_pierces_whatever_anyone_blocks() {
    let mut b = scenario("chess_char_3_14_b", 0, 1, None, 5, |spec| {
        join(spec, token("token_10028_vigil_wolf", 9, 7));
        join(spec, chess(YAK, 9, 9));
    });
    let e = foes(&b)[0];
    park(&mut b);
    advance(&mut b, 2);
    b.reposition_enemy(e, (9., 9.));
    secs(&mut b, 1.);
    assert_eq!(b.actors()[e].blocker(), Some(2));
    watch(&mut b);
    b.deal_damage(e, {
        let mut hit = crate::support::ordinary_damage(Some(1), DamageType::Phys, 1000.);
        hit = b.unit_attack(1).bind(hit);
        hit
    });
    b.deal_damage(e, {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        hit = b.unit_attack(0).bind(hit);
        hit
    });
    let [wolf, own] = &hits(&mut b)[..] else { panic!() };
    assert!(wolf.pierce > 0.);
    assert_eq!(own.pierce, 0.);
}

const TITI: &str = "char_4056_titi";

fn sleeps(b: &Battle, i: usize) -> bool {
    b.actors()[i].buffs().iter().any(|x| x.status_key() == "sleep")
}

fn titi(skill: usize, enemies: usize, edit: impl FnOnce(&mut Value)) -> Battle {
    let mut b = scenario(TITI, skill, enemies, None, 20, edit);
    for e in foes(&b) {
        flags(&mut b, e, json!({"noMove":true}));
    }
    b
}

fn woken(b: &mut Battle) -> Vec<Hit> {
    hits(b).into_iter().filter(|h| h.tags.contains(&"titiWake")).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_counts_sleep_from_the_skill_on_and_settles_it_at_its_end() {
    let mut b = titi(2, 2, |_| {});
    let [e, far] = foes(&b)[..] else { panic!() };
    // out of her reach and of each other's, and off the exit
    b.reposition_enemy(e, (2., 12.));
    b.reposition_enemy(far, (2.2, 9.));
    b.apply_status(None, e, StatusEvent::new(Status::Sleep, 11.));
    secs(&mut b, 10.);
    open(&mut b);
    watch(&mut b);
    secs(&mut b, 2.);
    let [hit] = &woken(&mut b)[..] else { panic!() };
    let atk = b.actors()[0].attack();
    assert!(hit.amount < atk * 1.9, "{} of {atk}", hit.amount);
    b.apply_status(None, far, StatusEvent::new(Status::Sleep, 100.));
    while b.actors()[0].active {
        assert!(woken(&mut b).is_empty());
        advance(&mut b, 1);
    }
    advance(&mut b, 2);
    let [last] = &woken(&mut b)[..] else { panic!() };
    assert_eq!(last.target, far);
    close(last.amount, atk * 4.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_passes_sleep_to_a_sleeper_when_nobody_else_is_there() {
    for awake in [false, true] {
        let mut b = titi(2, 3, |_| {});
        let [e, dozing, other] = foes(&b)[..] else { panic!() };
        b.reposition_enemy(e, (2., 12.));
        b.reposition_enemy(dozing, (2.3, 12.));
        b.reposition_enemy(other, if awake { (3., 12.) } else { (2., 9.) });
        open(&mut b);
        b.apply_status(None, dozing, StatusEvent::new(Status::Sleep, 3.));
        b.apply_status(None, e, StatusEvent::new(Status::Sleep, 1.));
        secs(&mut b, 1.2);
        assert_eq!(sleeps(&b, other), awake);
        secs(&mut b, 2.5);
        assert_eq!(sleeps(&b, dozing), !awake);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titis_first_skill_renews_sleep() {
    let mut b = titi(0, 1, |_| {});
    let e = foes(&b)[0];
    b.apply_status(None, e, StatusEvent::new(Status::Sleep, 60.));
    #[derive(Debug, Default)]
    struct Slept(usize);
    b.content_mut().insert(Slept(0));
    b.hooks_mut().on_status_applied.on(0, false, |b, source, _, event, _| {
        if source == Some(0) && event.status == Status::Sleep {
            b.content_mut().get_mut::<Slept>().unwrap().0 += 1;
        }
    });
    open(&mut b);
    secs(&mut b, 15.);
    assert!(b.content().get::<Slept>().unwrap().0 > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titis_ward_puts_its_nine_tiles_to_sleep_once() {
    let mut b = titi(1, 1, |_| {});
    let e = foes(&b)[0];
    // 1.98 from her, on the diagonal tile
    b.reposition_enemy(e, (7.4, 10.4));
    #[derive(Debug, Default)]
    struct Entered(usize);
    b.content_mut().insert(Entered(0));
    b.hooks_mut().on_status_applied.on(0, false, |b, _, j, event, entered| {
        if entered && b.actors()[j].is_enemy() && event.status == Status::Sleep {
            b.content_mut().get_mut::<Entered>().unwrap().0 += 1;
        }
    });
    open(&mut b);
    secs(&mut b, 0.2);
    assert!(sleeps(&b, e));
    secs(&mut b, 5.);
    assert!(sleeps(&b, e));
    assert_eq!(b.content().get::<Entered>().unwrap().0, 1);
    b.reposition_enemy(e, (12., 12.));
    secs(&mut b, 0.4);
    assert!(!sleeps(&b, e));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titis_vigor_reaches_secondary_affiliations() {
    let mut b = titi(0, 1, |spec| {
        join(spec, chess("chess_char_3_06_a", 11, 7));
        join(spec, chess(YAK, 11, 5));
    });
    secs(&mut b, 1.);
    assert!(has(&b, 1, "titi:vigor"));
    assert!(!has(&b, 2, "titi:vigor"));
}

#[derive(Debug, Default)]
struct Heals(Vec<f64>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chestnuts_heal_keeps_the_scale_it_left_with() {
    let mut b = scenario("chess_char_1_15_b", 1, 1, None, 5, |spec| {
        join(spec, chess(YAK, 9, 8));
    });
    park(&mut b);
    b.content_mut().insert(Heals::default());
    b.hooks_mut().on_heal.observe_all(-999, false, |b, source, _, amount, _| {
        if source == Some(0) {
            let amount = *amount;
            b.content_mut().get_mut::<Heals>().unwrap().0.push(amount);
        }
    });
    // Her skill ends with the second heal under way.
    #[derive(Debug, Default)]
    struct Shots(usize);
    b.content_mut().insert(Shots(0));
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            b.content_mut().get_mut::<Shots>().unwrap().0 += 1;
        }
    });
    open(&mut b);
    for _ in 0..600 {
        hurt(&mut b, 1, 5.);
        advance(&mut b, 1);
        if b.content().get::<Shots>().unwrap().0 == 2 {
            break;
        }
    }
    let landed = b.content().get::<Heals>().unwrap().0.len();
    assert_eq!(landed, 1, "the second heal is in the air");
    b.end_skill(0);
    secs(&mut b, 1.);
    let heals = &b.content().get::<Heals>().unwrap().0;
    assert!(heals[1] > heals[0] * 1.2, "{heals:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn harold_reads_the_injury_as_his_heal_lands() {
    let healed = |late: bool| {
        let mut b = scenario("chess_char_2_10_b", 1, 1, None, 5, |spec| {
            join(spec, chess(YAK, 9, 7));
        });
        park(&mut b);
        open(&mut b);
        #[derive(Debug, Default)]
        struct Shots(usize);
        b.content_mut().insert(Shots(0));
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                b.content_mut().get_mut::<Shots>().unwrap().0 += 1;
            }
        });
        let injure = |b: &mut Battle, amount: f64| {
            let mut hit = crate::support::ordinary_damage(None, DamageType::Element, amount);
            hit.element = Some("burn");
            b.deal_damage(1, hit);
        };
        injure(&mut b, if late { 400. } else { 900. });
        for _ in 0..300 {
            advance(&mut b, 1);
            if b.content().get::<Shots>().unwrap().0 == 1 {
                break;
            }
        }
        if late {
            injure(&mut b, 500.);
        }
        let before = b.actors()[1].largest_gauge();
        secs(&mut b, 0.8);
        before - b.actors()[1].largest_gauge()
    };
    let at_once = healed(false);
    assert!(at_once > 0.);
    close(healed(true), at_once);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_manifold_keeps_its_air_selector() {
    let mut b = manifold(2, true, 2);
    let speed = b.actors()[1].base_attack_speed();
    b.copy_combat_form(1, 2, 1., false);
    assert!(b.actors()[1].unit_content().unwrap().profile.can_hit_fly);

    let mut b = scenario("chess_char_6_19_b", 2, 1, None, 20, |spec| {
        join(spec, token(FLOW, 9, 7));
        let mut frostleaf = chess("chess_char_1_13_a", 11, 7);
        frostleaf["potential"] = json!(6);
        join(spec, frostleaf);
    });
    assert_ne!(b.actors()[2].base_attack_speed(), speed);
    b.copy_combat_form(1, 2, 1., false);
    assert_eq!(b.actors()[1].base_attack_speed(), speed);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_caps_each_victim_and_releases_on_copy() {
    let mut b = manifold(0, true, 2);
    park(&mut b);
    secs(&mut b, 7.);
    let [a, c] = foes(&b)[..] else { panic!() };
    b.actor_mut(c).put(Buff::new("test:atk", json!({"atkFlat": 500.})));
    let enemy = b.actors()[c].attack();
    for j in std::iter::repeat_n(a, 26) {
        b.actor_mut(j).set_current_hp(1e7);
        assert!(b.force_attack(1, Some(&[j]), false));
    }
    let capped = b.actors()[1].attack();
    assert!(b.force_attack(1, Some(&[c]), false));
    assert_eq!(b.actors()[1].attack(), capped);
    assert_eq!(b.actors()[c].attack(), enemy - 10.);
    b.gain_skill_points(1, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    secs(&mut b, 1.);
    assert_eq!(b.actors()[c].attack(), enemy);
    assert_eq!(b.actors()[1].attack(), capped - 250.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_steals_on_lethal_hit() {
    let mut b = manifold(0, true, 2);
    park(&mut b);
    secs(&mut b, 7.);
    let j = foes(&b)[0];
    let base = b.actors()[1].attack();
    b.actor_mut(j).set_current_hp(1.);
    assert!(b.force_attack(1, Some(&[j]), false));
    assert!(!b.actors()[j].alive);
    assert_eq!(b.actors()[1].attack(), base + 10.);
}
