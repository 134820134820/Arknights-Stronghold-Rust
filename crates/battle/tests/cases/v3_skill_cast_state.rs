// The skill state of a cast. Only skills that switch to it play the begin animation; the skill then holds the
// caster for its clip, scaled by the playback speed, plus the escape time.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::unit_content::{CastHit, CastHold, HoldEnd, SkillCast, SpellTargets};

fn cast(skill: &str) -> Result<SkillCast, String> {
    SkillCast::of_skill(skill, &json!({}), 0.0)
}

// skchr_turdus_2's 1.5 s clip follows the attack interval but never plays slower than normal:
// at her 2.85 s interval the scale is min(1, 2.85 / 1.5) = 1, at 0.9 s it is 0.6.
#[test]
fn turdus_s2_holds_its_clip_at_the_attack_interval() {
    let c = cast("skchr_turdus_2").unwrap();
    assert!(c.switch);
    assert_eq!(
        c.hold,
        CastHold::Clip {
            t: 1.5,
            time: None,
            max_scale: 1.0
        }
    );
    assert!((c.hold.end(2.85).seconds - 1.5).abs() < 1e-9);
    assert!((c.hold.end(0.9).seconds - 0.9).abs() < 1e-9);
    assert_eq!(c.escape, 0.0);
}

// skchr_acpion_3 with targets holds for its 1.566667 s attack clip, then a 0.233 s escape time.
#[test]
fn acpion_s3_holds_its_first_child_and_its_escape_time() {
    let c = cast("skchr_acpion_3").unwrap();
    assert!(c.switch);
    assert!((c.hold.end(1.0).seconds - 1.566667).abs() < 1e-9);
    assert!((c.escape - 0.233).abs() < 1e-6);
}

// skchr_chen_3's last hit lands at the end of its 2.933333 s clip; at least 0.2 s must follow that hit,
// then comes the 0.3 s escape time.
#[test]
fn chen_s3_keeps_its_minimum_post_delay_after_the_last_hit() {
    let c = cast("skchr_chen_3").unwrap();
    assert!(
        (c.hold.end(1.0).seconds - 3.133333).abs() < 1e-6,
        "{:?}",
        c.hold
    );
    assert!((c.escape - 0.3).abs() < 1e-6);
}

// These skills do not enter the skill state: no begin animation, and the attack runs on.
#[test]
fn skills_without_switch_to_state_cast_in_place() {
    for skill in [
        "skchr_jaksel_2",
        "skcom_magic_rage[3]",
        "skcom_assist_cost[3]",
    ] {
        let c = cast(skill).unwrap();
        assert!(!c.switch, "{skill}");
        assert_eq!(c.hold, CastHold::Instant, "{skill}");
    }
}

// These skills would hold the caster until their buffs end, but a buff that switches the attack mode restarts
// the state machine: the caster leaves the skill state at once and attacks on.
#[test]
fn a_restarting_mode_switch_ends_the_skill_state() {
    for skill in [
        "skchr_closur_2",
        "skchr_horn_3",
        "skchr_jesca2_3",
        "skchr_agoat2_1",
    ] {
        let c = cast(skill).unwrap();
        assert!(c.switch, "{skill}");
        assert_eq!(
            c.hold.end(1.0),
            HoldEnd {
                seconds: 0.0,
                exit: true
            },
            "{skill}"
        );
        assert!(!c.holds_with_skill(), "{skill}");
    }
}

// skchr_titi_2's buffs switch mode without a restart, so the cast holds for the whole skill and stops attacks.
// skchr_ifrit_3 channels for the skill's 20 s duration.
#[test]
fn whole_skill_holds_last_the_skill_or_the_channel() {
    let titi = cast("skchr_titi_2").unwrap();
    assert!(titi.holds_with_skill());
    let ifrit = SkillCast::of_skill("skchr_ifrit_3", &json!({}), 20.0).unwrap();
    assert_eq!(ifrit.hold.end(1.0).seconds, 20.0);
}

// Some skills, e.g. skchr_chyue_3, reset the attack cooldown when the cast ends. skchr_turdus_2 does not: her
// clip plays 1.5 s at her 2.85 s interval while the cooldown runs the full 2.85 s, 1.35 s past the cast.
#[test]
fn ability_cooldown_runs_past_a_capped_clip_unless_reset() {
    assert!(cast("skchr_chyue_3").unwrap().reset_cd);
    let turdus = cast("skchr_turdus_2").unwrap();
    assert!(!turdus.reset_cd);
    assert!((turdus.hold.cooldown_past_cast(2.85) - 1.35).abs() < 1e-9);
    assert_eq!(turdus.hold.cooldown_past_cast(1.2), 0.0);
}

// skchr_aglna2_2 chants before the skill: a glide of 4 tiles at speed 4.8 (0.833 s), during which the takeoff
// plays, then 1 s of landing.
#[test]
fn angelina_s2_chants_until_her_glide_lands() {
    let c = cast("skchr_aglna2_2").unwrap();
    assert!((c.chant - 1.833333).abs() < 1e-6);
}

// The skill takes effect after its pre-delay. skchr_turdus_2's heal lands 0.6 s into the clip, scaled with it
// (0.6 s at a 2.85 s interval, 0.36 s at 0.9 s), and picks its targets then; skchr_meteo_2 picks its target as
// the cast begins. skchr_jaksel_2, a buff without a cast, waits one frame.
#[test]
fn the_spell_waits_the_root_abilitys_pre_delay() {
    let turdus = cast("skchr_turdus_2").unwrap();
    let hit = turdus.hit.unwrap();
    assert!(matches!(hit, CastHit::Event { .. }));
    assert!((hit.delay(2.85) - 0.6).abs() < 1e-9);
    assert!((hit.delay(0.9) - 0.36).abs() < 1e-9);
    assert_eq!(turdus.targets, SpellTargets::AtSpell);
    assert_eq!(
        cast("skchr_meteo_2").unwrap().targets,
        SpellTargets::AtStart
    );
    assert_eq!(
        cast("skchr_jaksel_2").unwrap().hit,
        Some(CastHit::Fixed(0.0))
    );
}

#[test]
fn a_skill_outside_the_season_is_an_error() {
    let error = cast("skchr_nobody_9").unwrap_err();
    assert!(error.contains("skchr_nobody_9") && error.contains("not one of this season's skills"));
}

/// The base spec with the given units and slow, harmless, unkillable slimes.
fn spec(units: Value) -> Value {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = json!({});
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 1.0e9, "def": 0, "res": 0, "moveSpeed": 0.01
    }}});
    spec
}

fn battle(pack: &Pack, chess: &str, skill: usize) -> Battle {
    let spec = spec(json!([{
        "uid": 1, "kind": "chess", "chessId": chess, "row": 10, "col": 4,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6
    }]));
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    support::step(&mut b).unwrap();
    b
}

fn skill_id(b: &Battle) -> String {
    b.actors()[0]
        .unit_content()
        .unwrap()
        .skill
        .as_ref()
        .unwrap()
        .id
        .clone()
}

/// Fill the SP and cast as soon as the operation cooldown lets it; the time of the cast.
fn cast_now(b: &mut Battle) -> f64 {
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    while !b.activate_ready_skill(0, SkillActivation::Explicit) {
        assert!(
            b.time() < 10. && b.fault().is_none(),
            "no cast by {} ({:?})",
            b.time(),
            b.fault()
        );
        support::step(b).unwrap();
    }
    b.time()
}

// The pack gives skchr_jaksel_2 a 1/3 s begin animation, but it never enters the skill state, so none plays.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jaksel_s2_has_no_begin_animation() {
    let pack = support::pack();
    let b = battle(pack, "chess_char_1_12_a", 1);
    assert_eq!(skill_id(&b), "skchr_jaksel_2");
    let k = b.actors()[0]
        .unit_content()
        .unwrap()
        .skill
        .as_ref()
        .unwrap();
    assert_eq!(k.begin_anim, 0.0);
}

// Golden Turdus casts S2 into SKILL and stays for the 1.5 s clip at her 2.85 s interval (k capped at 1).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_stays_in_the_skill_state_for_its_clip() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_3_03_b", 1);
    assert_eq!(skill_id(&b), "skchr_turdus_2");
    let cast = cast_now(&mut b);
    assert!(b.actors()[0].in_skill_state());
    while b.actors()[0].in_skill_state() {
        assert!(b.time() < cast + 3., "still in SKILL");
        support::step(&mut b).unwrap();
    }
    let held = b.time() - cast;
    assert!((held - 1.5).abs() < 0.05, "held {held}");
}

// The SP is spent and skchr_turdus_2 loses 15% of her HP as the cast starts; only the heal waits for its
// moment in the clip, 0.6 s in at her 2.85 s interval.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_pays_at_the_start_and_heals_on_the_attack_event() {
    let pack = support::pack();
    let mut b = battle(pack, "chess_char_3_03_b", 1);
    assert_eq!(skill_id(&b), "skchr_turdus_2");
    let hp = b.actors()[0].hp();
    let cast = cast_now(&mut b);
    assert!(
        b.actors()[0].skill_points() < 1.0,
        "SP {}",
        b.actors()[0].skill_points()
    );
    assert!(
        (b.actors()[0].hp() - hp * 0.85).abs() < 1.0,
        "HP {} of {hp}",
        b.actors()[0].hp()
    );
    assert!(b.actors()[0].spell_pending());
    while b.actors()[0].spell_pending() {
        assert!(b.time() < cast + 1., "no spell");
        support::step(&mut b).unwrap();
    }
    let spell = b.time() - cast;
    assert!((spell - 0.6).abs() < 0.05, "spell at {spell}");
}
