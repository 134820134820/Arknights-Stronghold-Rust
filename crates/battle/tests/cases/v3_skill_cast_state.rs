// The skill state of a cast. Only skills that switch to it play the begin animation; the skill then holds the
// caster for its clip, scaled by the playback speed, plus the escape time.
use simcore_model::wave_content::Frame;
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff, Flag, SkillActivation, SpGainOptions, SpSource};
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
    assert_eq!(c.hold.end(0.9).seconds, f64::from(0.9_f32 / 1.5) * 1.5);
    assert_eq!(c.escape, 0.0);
}

// skchr_acpion_3 with targets holds for its 1.566667 s attack clip, then a 0.233 s escape time.
#[test]
fn acpion_s3_holds_its_first_child_and_its_escape_time() {
    let c = cast("skchr_acpion_3").unwrap();
    assert!(c.switch);
    assert!((c.hold.end(1.0).seconds - 47. / 30.).abs() < 1e-6);
    assert!((c.escape - 0.233).abs() < 1e-6);
}

// skchr_chen_3's last hit lands at the end of its 2.933333 s clip; at least 0.2 s must follow that hit,
// then comes the 0.3 s escape time.
#[test]
fn chen_s3_keeps_its_minimum_post_delay_after_the_last_hit() {
    let c = cast("skchr_chen_3").unwrap();
    assert!(
        (c.hold.end(1.0).seconds - 94. / 30.).abs() < 1e-6,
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

// skchr_aglna2_2 chants before the skill: the takeoff (0.333 s), a glide of 4 tiles at speed 4.8 along its curve
// (23 frames), then the end of the takeoff (1 s).
#[test]
fn angelina_s2_chants_until_her_glide_lands() {
    let c = cast("skchr_aglna2_2").unwrap();
    assert!((c.chant - 2.1).abs() < 1e-6);
}

// The skill takes effect after its pre-delay. skchr_turdus_2's heal lands 0.6 s into the clip, scaled with it
// (0.6 s at a 2.85 s interval, 0.36 s at 0.9 s), and picks its targets then; skchr_meteo_2 picks its target as
// the cast begins. skchr_jaksel_2, a buff without a cast, waits one frame.
#[test]
fn the_spell_waits_the_root_abilitys_pre_delay() {
    let turdus = cast("skchr_turdus_2").unwrap();
    let hit = turdus.hit.unwrap();
    assert!(matches!(hit, CastHit::Event { .. }));
    // The event is passed on the frame after it: 18 frames at 0.6 s, 10.8 at 0.36 s.
    assert_eq!([2.85, 0.9].map(|interval| hit.delay(Frame::FIELD, interval)), [19, 11]);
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
    assert!((spell - 19. / 30.).abs() < 0.05, "spell at {spell}");
}

/// Times at which unit 0 releases an attack.
#[derive(Debug, Default)]
struct Strikes(Vec<f64>);

fn watch_strikes(b: &mut Battle) {
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            b.content_mut().get_or_default::<Strikes>().0.push(now);
        }
    });
}

fn strikes_since(b: &Battle, start: f64) -> Vec<i32> {
    b.content()
        .get::<Strikes>()
        .map(|s| s.0.iter().map(|t| ((t - start) * 30.).round() as i32).collect())
        .unwrap_or_default()
}

// skchr_yu_3 leaves the SKILL state as its opening clip (1.6 s) ends, though its aura lasts the skill's 40 s:
// she attacks through the skill. skchr_yu_2 keeps its whole clip.
#[test]
fn yu_s3_leaves_the_skill_state_with_its_opening_clip() {
    let c = SkillCast::of_skill("skchr_yu_3", &json!({}), 40.0).unwrap();
    let end = c.hold.end(1.6);
    assert!(end.exit, "{:?}", c.hold);
    assert!((end.seconds - 1.6).abs() < 1e-9);
    let c = SkillCast::of_skill("skchr_yu_2", &json!({}), 0.0).unwrap();
    assert_eq!(c.hold.end(1.6), HoldEnd { seconds: 1.6, exit: false });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_attacks_through_s3_and_recovers_sp_as_it_ends() {
    let mut b = crate::spell_field::field("chess_char_4_07_a", 2);
    watch_strikes(&mut b);
    // her range is her own tile
    while b.actors()[0].blocked_enemies().is_empty() {
        support::step(&mut b).unwrap();
    }
    crate::spell_field::cast(&mut b);
    let start = b.time();
    b.content_mut().get_or_default::<Strikes>().0.clear();
    let (mut end, mut sp) = (None, None);
    crate::spell_field::probe_sp_unlock(&mut b);
    for f in 1..=1400 {
        support::step(&mut b).unwrap();
        let a = &b.actors()[0];
        if !a.active {
            end.get_or_insert(f);
        }
        if a.skill_points() > 0. {
            sp.get_or_insert(f);
        }
    }
    let (end, sp) = (end.unwrap(), sp.unwrap());
    let during: Vec<_> = strikes_since(&b, start)
        .into_iter()
        .filter(|&f| f <= end)
        .collect();
    // none in the 48-frame clip, the first within a wind-up of it, then one per attack interval
    assert!((48..=66).contains(&during[0]), "{during:?}");
    assert!(during.len() >= 20, "{during:?}");
    assert!((0..=1).contains(&(sp - end)), "end {end}, SP {sp}");
}

/// The frame after the cast on which skchr_judge_1's hammer lands with `charges` stored.
fn judge_hammer(charges: usize) -> (i32, bool) {
    let mut b = crate::spell_field::field("chess_char_4_16_a", 0);
    watch_strikes(&mut b);
    let k = b.actors()[0].skill_definition().unwrap().clone();
    assert!(k.charges > 1);
    let j = crate::spell_field::enemy(&b);
    for _ in b.actors()[0].charges()..charges.min(k.charges) {
        b.add_skill_charge(0);
    }
    let casts = b.actors()[0].skill_casts();
    let mut start = None;
    for _ in 0..200 {
        support::step(&mut b).unwrap();
        if start.is_none() && b.actors()[0].skill_casts() > casts {
            start = Some(b.time());
            b.content_mut().get_or_default::<Strikes>().0.clear();
        }
        if let Some(start) = start
            && let Some(&f) = strikes_since(&b, start).first()
        {
            return (f, b.actors()[j].flag(Flag::Stun));
        }
    }
    panic!("no hammer");
}

// At full charges the hammer lands 0.3 s into the attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn judge_s1_strikes_faster_with_every_charge_stored() {
    let (full, stunned) = judge_hammer(9);
    let (single, _) = judge_hammer(1);
    assert!(stunned);
    assert_eq!((full, single), (9, 17));
}

// With every charge stored she plays the shorter clip, also while silence keeps the skill from replacing the attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn judge_attacks_faster_with_every_charge_stored() {
    let wait = |full: bool| {
        let mut b = crate::spell_field::field("chess_char_4_16_a", 0);
        let mut silence = Buff::new("test:silence", serde_json::Value::Null);
        silence.flags = serde_json::json!({"silence":true});
        b.actor_mut(0).put(silence);
        let k = b.actors()[0].skill_definition().unwrap().clone();
        if full {
            for _ in b.actors()[0].charges()..k.charges {
                b.add_skill_charge(0);
            }
        }
        let casts = b.actors()[0].skill_casts();
        watch_strikes(&mut b);
        let start = b.time();
        // the attack under way began before the charges
        while strikes_since(&b, start).len() < 2 {
            support::step(&mut b).unwrap();
            assert!(b.time() < start + 5.);
        }
        assert_eq!(b.actors()[0].skill_casts(), casts);
        strikes_since(&b, start)[1]
    };
    assert_eq!(wait(false) - wait(true), 8);
}

// 30 frames of the skill's opening, 10 of the takeoff, the 23-frame glide, 30 of the takeoff's end.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_s2_opens_93_frames_after_the_cast() {
    let mut b = crate::spell_field::field("char_1015_aglna2", 1);
    crate::spell_field::cast(&mut b);
    // the cast came after a frame: the first step is its frame 0
    let open = (0..200)
        .find(|_| {
            support::step(&mut b).unwrap();
            b.actors()[0].active
        })
        .unwrap();
    assert_eq!(open, 93);
}
