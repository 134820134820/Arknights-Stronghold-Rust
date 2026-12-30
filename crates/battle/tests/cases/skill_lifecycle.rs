// The operator skill lifecycle: start, spell, end of the cast, end of the skill. One test per rule.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{
    AttackType, Battle, Buff, SpGainOptions, SpSource, StatusEvent,
};
use simcore_model::combat::{DamageType, Status};

const SLIME: &str = "enemy_1007_slime";
const TICK: f64 = 1. / 30.;

/// The crate stage with one chess unit (its `skill` index) at (9, 6) facing right, very tanky; slimes (1e9 HP, no
/// attack) at `spawn` seconds and 30 s later (so the fight does not end when the first dies).
fn battle(pack: &Pack, chess: &str, skill: usize, spawn: f64) -> Battle {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": chess, "row": 9, "col": 6,
        "dir": "RIGHT", "items": [], "skillIndex": skill}]);
    spec["spawns"] =
        json!([{"time": spawn, "enemyKey": SLIME, "count": 2, "interval": 30, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"maxHp": 1e9, "atk": 0}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    b
}

/// Step until the first slime is out, then hold it on the tile in front of the unit. Returns its index.
fn hold_enemy(b: &mut Battle) -> usize {
    for _ in 0..30 * 30 {
        support::step(b).unwrap();
        if let Some(e) =
            (0..b.actors().len()).find(|&j| b.actors()[j].is_enemy() && b.actors()[j].is_alive())
        {
            b.actor_mut(e).set_position((7., 9.));
            let mut hold = Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove": true});
            b.actor_mut(e).put(hold);
            return e;
        }
    }
    panic!("no slime");
}

fn until(b: &mut Battle, t: f64) {
    while b.time() < t - 1e-9 {
        assert!(b.result.is_none(), "the fight ended at {}", b.time());
        support::step(b).unwrap();
    }
}

/// Fill the unit's SP and step until its next cast starts; the time of that tick.
fn cast(b: &mut Battle) -> f64 {
    let before = b.actors()[0].skill_casts();
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    while b.actors()[0].skill_casts() == before {
        assert!(
            b.time() < 60. && b.fault().is_none(),
            "no cast by {} ({:?})",
            b.time(),
            b.fault()
        );
        support::step(b).unwrap();
    }
    b.time()
}

fn stun(b: &mut Battle, span: f64) {
    b.apply_status(None, 0, StatusEvent::new(Status::Stun, span));
}

// A skill without a longer effect ends with its cast, and gives no SP until then. 复奏 S2 lasts its
// 1.5 s clip with no SP, then the SP comes again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_lasts_until_its_root_ability_finishes_with_no_sp_meanwhile_unless_the_table_allows() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_2_07_a", 1, 0.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_liesel_2"
    );
    hold_enemy(&mut b);
    let t = cast(&mut b);
    let sp0 = b.actors()[0].skill_points();
    until(&mut b, t + 0.2);
    assert!(
        b.actors()[0].active,
        "the skill ended {} s into its 1.5 s cast",
        b.time() - t
    );
    until(&mut b, t + 1.4);
    assert!(
        b.actors()[0].active,
        "the skill ended before its root ability"
    );
    assert!(
        b.actors()[0].skill_points() <= sp0 + 1e-9,
        "SP {} -> {} during the cast",
        sp0,
        b.actors()[0].skill_points()
    );
    until(&mut b, t + 1.5 + 2. * TICK);
    assert!(!b.actors()[0].active, "the skill outlived its root ability");
    let sp1 = b.actors()[0].skill_points();
    until(&mut b, t + 2.5);
    assert!(
        b.actors()[0].skill_points() > sp1 + 0.5,
        "no SP after the cast"
    );

    // This skill is the exception: it recovers SP during its own cast.
    let mut b = battle(pack, "chess_char_5_08_a", 0, 0.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_svash2_1"
    );
    hold_enemy(&mut b);
    let t = cast(&mut b);
    let sp0 = b.actors()[0].skill_points();
    crate::spell_field::probe_sp_unlock(&mut b);
    until(&mut b, t + 0.9);
    assert!(
        b.actors()[0].in_skill_state(),
        "out of SKILL before its 1 s clip ended"
    );
    assert!(
        b.actors()[0].skill_points() > sp0 + 0.5,
        "SP {} -> {} during the cast",
        sp0,
        b.actors()[0].skill_points()
    );
}

// The spell comes at the clip's strike point, or at the end of the clip that has none. 森蚺 S3's clip
// marks none: its spell comes as the opening clip ends at 1.5 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_spell_its_clip_does_not_mark_comes_at_the_tables_time() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_4_08_a", 2, 0.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_zumama_3"
    );
    hold_enemy(&mut b);
    let t = cast(&mut b);
    until(&mut b, t + 0.1);
    assert!(
        b.actors()[0].spell_pending(),
        "no spell to wait for at {} s into the cast",
        b.time() - t
    );
    until(&mut b, t + 1.4);
    assert!(b.actors()[0].spell_pending(), "the spell came before 1.5 s");
    until(&mut b, t + 1.5 + 2. * TICK);
    assert!(
        !b.actors()[0].spell_pending(),
        "the spell has not come by 1.5 s"
    );
}

// A skill that replaces the next attack searches with its own target check when it has one. 引星棘刺 S1
// looks for allies in range, the owner among them: with no enemy on the field it still casts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_replacement_skill_searches_with_its_own_trigger() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_6_01_a", 0, 60.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_thorn2_1"
    );
    support::step(&mut b).unwrap();
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    until(&mut b, 2.);
    assert!(
        b.actors()[0].skill_casts() > 0,
        "no cast with no enemy on the field"
    );
}

// A stun before the spell interrupts the cast: the spell is lost and the skill ends with it. 余 S2,
// stunned 0.1 s into its cast, before its 0.5 s spell.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_before_the_spell_ends_a_skill_state_cast_and_its_skill() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_4_07_a", 1, 0.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_yu_2"
    );
    hold_enemy(&mut b);
    let t = cast(&mut b);
    assert!(b.actors()[0].in_skill_state());
    until(&mut b, t + 0.1);
    stun(&mut b, 1.);
    until(&mut b, t + 0.1 + 2. * TICK);
    assert!(
        !b.actors()[0].in_skill_state(),
        "still in SKILL while stunned"
    );
    assert!(!b.actors()[0].spell_pending(), "the spell still waits");
    assert!(
        !b.actors()[0].active,
        "the skill runs on with its cast interrupted before the spell"
    );
}

// Some skills cannot be interrupted before their spell. 凛御银灰 S1, stunned 0.1 s into its cast, still
// makes its spell at 0.467 s (0.4 s in S2); then the stun ends the cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_uninterruptible_pre_delay_keeps_its_spell_through_a_stun() {
    let pack = support::pack();
    for (skill, spell) in [(0, 0.467), (1, 0.4)] {
        let mut b = battle(pack, "chess_char_5_08_a", skill, 0.);
        hold_enemy(&mut b);
        let t = cast(&mut b);
        until(&mut b, t + 0.1);
        stun(&mut b, 2.);
        until(&mut b, t + spell - 0.067);
        assert!(
            b.actors()[0].in_skill_state(),
            "left SKILL in an uninterruptible pre-delay"
        );
        assert!(
            b.actors()[0].spell_pending(),
            "the spell was dropped in the pre-delay"
        );
        until(&mut b, t + spell + 2. * TICK);
        assert!(!b.actors()[0].spell_pending(), "the spell has not come");
        assert!(
            !b.actors()[0].in_skill_state(),
            "still in SKILL, stunned, after the pre-delay"
        );
    }
}

// A skill that replaces an attack is still an attack, even though the unit is not in the skill
// state: a stun interrupts it before its spell (Thorns S1, spell at 0.6 s).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_replacement_outside_the_skill_state_loses_its_spell_on_stun() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_6_01_a", 0, 0.);
    hold_enemy(&mut b);
    let t = cast(&mut b);
    assert!(!b.actors()[0].in_skill_state());
    assert!(b.actors()[0].spell_pending(), "no spell to wait for");
    until(&mut b, t + 0.1);
    stun(&mut b, 2.);
    until(&mut b, t + 0.4);
    assert!(!b.actors()[0].spell_pending());
    assert!(!b.actors()[0].active);
    until(&mut b, t + 0.6 + 2. * TICK);
    assert!(
        !b.actors()[0].spell_pending(),
        "the spell has not come by 0.6 s"
    );
}

// A skill that picks its targets at the spell and finds none ends there. 塔露拉 S1: its 1.2 s cast with
// every enemy dead before its 0.333 s spell.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_spell_with_no_target_ends_the_cast_at_the_spell() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_6_16_a", 0, 0.);
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_oxi_1"
    );
    hold_enemy(&mut b);
    let t = cast(&mut b);
    assert!(b.actors()[0].in_skill_state());
    until(&mut b, t + 0.1);
    for j in 0..b.actors().len() {
        if b.actors()[j].is_enemy() && b.actors()[j].is_alive() {
            b.deal_damage(j, crate::support::ordinary_damage(None, DamageType::True, 1e13));
        }
    }
    until(&mut b, t + 0.333 + 3. * TICK);
    assert!(
        !b.actors()[0].in_skill_state(),
        "still in SKILL {} s into the cast with no target",
        b.time() - t
    );
    assert!(
        !b.actors()[0].active,
        "the skill runs on after its root ability found no target"
    );
}

// skchr_alga_2: the first hit marks the target and later hits only extend the mark. When a mark starts, this Alga's
// 2 s taunt leaves every other enemy and goes to the target.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn algas_taunt_goes_to_the_latest_target_for_its_whole_time() {
    let taunt = |b: &Battle, j: usize| -> f64 {
        b.actors()[j]
            .buffs()
            .iter()
            .filter_map(|v| v.mods()["taunt"].as_f64())
            .sum()
    };
    let hit = |b: &mut Battle, j: usize| {
        let mut event = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        event.attack_type = AttackType::Normal;
        b.deal_damage(j, event);
    };
    let mut b = battle(support::pack(), "chess_char_3_25_a", 1, 0.1);
    let first = hold_enemy(&mut b);
    until(&mut b, 31.);
    let second = (0..b.actors().len())
        .find(|&j| j != first && b.actors()[j].is_enemy() && b.actors()[j].is_alive())
        .unwrap();
    b.actor_mut(0).set_no_attack(true);
    let start = cast(&mut b);
    hit(&mut b, first);
    assert_eq!(taunt(&b, first), 1.);
    until(&mut b, start + 1.);
    hit(&mut b, first);
    until(&mut b, start + 2.8);
    assert_eq!(taunt(&b, first), 1.);
    assert!(b.actors()[first].has_catalogue_status("sluggish"));
    until(&mut b, start + 3.2);
    assert_eq!(taunt(&b, first), 0.);
    hit(&mut b, first);
    hit(&mut b, second);
    assert_eq!((taunt(&b, first), taunt(&b, second)), (0., 1.));
    hit(&mut b, first);
    assert_eq!((taunt(&b, first), taunt(&b, second)), (1., 0.));
}
