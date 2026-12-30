use simcore_engine::engine::Cadence;
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, DamagePath, DeathReason, Flag, Frame, Registry, SkillActivation, SpGainOptions,
    SpSource, SummonPlacement,
};
use simcore_model::unit_content::{HealBarrier, Talent};
use simcore_model::{
    combat::DamageType,
    effect_content::{EffectBuff, PlayerEffects},
    wave_content::EnemyAbility,
};
use std::rc::Rc;

const DT: f64 = Frame::FIELD.seconds;

#[derive(Default, Debug)]
struct Events(Vec<&'static str>);

fn note(b: &mut Battle, event: &'static str) {
    b.content_mut().get_or_default::<Events>().0.push(event);
}

fn effects(
    player: &Value,
    data: &Value,
    units: &[std::sync::Arc<simcore_engine::unit_content::UnitRow>],
    gains: bool,
) -> Result<PlayerEffects, String> {
    let mut effects = simcore_effects::prepare_player_rows(player, data, units, gains)?;
    effects.buffs[0].push(EffectBuff {
        key: "test:noheal".into(),
        mods: json!({}),
        flags: json!({"noHeal":true}),
    });
    Ok(effects)
}

fn enemy_taken(b: &mut Battle, target: usize, _: &EnemyAbility, event: &DamageEvent, amount: f64) {
    if amount < 1e6 {
        return;
    }
    assert_eq!(event.source, Some(0));
    assert_eq!(event.kind, DamageType::True);
    assert!(b.actors()[target].is_alive());
    if b.actors()[target].hp() == 0. {
        note(b, "fatal taken");
    }
}

fn fixture() -> Value {
    fixture_with_unit(Value::Null)
}

fn fixture_with_unit(overrides: Value) -> Value {
    let mut spec = crate::base_spec();
    crate::apply_unit(&mut spec, overrides);
    let data = crate::resolve(&spec);
    json!({"spec":spec, "data":data})
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn routed_damage_keeps_one_priority_order_across_nested_hits_and_removals() {
    use std::cell::RefCell;
    let f = fixture();
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.advance_tick();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = calls.clone();
    let stage = &mut b.hooks_mut().on_damage_hit;
    let removed = stage.to_unit(0, 51, false, |_, _, _| panic!("removed in the parent"));
    stage.from_unit(0, 55, false, move |b, source, j, _| {
        assert_eq!(source, 0);
        assert_eq!(b.hook_owner(), Some(source));
        log.borrow_mut().push(1);
        removed.remove();
        let inner = log.clone();
        b.hooks_mut().on_damage_hit.to_unit(j, 53, true, move |_, _, _| inner.borrow_mut().push(3));
        b.deal_damage(j, DamageEvent::classified_sourceless(DamageType::True, 1., Some(0), Some(0), DamagePath::NotApplicable, AttackType::Normal));
        assert_eq!(b.hook_owner(), Some(0));
        log.borrow_mut().push(5);
    });
    let log = calls.clone();
    stage.on(55, false, move |b, _, _| {
        assert_eq!(b.hook_owner(), None);
        log.borrow_mut().push(2);
    });
    let log = calls.clone();
    stage.to_unit(0, 52, false, move |_, _, _| log.borrow_mut().push(4));
    b.deal_damage(0, DamageEvent::classified(Some(0), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert_eq!(*calls.borrow(), [1, 2, 3, 4, 5, 2, 4]);
    assert_eq!(b.hook_owner(), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn damage_membership_is_live_for_nested_hits_and_stable_for_the_current_hit() {
    #[derive(Debug, Default)]
    struct Link {
        active: bool,
        calls: Vec<Option<usize>>,
    }
    let f = fixture();
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.audit(true);
    b.advance_tick();
    let stage = &mut b.hooks_mut().on_damage_hit;
    stage.on(100, false, |b, j, hit| {
        if hit.source.is_some() {
            let link = b.content_mut().get_or_default::<Link>();
            link.active = !link.active;
            b.deal_damage(j, DamageEvent::classified(None, DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
        }
    });
    stage.to_owned_targets(
        0,
        |b, owner, j| owner == j && b.content().get::<Link>().is_some_and(|l| l.active),
        50,
        false,
        |b, _, hit| b.content_mut().get_or_default::<Link>().calls.push(hit.source),
    );
    for _ in 0..2 {
        b.deal_damage(0, DamageEvent::classified(Some(0), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    }
    assert_eq!(b.content().get::<Link>().unwrap().calls, [None, Some(0)]);
    assert_eq!(b.fault(), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn damaged_uses_the_listeners_present_when_the_relay_runs() {
    let f = fixture();
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.advance_tick();
    b.hooks_mut().on_damaged = Default::default();
    b.hooks_mut().on_damage_taken.to_unit(0, 1, true, |b, j, _, _| {
        note(b, "taken");
        b.hooks_mut().on_damaged.to_unit(j, 0, true, |b, _, _, _, _, _, _| note(b, "damaged"));
    });
    b.hooks_mut().on_damage_taken.to_unit(0, -1, true, |b, _, _, _| note(b, "after"));
    b.deal_damage(0, DamageEvent::classified(Some(0), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert_eq!(b.content().get::<Events>().unwrap().0, ["taken", "damaged", "after"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn damage_routes_span_words_and_bind_late_summons() {
    use std::cell::RefCell;
    let f = fixture();
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.advance_tick();
    let calls = Rc::new(RefCell::new(Vec::new()));
    for k in 0..135 {
        let log = calls.clone();
        b.hooks_mut().on_damage_hit.from_owned_sources(
            0,
            |b, owner, i| b.actors()[i].summon_owner() == Some(owner),
            2000,
            false,
            move |b, _, _| {
                log.borrow_mut().push(k);
                if k == 130 {
                    b.stop_propagation();
                }
            },
        );
    }
    b.deal_damage(0, DamageEvent::classified(Some(0), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert!(calls.borrow().is_empty());
    let mut def = simcore_units::from_data(&f["data"]["unit"]["units"][0][0], "full").unwrap();
    def.id = "test:late".into();
    def.skill = None;
    def.profile.no_attack = true;
    let token = b.spawn_token(
        Rc::new(def),
        json!("token_test"),
        Some(0),
        (10, 3),
        SummonPlacement::Mobile { x: 3., y: 10. },
    ).unwrap();
    b.deal_damage(0, DamageEvent::classified(Some(token), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert_eq!(*calls.borrow(), (0..=130).collect::<Vec<_>>());
    b.hooks_mut().remove_owner(0);
    calls.borrow_mut().clear();
    b.deal_damage(0, DamageEvent::classified(Some(token), DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal));
    assert!(calls.borrow().is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_hatred_orders_active_trace_cursors_after_characters_unless_blocked_or_taunted() {
    let mut f = fixture();
    f["spec"]["spawns"][0]["time"] = json!(0);
    f["data"]["devices"] = json!([]);
    f["data"]["mapChars"] = json!([]);
    f["data"]["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.advance_tick();
    let foe = b
        .actors()
        .iter()
        .position(|actor| actor.is_enemy())
        .unwrap();
    b.reposition_enemy(foe, (9., 10.));
    let mut hold = Buff::new("test:hold", Value::Null);
    hold.flags = json!({"noMove":true,"disarm":true});
    hold.persist = true;
    b.actor_mut(foe).put(hold);

    let make = |b: &mut Battle, id: &str, col: i32| {
        let mut def = simcore_units::from_data(&f["data"]["unit"]["units"][0][0], "full").unwrap();
        def.id = id.into();
        def.stats.taunt = 0.;
        def.stats.block_count = 1.;
        def.skill = None;
        def.profile.no_attack = true;
        b.spawn_token(
            Rc::new(def),
            json!(id),
            Some(0),
            (10, col),
            SummonPlacement::Mobile {
                x: f64::from(col),
                y: 10.,
            },
        )
        .unwrap()
    };
    let character = make(&mut b, "token_test", 4);
    let near = make(&mut b, "enemy_9026_acltm", 7);
    let far = make(&mut b, "enemy_9025_aclts", 4);
    // An enemy-type unit fighting as an ally keeps the smaller enemy collider.
    assert!(b.actors()[character].overlaps_circle(5.2, 10., 1.));
    assert!(!b.actors()[far].overlaps_circle(5.2, 10., 1.));
    assert!(b.actors()[far].overlaps_circle(5.05, 10., 1.));
    for id in [near, far] {
        b.start_pursuit(id, 0., 1., false, false).unwrap();
        b.trace_front_enemy(id).unwrap();
    }
    b.advance_tick();
    assert!(b.actors()[near].x > 7. && b.actors()[far].x > 4.);
    let mut candidates = [far, near, character];
    b.sort_enemy_attack_targets(foe, &mut candidates);
    assert_eq!(candidates, [character, near, far]);

    b.actor_mut(far)
        .put(Buff::new("test:taunt", json!({"taunt":1})));
    b.sort_enemy_attack_targets(foe, &mut candidates);
    assert_eq!(candidates, [far, character, near]);
    let blocker = make(&mut b, "enemy_9025_aclts", 9);
    assert_eq!(
        b.start_pursuit(blocker, 1., 1., false, true).unwrap(),
        [foe]
    );
    b.advance_tick();
    assert_eq!(b.actors()[foe].blocker(), Some(blocker));
    let mut blocked = [far, blocker, character];
    b.sort_enemy_attack_targets(foe, &mut blocked);
    assert_eq!(blocked, [blocker, far, character]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kit_tick_sees_first_matching_actor_spawned_by_an_earlier_tick_listener() {
    let fixture = fixture();
    let mut battle = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    battle.advance_tick(); // The kit listener has already scanned a frame without Ifrit.

    let mut record = fixture["data"]["unit"]["units"][0][0].clone();
    let def = &mut record["definition"];
    def["kitKey"] = json!("char_134_ifrit");
    def["skill"] = json!({"id":"skchr_ifrit_2","spType":"attack","spCost":20});
    def["namedTalents"] = json!([{}, {"bb":{"sp":3,"interval":DT}}]);
    let ifrit = Rc::new(simcore_units::from_data(&record, "full").unwrap());

    battle.hooks_mut().on_tick.on(1, true, move |b, _| {
        let unit = b
            .spawn_token(
                ifrit.clone(),
                json!("Ifrit"),
                None,
                (10, 4),
                SummonPlacement::Tile,
            )
            .unwrap();
        assert_eq!(b.actors()[unit].skill_points(), 0.);
        b.content_mut().insert(unit);
    });
    battle.advance_tick();
    let unit = *battle.content().get::<usize>().unwrap();
    assert_eq!(battle.actors()[unit].skill_points(), 3.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sealed_and_extensible_battles_agree_on_borrowed_kits() {
    let f = fixture_with_unit(json!({
        "chessId":"chess_char_5_diy1_a",
        "diy":{"charId":"char_134_ifrit","skillIndex":2},
        "skillIndex":2
    }));
    let mut open = support::build(&f["spec"], &f["data"]).unwrap();
    let mut sealed = simcore::engine::Battle::prepare(&f["spec"], support::pack())
        .unwrap()
        .build()
        .unwrap();
    // The open battle holds every kit's listeners, and some note their calls on the unit without
    // changing it. Compare everything but those private notes.
    let state = |mut dump: Value| {
        for actor in dump["actors"].as_array_mut().unwrap() {
            actor.as_object_mut().unwrap().remove("runtime");
        }
        dump
    };
    while sealed.result().is_none() {
        support::step(&mut open).unwrap();
        sealed.step().unwrap();
        assert_eq!(open.tick, sealed.tick());
        if open.tick.is_multiple_of(30) {
            assert!(
                state(open.dump()) == state(sealed.dump()),
                "different state at tick {}",
                open.tick
            );
        }
    }
    assert_eq!(open.result.as_ref(), sealed.result());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn borrowed_ifrit_kit_receives_its_scorch_skill_tick() {
    let fixture = fixture_with_unit(json!({
        "chessId": "chess_char_5_diy1_a",
        "diy": {"charId": "char_134_ifrit", "skillIndex": 2},
        "skillIndex": 2
    }));
    let mut b = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    b.advance_tick();
    let skill = b.actors()[0].skill_definition().unwrap();
    assert_eq!(skill.id, "skchr_ifrit_3");
    b.gain_skill_points(0, skill.cost, SpSource::Talent, SpGainOptions::default());
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));

    let hp = b.actors()[0].hp();
    for _ in 0..29 {
        b.advance_tick();
    }
    assert_eq!(b.actors()[0].hp(), hp);
    b.advance_tick(); // Only Ifrit's S3 listener applies the 2% HP cost at one second.
    assert_eq!(b.actors()[0].hp(), hp - b.actors()[0].max_hp() * 0.02);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn permanent_exit_releases_owned_periodic_timers_at_tick_end() {
    let fixture = fixture();
    let mut b = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    b.advance_tick();
    b.schedule_periodic(Cadence::immediate(DT), Some(0), |b| {
        note(b, "pulse");
        true
    });
    b.after_effect(3. * DT, true, |b| {
        assert!(!b.actors()[0].is_alive());
        note(b, "after");
    });

    b.retreat(0, DeathReason::Retreat, false, false);
    b.advance_tick();
    assert!(b.redeploy_operator(0, None, None));
    b.retreat(0, DeathReason::Retreat, true, false);
    for _ in 0..3 {
        b.advance_tick();
    }

    assert_eq!(
        b.content().get::<Events>().unwrap().0,
        ["pulse", "pulse", "after"]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn timers_run_in_due_order_and_defer_new_callbacks() {
    let fixture = fixture();
    let mut b = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    b.after_effect(DT, true, |b| {
        note(b, "first tied");
        b.after_effect(0., true, |b| note(b, "new"));
    });
    b.after_effect(DT, true, |b| note(b, "second tied"));
    b.after_effect(0.5 * DT, true, |b| note(b, "earlier"));
    b.after_effect(2. * DT, true, |b| note(b, "later"));

    b.advance_tick();
    b.advance_tick();
    assert_eq!(
        b.content().get::<Events>().unwrap().0,
        ["earlier", "first tied", "second tied"]
    );
    b.advance_tick();
    assert_eq!(
        b.content().get::<Events>().unwrap().0,
        ["earlier", "first tied", "second tied", "new", "later"]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn registered_content_runs_at_the_battle_boundaries() {
    let fixture = fixture();
    let mut spec = crate::base_spec();
    let mut data = fixture["data"].clone();
    let enemy = spec["spawns"][0]["enemyKey"].as_str().unwrap().to_owned();
    spec["spawns"][0]["time"] = json!(0);
    spec["flags"]["layerGainsEnabled"] = json!(true);
    spec["players"][0]["bonds"]["swiftShip"] = json!({"active":true,"tier":1,"layers":997});
    data["wave"][&enemy]["maxHp"] = json!(50_000);
    data["wave"][&enemy]["hooks"] = json!([enemy]);
    data["wave"][&enemy]["ability"] = json!({"key":enemy,"kind":"refraction"});
    let registry = Registry {
        unit: simcore_units::load,
        unit_hooks: |_| {},
        effects,
        land: None,
        effect_hooks: |h| {
            h.on_effect_setup.on(0, true, |b| {
                note(b, "setup");
                let mut pulses = 0;
                b.schedule_periodic(Cadence::immediate(2. / 30.), None, move |b| {
                    note(b, "pulse");
                    pulses += 1;
                    pulses < 2
                });
            });
            h.on_deploy.on(0, false, |b, i, initial| {
                if initial {
                    assert!(b.roster_pieces().any(|(j, _)| j == i));
                }
                note(b, "deploy");
            });
            h.on_battle_start.on(0, true, |b| {
                assert!(b.actors()[0].alive);
                note(b, "start");
            });
            h.on_heal.observe_all(0, false, |b, source, _, amount, opts| {
                if source.is_some_and(|i| b.actors()[i].is_summon() && b.actors()[i].active) {
                    return;
                }
                note(b, if opts.regen { "regen" } else { "heal" });
                *amount *= 2.;
            });
            h.on_bond_layer_gain
                .on(10, false, |b, player, bond, src, tile, reason, _| {
                    assert!(!player.is_empty());
                    if bond == "swiftShip" {
                        assert_eq!(reason, "garrison");
                        assert_eq!(tile, src.map(|i| b.actors()[i].tile()));
                    }
                    if bond == "other" {
                        assert_eq!(tile, Some((9, 6)));
                    }
                });
            h.on_layer_gain.on(0, false, |_, _, _, _, n| *n += 1.);
        },
        stage: simcore_stages::build,
        waves: simcore_engine::engine::WaveRegistry {
            schedule: |key, ability| simcore_engine::engine::WaveSchedule {
                taken: Some(enemy_taken),
                ..(simcore_enemies::REGISTRY.schedule)(key, ability)
            },
            ..simcore_enemies::REGISTRY
        },
    };
    let mut b = Battle::with_registry(registry, &spec, &data, &data["effect"]).unwrap();
    assert!(b.actors()[0].flag(Flag::NoHeal));
    b.advance_tick();
    assert_eq!(
        b.content().get::<Events>().unwrap().0,
        ["setup", "deploy", "start", "pulse"]
    );
    b.advance_tick();
    b.advance_tick();
    assert_eq!(
        b.content().get::<Events>().unwrap().0.last(),
        Some(&"pulse")
    );
    let target = b.actors().iter().position(|a| a.key() == enemy).unwrap();
    b.deal_skill_damage(
        target, 0, DamageType::True, 100.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert_eq!(b.heal(target, 0, 10., false), 0.);
    assert_eq!(b.heal(0, 0, 10., true), 10.);
    assert_eq!(b.heal(0, 0, 10., false), 20.);
    assert_eq!(b.dump()["actors"][0]["stats"]["heal"], json!(30.0));
    b.actors_mut()[0].remove("test:noheal");
    assert_eq!(b.heal(target, 0, 10., false), 20.);
    assert_eq!(b.dump()["actors"][0]["stats"]["heal"], json!(30.0));
    let mut lock = Buff::new("test:healFree", Value::Null);
    lock.flags = json!({"healFree":true});
    b.actors_mut()[0].put(lock);
    assert_eq!(b.heal(0, 0, 10., false), 0.);
    assert_eq!(b.heal(0, 0, 10., true), 10.);
    let cap = Some(("trait1", 1.));
    assert_eq!(
        b.gain_layers("swiftShip", 3., true, Some(0), "garrison", cap),
        2.
    );
    assert_eq!(b.effects().layers.live("swiftShip"), 999.);
    assert_eq!(
        b.gain_layers("swiftShip", 1., true, Some(0), "garrison", cap),
        0.
    );
    assert_eq!(b.gain_layers("other", 1., false, None, "item", cap), 0.);
    assert_eq!(
        b.gain_layers_at(0, "other", 1., false, None, "item", cap, Some((9, 6))),
        2.
    );
    assert_eq!(
        b.effects().layer_gains(),
        json!({"swiftShip":2.0,"other":2.0})
    );
    let mut definition = simcore_units::from_data(&data["unit"]["units"][0][0], "full").unwrap();
    definition.id = "probe:summon".into();
    definition.range = (-10..=10)
        .flat_map(|r| (-10..=10).map(move |c| [r, c]))
        .collect();
    definition.skill.as_mut().unwrap().timed_at_deployment(0.5);
    // only a skill that opens on deployment opens by itself; this one does as its owner lands
    definition.skill.as_mut().unwrap().id = "skchr_ines_3".into();
    // Skip the opening animation so the deployment cast starts at the battle boundary.
    definition.skill.as_mut().unwrap().begin_anim = 0.;
    definition.skill.as_mut().unwrap().attack.self_heal_barrier = Some(HealBarrier {
        heal_ratio: 0.,
        cap_ratio: 1.,
        decay_per_second: 0.,
    });
    definition.talents.clear();
    definition.talents.push(Talent::LowHpSkillHeal {
        ratio: 1.1,
        scale: 2.0,
    });
    let definition = Rc::new(definition);
    let tile = b.actors()[0].tile();
    assert!(
        b.spawn_token(
            definition.clone(),
            json!("summon"),
            Some(0),
            tile,
            SummonPlacement::Tile
        )
        .is_none()
    );
    let n = b
        .spawn_token(
            definition.clone(),
            json!("summon"),
            Some(0),
            tile,
            SummonPlacement::Mobile {
                x: tile.1 as f64,
                y: tile.0 as f64,
            },
        )
        .unwrap();
    assert!(b.actors()[n].is_summon() && b.actors()[n].is_alive());
    assert_eq!(
        b.content().get::<Events>().unwrap().0.last(),
        Some(&"deploy")
    );
    b.deal_skill_damage(
        0, target, DamageType::True, 1e8,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert!(
        b.content()
            .get::<Events>()
            .unwrap()
            .0
            .contains(&"fatal taken")
    );
    assert!(!b.actors()[target].is_alive());
    assert!(b.actors()[n].active);
    // The kit multiplier is priority 0; the overflow barrier sees its result
    // at -100. A later listener can change the heal but cannot refill the shield.
    b.hooks_mut().on_heal.observe_all(10, true, |_, _, _, amount, _| {
        assert_eq!(*amount, 10.);
        *amount = 15.;
    });
    b.hooks_mut()
        .on_heal
        .observe_all(-101, true, |b, _, target, amount, _| {
            assert_eq!(*amount, 30.);
            let dump = b.dump();
            let shield = dump["actors"][target]["buffs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|buff| buff["key"] == "varkis:barrier")
                .unwrap();
            assert_eq!(shield["shield"], 30.);
            *amount = 50.;
        });
    assert_eq!(b.heal(n, n, 10., false), 0.);

    for _ in 0..600 {
        b.advance_tick();
        assert_eq!(b.fault(), None);
        if b.dump()["actors"][n]["stats"]["dmg"].as_f64().unwrap() > 0.0 {
            break;
        }
    }
    assert!(!b.actors()[n].active);
    assert!(
        b.dump()["actors"][n]["stats"]["dmg"].as_f64().unwrap() > 0.0,
        "summon dealt damage"
    );
    let foe = b
        .actors()
        .iter()
        .position(|a| a.is_alive() && a.is_enemy())
        .unwrap();
    b.deal_skill_damage(
        foe, n, DamageType::True, 100.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert_eq!(b.heal(n, n, 10., false), 20.);
    b.deal_skill_damage(
        foe, 0, DamageType::True, 1e9,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert!(!b.actors()[0].is_alive());
    assert!(
        b.spawn_token(
            definition,
            json!("summon"),
            None,
            tile,
            SummonPlacement::Tile
        )
        .is_none(),
        "downed operator blocks deployment"
    );
    b.deal_skill_damage(
        foe, n, DamageType::True, 1e9,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    while b.result.is_none() && b.fault().is_none() {
        b.advance_tick();
    }
    assert_eq!(b.fault(), None);
    assert!(!b.actors()[n].is_alive());
    let player = &b.result.as_ref().unwrap()["perPlayer"]["ai_0"];
    let stats = player["unitStats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["defId"] == "probe:summon")
        .unwrap();
    assert_eq!(stats["kind"], "token");
    assert_eq!(stats["heal"], 20.);
    assert!(stats["dmg"].as_f64().unwrap() > 0.);
    assert_eq!(player["layerGains"], b.effects().layer_gains());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deployment_launch_and_lethal_events_preserve_actor_identity() {
    let f = fixture();
    let mut data = f["data"].clone();
    let mut spec = f["spec"].clone();
    let enemy = spec["spawns"][0]["enemyKey"].as_str().unwrap();
    data["wave"][enemy]["maxHp"] = json!(1_000_000);
    let row = data["unit"]["units"][0][0].clone();
    let mut waiting = spec["players"][0]["units"][0].clone();
    waiting["uid"] = json!(99);
    waiting["isInBattle"] = json!(false);
    spec["players"][0]["units"].as_array_mut().unwrap().push(waiting);
    data["unit"]["units"][0]
        .as_array_mut()
        .unwrap()
        .push(row.clone());
    data["unit"]["units"][0][0]["definition"]["bonds"] = json!(["testBond"]);
    spec["spawns"][0]["time"] = json!(0);
    let registry = Registry {
        unit: simcore_units::load,
        unit_hooks: |_| {},
        effects: simcore_effects::prepare_player_rows,
        land: None,
        effect_hooks: |h| {
            h.on_deploy.on(0, false, |b, i, initial| {
                if !initial {
                    return;
                }
                assert_eq!(i, 0);
                assert_eq!(
                    b.pieces_at_deploy(initial)
                        .map(|(i, _)| i)
                        .collect::<Vec<_>>(),
                    [0, 1]
                );
                assert_eq!(b.active_pieces().count(), 1);
                assert!(b.actors()[i].bonds.iter().any(|s| s == "testBond"));
                assert!(b.actors()[i].profession().is_some());
            });
        },
        stage: simcore_stages::build,
        waves: simcore_enemies::REGISTRY,
    };
    let mut b = Battle::with_registry(registry, &spec, &data, &data["effect"]).unwrap();
    b.advance_tick();
    let foe = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let shot = b.snapshot_targets(0, &[foe]);
    assert_eq!(shot.targets[0].actor, foe);
    assert_eq!(shot.attack, b.actors()[0].s.atk);
    if let Some(blocker) = b.actors()[foe].blocker {
        assert!(b.actors()[blocker].device);
        b.knock_out(blocker);
    }
    let mut mobile = simcore_units::from_data(&row, "full").unwrap();
    mobile.profile.damage = DamageType::Phys;
    mobile.range = vec![[0, 0]];
    mobile.profile.no_attack = false;
    mobile.skill = None;
    // the probe checks the launch hook on its next attack: no wind-up data, so it
    // launches on the tick it attacks
    mobile.attack_windup = None;
    mobile.stats.block_count = 1.;
    let (x, y) = shot.targets[0].position;
    let tile = b.actors()[foe].tile();
    let mobile = Rc::new(mobile);
    let id = b
        .spawn_token(
            Rc::clone(&mobile),
            json!("probe"),
            Some(0),
            tile,
            SummonPlacement::Mobile { x, y },
        )
        .unwrap();
    assert_eq!(b.start_pursuit(id, 0.75, 2., false, true).unwrap(), [foe]);
    b.search_blockees(id);
    assert_eq!(b.actors()[foe].blocker, Some(id));
    assert!(b.start_pursuit(id, 0.75, 2., false, true).is_err());
    assert_eq!(b.current_range_targets(id, true, false, None, 1), [foe]);
    b.hooks_mut()
        .on_before_attack_launch
        .on(1, false, |b, i, targets, _| {
            if b.actors()[i].is_summon() && targets.iter().any(|&j| b.actors()[j].is_enemy()) {
                note(b, "launch");
            }
        });
    // It launches on the tick after its entrance.
    for _ in 0..30 {
        b.advance_tick();
    }
    assert!(
        !b.content()
            .get::<Events>()
            .is_some_and(|v| v.0.contains(&"launch"))
    );
    b.advance_tick();
    assert!(
        b.content()
            .get::<Events>()
            .is_some_and(|v| v.0.contains(&"launch"))
    );
    b.hooks_mut()
        .on_kill_victim
        .on(0, true, |b, killer, victim| {
            assert_eq!(killer, None);
            assert!(b.actors()[victim].alive);
            assert_eq!(b.actors()[victim].hp(), 0.);
            b.actors_mut()[victim].set_full();
        });
    b.knock_out(foe);
    assert!(b.actors()[foe].alive);
    b.knock_out(foe);
    assert!(!b.actors()[foe].alive);
    assert!(b.actors()[id].blocked_count() == 0);
    let ally_target = b
        .spawn_token(
            mobile,
            json!("ally target"),
            Some(0),
            tile,
            SummonPlacement::Mobile { x, y },
        )
        .unwrap();
    b.set_ally_target(ally_target, true);
    assert!(b.force_attack(id, None, false));
    assert_eq!(shot.targets[0].deployment, b.actors()[foe].deployment());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mutable_combat_events_follow_settlement_order() {
    use simcore_engine::engine::{AttackType, StatusEvent};
    use simcore_model::combat::Status;

    let f = fixture();
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.advance_tick();
    let h = b.hooks_mut();
    h.on_damage_hit.on(1, false, |b, target, d| {
        if !d.tags.contains(&"probe") {
            return;
        }
        assert_eq!(target, 0);
        assert_eq!(d.source, None);
        assert_eq!(d.credit, Some(0));
        d.multiplier *= 2.;
        note(b, "hit");
    });
    h.on_damage_calculate.on(0, false, |b, _, d| {
        if d.tags.contains(&"base") {
            d.amount = 13.;
            note(b, "calculate");
        } else {
            assert!(!d.tags.contains(&"probe"));
        }
    });
    h.on_damage_taken.on(1, false, |b, _, d, n| {
        if d.tags.contains(&"probe") {
            assert_eq!(n, 10.);
            note(b, "damage");
        }
        if d.tags.contains(&"base") {
            assert_eq!(n, 13.);
            note(b, "base damage");
        }
    });
    let before = b.actors()[0].hp();
    let mut d = crate::support::ordinary_damage(None, DamageType::True, 5.);
    d.credit = Some(0);
    d.tags.push("probe");
    b.deal_damage(0, d);
    let mut d = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
    d.attack_type = AttackType::Addition;
    d.tags.push("base");
    b.deal_damage(0, d);
    assert_eq!(b.actors()[0].hp(), before - 23.);
    assert_eq!(
        b.content().get::<Events>().unwrap().0,
        ["hit", "damage", "calculate", "base damage"]
    );
    b.hooks_mut().on_before_status.on(0, false, |_, src, _, s| {
        assert_eq!(src, None);
        if s.status == Status::Stun {
            s.cancel = true;
        } else {
            s.duration *= 2.;
            s.value = Some(0.25);
        }
    });
    b.hooks_mut()
        .on_status_applied
        .on(0, false, |b, _, target, s, new| {
            assert_eq!(target, 0);
            assert_eq!(s.value, Some(0.25));
            assert_eq!(s.duration, if new { 4. } else { 2. });
            note(b, if new { "entered" } else { "refreshed" });
        });
    assert!(!b.apply_status(None, 0, StatusEvent::new(Status::Stun, 1.)));
    assert!(b.apply_status(None, 0, StatusEvent::new(Status::Bind, 2.)));
    assert!(b.apply_status(None, 0, StatusEvent::new(Status::Bind, 1.)));
    assert_eq!(
        b.actors()[0]
            .buffs()
            .iter()
            .find(|v| v.key == "bind")
            .unwrap()
            .left,
        4.
    );
    b.hooks_mut().on_damage_taken.on(1, false, |b, _, d, _| {
        if d.kind == DamageType::Element {
            note(b, "gauge");
        }
        if d.tags.contains(&"burst") {
            assert_eq!(d.source, None);
            assert_eq!(d.credit, Some(0));
            note(b, "burst damage");
        }
    });
    b.hooks_mut()
        .on_element_burst
        .on(0, false, |b, src, credit, target, el| {
            assert_eq!((src, credit, el), (Some(0), Some(0), "burn"));
            assert!(!b.actors()[target].flag(Flag::BurstLock));
            note(b, "burst");
            let mut d = crate::support::ordinary_damage(src, DamageType::Element, 1000.);
            d.element = Some("burn");
            b.deal_damage(target, d);
        });
    b.hooks_mut()
        .on_fatal
        .on(100, false, |b, t, _, _, outcome| {
            assert_eq!(b.actors()[t].hp(), 0.);
            outcome.hold();
            note(b, "fatal");
        });
    let mut d = crate::support::ordinary_damage(Some(0), DamageType::Element, 1000.);
    d.element = Some("burn");
    b.deal_damage(0, d);
    let seen = &b.content().get::<Events>().unwrap().0;
    assert_eq!(
        &seen[4..9],
        ["entered", "refreshed", "gauge", "burst", "burst damage"]
    );
    assert!(b.actors()[0].flag(Flag::BurstLock));
    b.deal_skill_damage(
        0, 0, DamageType::True, 1e8,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert_eq!(b.actors()[0].hp(), 1.);
    assert!(b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn second_seat_ration_and_hand_over_use_its_own_roster() {
    let f = fixture();
    let mut spec = f["spec"].clone();
    let mut data = f["data"].clone();
    spec["kind"] = json!("unite");
    spec["rect"]["c1"] = json!(18);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    spec["spawns"][0]["time"] = json!(0);

    let mut helper = spec["players"][0].clone();
    helper["playerId"] = json!("ai_1");
    helper["seat"] = json!(1);
    helper["colOffset"] = json!(8);
    helper["units"][0]["items"] = json!(["chess_item_3_04_e_b"]);
    let mut held = helper["units"][0].clone();
    held["items"] = json!([]);
    held["uid"] = json!(2);
    held["idx"] = json!(0);
    held["bonds"] = json!([]);
    helper["bench"] = json!([held]);
    helper["commandMarks"] = json!([{"uid":1,"tag":"test-reserve"}]);
    spec["players"].as_array_mut().unwrap().push(helper);

    let mut row = data["unit"]["units"][0][0].clone();
    row["definition"]["bonds"] = json!(["testBond"]);
    data["unit"]["units"] = json!([[row.clone()], [row.clone()]]);
    data["unit"]["bench"] = json!([[], [row]]);
    data["cells"] = json!(vec![87; 19 * 21]);
    let ration = &mut data["effect"]["equipment"]["chess_item_3_04_e_b"]["buffs"][0]["p"];
    ration["sp_each_person"] = json!(1);
    data["effect"]["effects"]["test-reserve"] = json!([{"bbKey":"act3autochess_band22_buff"}]);

    let mut battle = support::build(&spec, &data).unwrap();
    battle.advance_tick();
    let [left, right] = &battle.actors()[..2] else {
        unreachable!()
    };
    assert!(left.alive && right.alive);
    assert_eq!(right.skill_points() - left.skill_points(), 1.);

    let foe = battle.actors().iter().position(|a| a.is_enemy()).unwrap();
    battle.deal_skill_damage(
        foe, 0, DamageType::True, 1.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    let arrived = |b: &simcore_engine::engine::Battle| b.actors().iter().position(|a| *a.uid() == json!(2));
    assert!(battle.actors()[0].alive && battle.actors()[1].alive && arrived(&battle).is_none());
    battle.deal_skill_damage(
        foe, 1, DamageType::True, 1.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    assert!(battle.actors()[0].alive && !battle.actors()[1].alive);
    let held = &battle.actors()[arrived(&battle).unwrap()];
    assert!(held.alive);
    assert_eq!(held.field_seat(), Some(1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn buff_pass_advances_extended_instance_and_skips_replacement() {
    use simcore_engine::engine::StatusEvent;
    use simcore_model::combat::Status;

    let fixture = fixture();
    let mut battle = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    battle.advance_tick();
    let mut refresh = Buff::new("test:refresh", Value::Null);
    refresh.left = DT;
    refresh.on_expire = Some(|b, i, _| {
        b.apply_status(None, i, StatusEvent::new(Status::Silence, 2.));
        b.apply_strongest(i, "protect", 2., 0.25, json!({"physTakenMul":0.75}), None);
    });
    battle.actor_mut(0).put(refresh);
    battle.apply_status(None, 0, StatusEvent::new(Status::Silence, 1.));
    battle.apply_strongest(0, "protect", 1., 0.1, json!({"physTakenMul":0.9}), None);
    let lookup = |b: &Battle, key| {
        let buff = b.actors()[0].buffs().iter().find(|f| f.key == key).unwrap();
        (buff.seq, buff.left)
    };
    let (silence_id, _) = lookup(&battle, "silence");
    let (protect_id, _) = lookup(&battle, "protect");

    battle.advance_tick();
    assert_eq!(lookup(&battle, "silence"), (silence_id, 2. - DT));
    let (replacement, left) = lookup(&battle, "protect");
    assert_ne!(replacement, protect_id);
    assert_eq!(left, 2.);

    battle.advance_tick();
    assert_eq!(lookup(&battle, "silence"), (silence_id, 2. - DT - DT));
    assert_eq!(lookup(&battle, "protect"), (replacement, 2. - DT));
}

// Each hit starts its own ten bleed pulses. A
// later hit cannot cancel the earlier bleed.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deferred_bleeds_run_independently() {
    let mut fixture = fixture();
    fixture["spec"]["spawns"][0]["time"] = json!(18.);
    let mut b = support::build(&fixture["spec"], &fixture["data"]).unwrap();
    b.advance_tick();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |_, _, event, _| {
            assert!(!event.tags.contains(&"bond:ursus"));
        });
    let before = b.actors()[0].hp();
    b.schedule_deferred_bleed(0, 0, 1.);
    for _ in 0..45 {
        b.advance_tick();
    }
    b.schedule_deferred_bleed(0, 0, 1.);
    while b.time() < 15. {
        b.advance_tick();
    }
    assert!(b.actors()[0].is_alive());
    assert_eq!(before - b.actors()[0].hp(), 20.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hit_counters_only_run_applied_actions_for_accepted_modifiers() {
    let field = fixture();
    for (flags, kind, loss, applied) in [
        (json!({"hitCountArts":true}), DamageType::Phys, 0., false),
        (json!({"hitCountArts":true}), DamageType::Arts, 1., true),
        (json!({"hitCountArts":true}), DamageType::True, 1., true),
        (json!({"hitCount":true}), DamageType::Phys, 1., true),
        (
            json!({"hitCount":true,"hitCancel":true}),
            DamageType::Phys,
            1.,
            false,
        ),
    ] {
        let mut b = support::build(&field["spec"], &field["data"]).unwrap();
        b.advance_tick();
        let mut counter = Buff::new("test:counter", Value::Null);
        counter.flags = flags;
        b.actor_mut(0).put(counter);
        let before = b.actors()[0].hp();
        b.hooks_mut()
            .on_damage_applied
            .on(0, false, |b, _, _, _, _| note(b, "applied"));
        let mut hit = crate::support::ordinary_damage(None, kind, 100.);
        hit.can_dodge = false;
        hit.on_applied(|b, _, _| note(b, "callback"));
        assert_eq!(b.deal_damage(0, hit), loss);
        assert_eq!(before - b.actors()[0].hp(), loss);
        let events = b
            .content()
            .get::<Events>()
            .map_or(&[][..], |e| e.0.as_slice());
        let expected: &[&str] = if applied {
            &["applied", "callback"]
        } else {
            &[]
        };
        assert_eq!(events, expected);
    }
}
