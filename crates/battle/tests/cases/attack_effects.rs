use crate::{
    attack_field,
    operator_field::{advance, cast, enemy, scenario},
};
use simcore_engine::engine::{Battle, Buff, Flag, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

/// One hit as it landed: what its target carried by then.
#[derive(Debug)]
struct Hit {
    tick: u32,
    to: usize,
    amount: f64,
    input: f64,
    source: Option<usize>,
    is_attack: bool,
    is_skill: bool,
    tags: Vec<&'static str>,
    buffs: Vec<String>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_landing.on(1000, false, |b, j, hit, amount| {
        let buffs = b.actors()[j].buffs().iter().map(|f| f.key.to_string()).collect();
        let hit = Hit {
            tick: b.tick,
            to: j,
            amount,
            input: hit.amount,
            source: hit.source,
            is_attack: hit.is_attack(),
            is_skill: hit.is_skill,
            tags: hit.tags.to_vec(),
            buffs,
        };
        b.content_mut().get_mut::<Hits>().unwrap().0.push(hit);
    });
}

fn hits(b: &Battle) -> &[Hit] {
    &b.content().get::<Hits>().unwrap().0
}

impl Hit {
    fn meets(&self, key: &str) -> bool {
        self.buffs.iter().any(|k| k.starts_with(key))
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_puts_its_buffs_on_before_the_damage() {
    for (id, skill, buff) in [
        ("char_010_chen", 0, "stun"),
        ("chess_char_5_03_b", 0, "levitate"),
        ("chess_char_5_08_b", 2, "fragile"),
        ("char_1020_reed2", 2, "artsFragile"),
    ] {
        let mut b = scenario(id, skill, 1, None, 20, |_| {});
        watch(&mut b);
        cast(&mut b);
        advance(&mut b, 75);
        let first = hits(&b).iter().find(|h| h.is_skill && h.is_attack);
        let first = first.unwrap_or_else(|| panic!("{id}"));
        assert!(first.meets(buff), "{id} {first:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_strike_brought_by_a_buff_comes_before_the_attack() {
    let mut b = scenario("char_611_acnipe", 2, 1, None, 20, |_| {});
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 45);
    let extra: Vec<_> =
        hits(&b).iter().filter(|h| h.is_skill).map(|h| h.tags.contains(&"acnipe:extra")).collect();
    assert_eq!(extra[..3], [true, false, false]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_strike_stuns_ahead_of_its_damage() {
    let foe = "enemy_1045_hammer";
    let mut spec = attack_field::board_spec(vec![attack_field::defender(6)], foe, 7, 1);
    spec["enemyOverrides"][foe]["stats"]["atk"] = 100.into();
    spec["enemyOverrides"][foe]["stats"]["moveSpeed"] = 1.into();
    let mut b = attack_field::build_board(spec);
    watch(&mut b);
    attack_field::step(&mut b, 30 * 30);
    let foe = enemy(&b);
    let seen: Vec<_> =
        hits(&b).iter().filter(|h| h.source == Some(foe)).map(|h| h.meets("stun")).collect();
    assert!(seen.contains(&true) && !seen[0], "{seen:?}");
}

/// Advances to the start of unit 0's next attack.
fn until_attack(b: &mut Battle) {
    for _ in 0..300 {
        if b.actors()[0].in_attack_state(b.time()) {
            return;
        }
        advance(b, 1);
    }
    panic!("no attack");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_area_attack_plays_out_when_its_last_target_falls() {
    let gives_the_cooldown_back = |id: &str| {
        let mut b = scenario(id, 0, 2, None, 0, |spec| spec["spawns"][0]["interval"] = 30.into());
        until_attack(&mut b);
        let foe = enemy(&b);
        attack_field::exit(&mut b, foe, true);
        (0..25).any(|_| {
            advance(&mut b, 1);
            b.actors()[0].attack_cooldown() <= 0.
        })
    };
    assert!(!gives_the_cooldown_back("char_134_ifrit"));
    assert!(gives_the_cooldown_back("char_010_chen"));
}

// 纯烬艾雅法拉 S3: five spells a cast, 0.2 s apart, each finding its own patient.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_healing_volley_goes_on_after_a_first_spell_with_nobody_hurt() {
    let mut b = scenario("chess_char_5_01_b", 2, 1, None, 20, |_| {});
    cast(&mut b);
    advance(&mut b, 60);
    let max = b.actors()[0].max_hp();
    b.lose_hp(0, 1., None, &[]);
    until_attack(&mut b);
    b.actor_mut(0).set_current_hp(max);
    advance(&mut b, 12);
    b.lose_hp(0, max / 2., None, &[]);
    let hurt = b.actors()[0].hp();
    advance(&mut b, 7);
    assert!(b.actors()[0].hp() > hurt + 100.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_in_attack_range_alone_opens_no_combat_skill() {
    let opens = |disarmed: bool, row: i32| {
        let mut b = scenario("chess_char_4_23_b", 1, 1, None, 20, |spec| {
            spec["routes"][0]["start"] = serde_json::json!([row, 7]);
        });
        if disarmed {
            let mut hold = Buff::new("test:disarm", serde_json::Value::Null);
            hold.flags = serde_json::json!({"disarm": true});
            b.actor_mut(0).put(hold);
        }
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        (0..90).any(|_| {
            advance(&mut b, 1);
            b.actors()[0].active
        })
    };
    assert!(!opens(true, 10));
    assert!(opens(false, 10));
    assert!(opens(true, 9));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_a_hit_starts_is_on_before_the_hp_goes() {
    let survives = |id: &str, skill: usize| {
        let mut b = scenario(id, skill, 1, None, 20, |_| {});
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(!b.actors()[0].active, "{id}");
        let max = b.actors()[0].max_hp();
        b.actor_mut(0).set_current_hp(max);
        b.deal_damage(0, crate::support::ordinary_damage(Some(1), DamageType::True, max + 1.));
        b.actors()[0].alive
    };
    assert!(survives("chess_char_4_07_b", 1));
    assert!(!survives("chess_char_1_06_b", 1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ally_put_to_sleep_loses_the_cast_it_is_in() {
    let struck = |asleep: bool| {
        let mut b = scenario("chess_char_4_09_b", 1, 1, None, 20, |_| {});
        watch(&mut b);
        cast(&mut b);
        assert!(b.actors()[0].spell_pending());
        if asleep {
            let mut sleep = Buff::new("test:sleep", serde_json::Value::Null);
            sleep.flags = serde_json::json!({"sleep": true});
            b.actor_mut(0).put(sleep);
        }
        advance(&mut b, 45);
        hits(&b).iter().filter(|h| h.is_skill).count()
    };
    assert_eq!((struck(false), struck(true)), (1, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mad_operators_skill_hurts_it_more_from_its_spell_on() {
    let mut b = scenario("chess_char_4_09_b", 1, 1, None, 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = 100_000_000.into();
    });
    watch(&mut b);
    let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 1_000_000.);
    hit.element = Some("rampage");
    let mut disarm = Buff::new("test:disarm", serde_json::Value::Null);
    disarm.flags = serde_json::json!({"disarm": true});
    b.actor_mut(0).put(disarm);
    b.deal_damage(0, hit);
    advance(&mut b, 25);
    cast(&mut b);
    advance(&mut b, 70);
    let ticks: Vec<_> = hits(&b).iter().filter(|h| h.to == 0).map(|h| h.amount).collect();
    assert_eq!(ticks[..3], [100., 150., 150.], "{ticks:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blows_without_a_gap_come_a_frame_apart() {
    for (id, skill, count, marked) in [
        ("chess_char_3_14_b", 2, 3, false),
        ("chess_char_3_04_b", 0, 2, true),
        ("chess_char_4_03_b", 1, 2, true),
    ] {
        let mut b = scenario(id, skill, 1, None, 20, |_| {});
        let mut haste = Buff::new("test:haste", serde_json::json!({"aspd": 500}));
        haste.left = 60.;
        b.actor_mut(0).put(haste);
        watch(&mut b);
        cast(&mut b);
        advance(&mut b, 90);
        let ticks: Vec<_> = hits(&b)
            .iter()
            .filter(|h| h.source == Some(0) && h.is_attack && (h.is_skill || !marked))
            .map(|h| h.tick)
            .collect();
        let gaps: Vec<_> = ticks[..count].windows(2).map(|w| w[1] - w[0]).collect();
        assert_eq!(gaps, vec![1; count - 1], "{id} {ticks:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_targets_arts_addition_is_in_the_attack_passed_on() {
    let mut b = scenario("chess_char_5_18_b", 1, 1, None, 20, |_| {});
    let slime = enemy(&b);
    b.actor_mut(slime).put(Buff::new("test:rend", serde_json::json!({"artsAttackAddition": 165.})));
    watch(&mut b);
    for kind in [DamageType::Arts, DamageType::Phys] {
        b.deal_damage(slime, crate::support::ordinary_damage(Some(0), kind, 1000.));
    }
    let inputs: Vec<_> = hits(&b).iter().map(|h| h.input).collect();
    assert_eq!(inputs, [1165., 1000.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_instructors_trait_scales_what_her_items_deal() {
    let dealt = |sourced: bool| {
        let mut b = scenario("chess_char_3_25_b", 0, 1, None, 20, |_| {});
        let slime = enemy(&b);
        assert!(b.actors()[slime].blocker().is_none());
        let hp = b.actors()[slime].hp();
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1000.);
        if !sourced {
            hit.source = None;
        }
        b.deal_damage(slime, hit);
        hp - b.actors()[slime].hp()
    };
    let scale = dealt(true) / dealt(false);
    assert!(scale > 1.19, "{scale}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_on_output_counts_damage_that_is_no_attack() {
    let after = |id: &str, skill: usize| {
        let mut b = scenario(id, skill, 1, None, 20, |_| {});
        let slime = enemy(&b);
        cast(&mut b);
        advance(&mut b, 1);
        b.actor_mut(0).set_current_hp(500.);
        assert!(b.actors()[0].active && !b.actors()[slime].flag(Flag::Bind));
        b.deal_damage(slime, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
        (b.actors()[0].hp(), b.actors()[slime].flag(Flag::Bind))
    };
    assert!(after("chess_char_6_12_b", 1).1);
    assert!(after("char_1026_gvial2", 0).0 > 600.);
}
