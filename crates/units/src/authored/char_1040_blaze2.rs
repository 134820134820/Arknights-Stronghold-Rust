// server/sim/content/kits/ops/chess_char_5_03-blaze2.js — chess_char_5_03_a.
use super::{tier5::*, *};
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, BuffTicker, DT, DamageEvent, Flag, HealOptions, SpGainOptions, SpSource,
    stage::COLS,
};
use std::rc::Rc;

// chess_char_5_03-blaze2.js chess_char_5_03_a: skills keys and the S3 install gate.
const S1: &str = "skchr_blaze2_1";
const S2: &str = "skchr_blaze2_2";
const S3: &str = "skchr_blaze2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const NEARBY_RADIUS: f64 = 1.7; // chess_char_5_03-blaze2.js NEARBY_RADIUS.
const SPLASH_RADIUS: f64 = 1.7; // chess_char_5_03-blaze2.js BLAZE_S3_SPLASH.
const MELT_ATK: &str = "blaze2:meltAtk"; // upstream dev chess_char_5_03-blaze2.js 熔点引爆 module buff.
const DOWNED: &str = "blaze2:downed"; // chess_char_5_03-blaze2.js chess_char_5_03_a fatal listener.

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum SelectedSkill {
    Aid,
    Ground,
    Ammo,
}

#[derive(Debug, Copy, Clone)]
struct Blaze {
    skill: SelectedSkill,
    arts: f64,
    burn: f64,
    radius: f64,
    duration: f64,
    interval: f64,
    move_mul: f64,
    hp_cost: f64,
    burn_bonus: f64,
    ammo: usize,
    refill: usize,
    melt: f64,
    heal: f64,
    regen: f64,
    stun: f64,
    shield: f64,
    burst_scale: f64,
    burst_sp: f64,
    melt_atk: f64,
    melt_duration: f64,
    /// uniequip_003_blaze2 talentChanges -1 (blaze2_e_003_t[inverse]): the downed counter's ATK scale, its burn
    /// share of the arts damage dealt, and the SP on revival. Zero without that module.
    counter: f64,
    counter_burn: f64,
    revive_sp: f64,
}

#[derive(Debug, Default)]
struct State {
    downed: bool,
    tiles: Option<Vec<u16>>,
    elapsed: f64,
}

// chess_char_5_03-blaze2.js chess_char_5_03_a: skills and the default ammo skill.
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let melt = &d["namedTalents"][0]["bb"];
    let rebirth = &d["namedTalents"][1]["bb"];
    let skill = match s.id.as_str() {
        S1 => {
            s.kind = if s.charges > 1 {
                SkillKind::Charges
            } else {
                SkillKind::Instant
            };
            SelectedSkill::Aid
        }
        S2 => {
            s.kind = SkillKind::Duration;
            s.max_targets = Some(n(bb, "attack@max_target", 3.).max(1.) as usize);
            SelectedSkill::Ground
        }
        _ => {
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "attack@trigger_time", 18.) as usize;
            s.attack.enabled = true;
            s.attack.splash_radius = Some(SPLASH_RADIUS);
            SelectedSkill::Ammo
        }
    };
    if skill != SelectedSkill::Aid {
        attack_bonus(s, bb);
        bat_layered(
            &d["skill"],
            &mut s.mods,
            bat_pct(n(bb, "base_attack_time", 0.), u.stats.bat),
        );
        s.range = grid(&raw["rangeGrid"]);
    }
    u.install_owned_hooks = Some(install_owned);
    u.kit_config = Some(Rc::new(Blaze {
        skill,
        arts: n(bb, "atk_scale", 0.),
        burn: n(
            bb,
            if skill == SelectedSkill::Aid {
                "element_multiplier"
            } else {
                "element_damage_scale"
            },
            0.,
        ),
        radius: n(bb, "range_radius", 1.5),
        duration: n(bb, "max_duration", 20.),
        interval: n(bb, "interval", 1.).max(0.1),
        // template blaze2_s_2[on_tile] CreateBuff blaze2_s_2[slow]: MOVE_SPEED MULTIPLIER (movePct v).
        move_mul: n(bb, "move_speed", 0.),
        hp_cost: n(
            bb,
            if skill == SelectedSkill::Ground {
                "attack@hp_ratio"
            } else {
                "lose_hp_scale"
            },
            0.,
        ),
        burn_bonus: n(bb, "attack@atk_scale", 0.),
        ammo: s.ammo,
        refill: n(bb, "ammo_recover", 0.) as usize,
        melt: n(melt, "ep_damage_scale", 0.),
        heal: n(melt, "hp_ratio", 0.),
        regen: n(rebirth, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        stun: n(rebirth, "stun", 0.),
        shield: n(rebirth, "dynamic", 0.),
        burst_scale: n(&d["traitBb"], "damage_scale", 1.),
        burst_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
        melt_atk: n(&d["moduleTalents"], "atk", 0.),
        melt_duration: n(&d["moduleTalents"], "duration", 0.),
        counter: n(&d["moduleTalents"], "damage_scale", 0.),
        counter_burn: n(&d["moduleTalents"], "ep_damage_ratio", 0.),
        revive_sp: n(&d["moduleTalents"], "sp", 0.),
    }));
    Ok(())
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default::<State>()
}

#[derive(Debug, Default)]
struct BurnReceipts(Vec<f64>);

// chess_char_5_03-blaze2.js chess_char_5_03_a: burnTiles and S1 onTick use the actual Arts damage dealt.
fn burn_hit(b: &mut Battle, i: usize, j: usize, c: Blaze, tag: &'static str) {
    let mut hit = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack() * c.arts);
    hit.is_skill = true;
    hit.tags = vec!["skill", tag];
    hit.mark::<BurnReceipts>(i);
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .push(0.);
    b.deal_damage(j, hit);
    let dealt = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .pop()
        .unwrap_or_default();
    if dealt > 0. && b.actors()[j].alive {
        let mut hit = DamageEvent::new(Some(i), DamageType::Element, dealt * c.burn);
        hit.element = Some("burn");
        hit.tags = vec!["skill", tag];
        b.deal_damage(j, hit);
    }
}

// tier5.js elementHit.
fn element_hit(b: &mut Battle, i: usize, j: usize, scale: f64, tag: &'static str) {
    let amount = b.actors()[i].attack() * scale;
    if amount > 0. && b.actors()[j].alive {
        let mut hit = DamageEvent::new(Some(i), DamageType::Elemental, amount);
        hit.element = Some("burn");
        hit.can_dodge = false;
        hit.tags = vec!["element", tag];
        b.deal_damage(j, hit);
    }
}

// chess_char_5_03-blaze2.js chess_char_5_03_a: S1 onStart installs this buff onTick.
fn aid_pulse(b: &mut Battle, bearer: usize, buff: &Buff) {
    // JS stores the caster in buff.data.src, without setting buff.source.
    let i = buff.ticker.map_or(0., |t| t.data) as usize;
    let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
        return;
    };
    for j in b.foes_in_radius(b.actors()[bearer].position(), c.radius) {
        burn_hit(b, i, j, c, "blazeAid");
    }
}

// chess_char_5_03-blaze2.js chess_char_5_03_a: skchr_blaze2_1.onStart.
fn start_aid(b: &mut Battle, i: usize, c: Blaze) {
    let mut best = None;
    for (j, a) in b.actors().iter().enumerate() {
        if a.is_operator()
            && a.alive
            && !a.hidden
            && (i == j || !a.flag(Flag::Isolated))
            && b.in_current_range(i, j)
            && best.is_none_or(|k: usize| a.max_hp() > b.actors()[k].max_hp())
        {
            best = Some(j);
        }
    }
    if let Some(j) = best {
        let mut buff = Buff::new(&format!("blaze2:aid:{}", i + 1), Value::Null);
        buff.left = c.duration;
        buff.ticker = Some(BuffTicker {
            interval: c.interval,
            acc: 0.,
            data: i as f64,
            tick: aid_pulse,
        });
        b.actor_mut(j).put(buff);
    }
}

// chess_char_5_03-blaze2.js chess_char_5_03_a.burnTiles, using tier5.js AURA_IV and AURA_DUR.
fn burn_tiles(b: &mut Battle, i: usize, c: Blaze) {
    let s = state(b, i);
    let Some(tiles) = s.tiles.as_ref().filter(|tiles| !tiles.is_empty()).cloned() else {
        return;
    };
    s.elapsed += AURA_IV;
    let damage = s.elapsed >= 1. - 1e-9;
    if damage {
        s.elapsed -= 1.;
    }
    let key = format!("blaze2:ground:{}", i + 1);
    for j in 0.. {
        let Some(a) = b.actors().get(j) else { break };
        if a.is_enemy()
            && a.alive
            && !a.hidden
            && !a.is_flying()
            && tiles.iter().any(|&key| {
                let key = i32::from(key);
                // Burning ground checks occupied tiles, without the extra attack-range collider.
                a.body_tile_reach((key / COLS, key % COLS)) == 0
            })
        {
            let mut buff = Buff::new(&key, json!({"movePct":c.move_mul}));
            buff.left = AURA_DUR;
            b.actor_mut(j).put(buff);
            if damage {
                burn_hit(b, i, j, c, "blazeGround");
            }
        }
    }
}

// chess_char_5_03-blaze2.js chess_char_5_03_a: fatal listener installs this buff onTick.
fn revive(b: &mut Battle, i: usize, buff: &Buff) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Blaze>().copied() else {
        return;
    };
    if buff
        .ticker
        .is_some_and(|t| t.data != f64::from(a.deployment()))
        || a.hp() < a.max_hp() - 1e-6
    {
        return;
    }
    let at = a.position();
    b.actor_mut(i).remove_by_seq(buff.seq);
    state(b, i).downed = false;
    for j in b.foes_in_radius(at, NEARBY_RADIUS) {
        b.status(i, j, Status::Stun, c.stun);
    }
    // blaze2_e_003_t[inverse] ON_BUFF_TRIGGER ModifySp(sp): '生命回满后复活...且自身回复8点技力'.
    if c.revive_sp > 0. {
        b.gain_skill_points(i, c.revive_sp, SpSource::Talent, SpGainOptions::default());
    }
}

// blaze2_e_003_t[inverse] ON_TAKE_DAMAGE: IsDamage, owner in mode 1 (downed), source on the enemy side ->
// FixedValueDamage MAGICAL ATK x damage_scale on the source (assignRealDamageToBB) -> ApplyElementDamage FIRE, fixed,
// that real damage x ep_damage_ratio ('相当于法术伤害30%的灼燃损伤'). A hit the barrier absorbs still counts.
fn downed_counter(b: &mut Battle, i: usize, hit: &DamageEvent) {
    let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
        return;
    };
    let Some(j) = hit.source else { return };
    if c.counter <= 0.
        || !state(b, i).downed
        || hit.tags.contains(&"hpLoss")
        || matches!(
            hit.kind,
            DamageType::Element | DamageType::Heal | DamageType::None
        )
        || !b.actors()[j].alive
        || b.actors()[j].is_enemy() == b.actors()[i].is_enemy()
    {
        return;
    }
    let mut counter = DamageEvent::new(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * c.counter,
    );
    counter.can_dodge = false;
    counter.tags = vec!["talent", "counter"];
    counter.mark::<BurnReceipts>(i);
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .push(0.);
    b.deal_damage(j, counter);
    let dealt = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .pop()
        .unwrap_or_default();
    if dealt > 0. && c.counter_burn > 0. && b.actors()[j].alive {
        let mut burn = DamageEvent::new(Some(i), DamageType::Element, dealt * c.counter_burn);
        burn.element = Some("burn");
        burn.tags = vec!["talent", "counter"];
        b.deal_damage(j, burn);
    }
}

pub(super) fn install(h: &mut Hooks) {
    // chess_char_5_03-blaze2.js chess_char_5_03_a.install: tier5.js burstSpUp and whileOn.
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
            return;
        };
        if c.burst_sp > 0. || c.skill == SelectedSkill::Ground {
            b.every_owned_effect(i, AURA_IV, false, move |b| {
                let a = &b.actors()[i];
                if a.alive && !a.hidden {
                    if c.burst_sp > 0.
                        && b.range_targets_in_index_order(i, false)
                            .iter()
                            .any(|&j| b.actors()[j].flag(Flag::BurstLock))
                    {
                        let mut buff =
                            Buff::new("blaze2:module", json!({"spRecoveryFlat":c.burst_sp}));
                        buff.left = AURA_DUR;
                        b.actor_mut(i).put(buff);
                    }
                    if c.skill == SelectedSkill::Ground {
                        burn_tiles(b, i, c);
                    }
                }
                true
            });
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: S1, S2 and ammo skill onStart.
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
            return;
        };
        if c.skill == SelectedSkill::Aid {
            start_aid(b, i, c);
        } else {
            let s = state(b, i);
            s.elapsed = 0.;
            if c.skill == SelectedSkill::Ground {
                s.tiles = Some(Vec::new());
            }
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: skchr_blaze2_2.onEnd.
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() {
            s.tiles = None;
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: skchr_blaze2_2.attack.onEachHit.
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        if impact.is_skill()
            && b.actors()[j].is_enemy()
            && let (x, y) = b.actors()[j].position()
            && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
            && let Some(tiles) = &mut s.tiles
        {
            // Match the reference’s Math.round for grid coordinates.
            let key = ((y + 0.5).floor() * f64::from(COLS) + (x + 0.5).floor()) as u16;
            if !tiles.contains(&key) {
                tiles.push(key);
            }
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: skchr_blaze2_2.onAttack.
    h.on_skill_attack_performed.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Blaze>()
            .filter(|c| c.skill == SelectedSkill::Ground)
        {
            b.lose_hp(i, b.actors()[i].max_hp() * c.hp_cost, Some(i), &[]);
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: ammo skill onTick.
    h.on_skill_tick.on_kit::<Blaze>(|b, i, _| {
        let Some(c) = b.actors()[i]
            .unit_config::<Blaze>()
            .copied()
            .filter(|c| c.skill == SelectedSkill::Ammo && c.hp_cost > 0.)
        else {
            return;
        };
        state(b, i).elapsed += DT;
        while b.actors()[i].alive && state(b, i).elapsed >= 1. {
            state(b, i).elapsed -= 1.;
            b.lose_hp(i, b.actors()[i].max_hp() * c.hp_cost, Some(i), &[]);
        }
    });
    // chess_char_5_03-blaze2.js chess_char_5_03_a: burnTiles and S1 onTick read the dealDamage return value.
    h.on_damage_applied.on(0, false, |b, j, hit, _, removed| {
        // Capture this hit's HP drop before other callbacks can change the target's HP.
        if hit.source.is_some_and(|i| hit.marked_by::<BurnReceipts>(i))
            && let Some(receipt) = b
                .actor_mut(j)
                .content_mut()
                .get_or_default::<BurnReceipts>()
                .0
                .last_mut()
        {
            *receipt = removed;
        }
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Blaze>().unwrap();
    let h = b.hooks_mut();
    h.on_element_burst
        .on_owned(owner, 0, false, |b, _, _, j, element| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if element != "burn" || !a.alive || a.hidden || !b.actors()[j].is_enemy() {
                return;
            }
            let c = *a.unit_config::<Blaze>().unwrap();
            // ON_BEFORE_EP_BREAK_START runs first: blaze2_t_1's heal and blaze2_e_002_t_2's ATK buff; the melt
            // damage is blaze2_t_1's ON_EP_BREAK_START (AdvancedApplyDamage from her current ATK), so it already
            // has this burst's +10% ATK.
            if !state(b, i).downed {
                // blaze2_t_1 HealViaMaxHpRatio _ignoreHealFree true (only the downed state blocks it).
                let options = HealOptions {
                    ignore_heal_free: true,
                    ..HealOptions::SELF
                };
                b.heal_with_options(i, i, b.actors()[i].max_hp() * c.heal, options);
            }
            if c.melt_atk > 0.
                && c.melt_duration > 0.
                && b.actors()[i].alive
                && !b.actors()[i].hidden
            {
                let mut buff = Buff::new(MELT_ATK, json!({"atkPct": c.melt_atk}));
                buff.left = c.melt_duration;
                b.actor_mut(i).put(buff);
            }
            element_hit(b, i, j, c.melt, "blazeMelt");
        });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            *state(b, i) = State::default();
        }
    });
    if c.counter > 0. {
        h.on_damage_taken.on_owned(owner, 0, false, |b, j, hit, _| {
            if b.hook_owner() == Some(j) {
                downed_counter(b, j, hit);
            }
        });
    }
    // chess_char_5_03-blaze2.js chess_char_5_03_a: rebirth talent install, fatal listener.
    h.on_fatal
        .on_owned(owner, -50, false, |b, i, _, _, prevented| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
                return;
            };
            if *prevented || state(b, i).downed {
                return;
            }
            *prevented = true;
            state(b, i).downed = true;
            if b.actors()[i].active {
                b.end_skill(i);
            }
            b.release_held(i);
            let mut buff = Buff::new(
                DOWNED,
                mods(&[("hpRegenRatio", c.regen), ("blockCnt", -99.)]),
            );
            buff.set_absorption(c.shield);
            buff.flags = json!({"disarm":true,"noHeal":true});
            buff.ticker = Some(BuffTicker {
                interval: 0.2,
                acc: 0.,
                data: f64::from(b.actors()[i].deployment()),
                tick: revive,
            });
            b.actor_mut(i).put(buff);
        });
    if c.burst_scale > 1. {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source == Some(i) {
                let c = b.actors()[i].unit_config::<Blaze>().unwrap();
                burst_damage_up(b, j, hit, c.burst_scale);
            }
        });
    }
    if c.skill == SelectedSkill::Ammo {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            // The last round can land after the skill ends.
            if hit.source == Some(i)
                && hit.is_attack
                && hit.is_skill
                && !hit.cancel
                && b.actors()[j].is_enemy()
                && b.actors()[j].in_burn_burst()
            {
                let scale = b.actors()[i].unit_config::<Blaze>().unwrap().burn_bonus;
                element_hit(b, i, j, scale, "blazeBurn");
            }
        });
        h.on_element_burst
            .on_owned(owner, 0, false, |b, _, _, _, element| {
                let i = b.hook_owner().unwrap();
                let a = b.actor_mut(i);
                if element == "burn" && a.alive && !a.hidden && a.ammo_skill_running() {
                    let c = *a.unit_config::<Blaze>().unwrap();
                    a.add_ammo(c.refill.min(c.ammo.saturating_sub(a.skill_rounds())));
                }
            });
    }
}
