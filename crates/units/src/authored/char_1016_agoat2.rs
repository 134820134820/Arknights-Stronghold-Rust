// server/sim/content/kits/ops/chess_char_6_20-agoat2.js — agoat2
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker, DT, Flag, hooks::Hooks};
use std::rc::Rc;

const S1: &str = "skchr_agoat2_1";
const S3: &str = "skchr_agoat2_3";
pub(super) const SKILLS: &[&str] = &[S1, "skchr_agoat2_2", S3];

#[derive(Clone, Copy, Debug)]
struct Agoat {
    ratio: f64,
    mist: f64,
    mist_duration: f64,
    mist_max: usize,
    ash_hp: f64,
    ash_cut: f64,
    ash_scale: f64,
    shots: usize,
    linger: f64,
    recovery: f64,
    veil_scale: f64,
    veil_duration: f64,
}

#[derive(Debug, Default)]
struct Healing {
    elapsed: f64,
    applying_secondary: bool,
}

#[derive(Debug)]
struct AshCut {
    seq: u64,
    cut: f64,
}

#[derive(Debug)]
struct Veil {
    source: usize,
    tiles: Vec<(i32, i32)>,
    pool: f64,
    until: f64,
}

#[derive(Debug, Default)]
struct Veils(Vec<Veil>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let mist = &d["namedTalents"][0]["bb"];
    let ash = &d["namedTalents"][1]["bb"];
    s.trigger_heal = Some(true);
    let shots = if s.id == S3 {
        // chess_char_6_20-agoat2.js textCount, then tier6.js WHOLE_FIELD (19 by 21).
        let description = d["skill"]["description"].as_str().unwrap_or_default();
        let shots = description
            .match_indices("连发")
            .find_map(|(offset, _)| {
                let prefix = &description[..offset];
                let start = prefix.trim_end_matches(|c: char| c.is_ascii_digit()).len();
                prefix[start..].parse::<usize>().ok()
            })
            .unwrap_or(1)
            .max(1);
        s.kind = SkillKind::Duration;
        s.range = Some(whole_field_grid());
        s.max_targets = Some(shots);
        s.attack.heal_scale = Some(n(bb, "attack@heal_scale", 1.));
        shots
    } else {
        0
    };
    if s.id == S1 {
        s.kind = SkillKind::Toggle;
        s.rule = SkillTrigger::SpFull;
        s.max_targets = Some(2);
        s.attack.heal_count = Some(2);
        attack_bonus(s, bb);
    } else if s.id != S3 {
        s.kind = SkillKind::Instant;
    }
    u.install_owned_hooks = Some(install_agoat);
    u.kit_config = Some(Rc::new(Agoat {
        ratio: u.profile.element_heal_ratio,
        mist: n(mist, "heal_scale", 0.),
        mist_duration: n(mist, "duration", 6.),
        mist_max: (n(mist, "max_stack_cnt", 3.) as usize).max(1),
        ash_hp: n(ash, "max_hp", 0.),
        ash_cut: n(ash, "ep_damage_resistance", 0.),
        ash_scale: if shots > 0 {
            n(bb, "talent_scale", 1.)
        } else {
            1.
        },
        shots,
        linger: n(&d["traitBb"], "attack_speed", 0.),
        recovery: n(bb, "agoat2_s_1[aura].ep_heal_ratio", 0.),
        veil_scale: n(bb, "agoat2_s_2[shield].atk_scale", 5.),
        veil_duration: n(bb, "duration", 12.),
    }));
    Ok(())
}

fn allies_in_grid(b: &mut Battle, i: usize) -> Vec<usize> {
    let mut targets = Vec::new();
    for j in 0..b.actors().len() {
        let actor = &b.actors()[j];
        if !actor.is_alive()
            || actor.is_enemy()
            || actor.is_hidden()
            || actor.is_device()
            || !b.range_tiles_of(i).any(|tile| tile == actor.tile())
        {
            continue;
        }
        if j != i {
            if b.actors()[j].flag(Flag::Isolated) {
                continue;
            }
        }
        targets.push(j);
    }
    targets
}

fn secondary_heal(b: &mut Battle, i: usize, j: usize, amount: f64) {
    if b.actors()[j].hp() < b.actors()[j].max_hp() {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Healing>()
            .applying_secondary = true;
        b.heal(i, j, amount, false);
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Healing>()
            .applying_secondary = false;
    }
}

// chess_char_6_20-agoat2.js agoat2: mist buff onTick in the heal listener.
fn mist_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let Some(c) = b.actors()[i].unit_config::<Agoat>().copied() else {
        return;
    };
    let amount = ticker.data * c.mist * buff.stacks as f64;
    b.heal_element(j, amount * c.ratio, None);
    secondary_heal(b, i, j, amount);
}

fn start(b: &mut Battle, i: usize, skill: &SkillContent) {
    let Some(c) = b.actors()[i].unit_config::<Agoat>().copied() else {
        return;
    };
    if skill.id == S1 {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Healing>()
            .elapsed = 0.;
        return;
    }
    if skill.id == S3 {
        return;
    }
    for j in allies_in_grid(b, i) {
        let atk = b.actors()[i].attack();
        b.heal_element(j, atk * c.ratio, None);
        secondary_heal(b, i, j, atk);
    }
    let veil = Veil {
        source: i,
        tiles: b.range_tiles_of(i).collect(),
        pool: b.actors()[i].attack() * c.veil_scale,
        until: b.time() + c.veil_duration,
    };
    if b.content().get::<Veils>().is_none() {
        install_veil(b);
    }
    let veils = &mut b.content_mut().get_or_default::<Veils>().0;
    veils.retain(|v| v.source != i);
    veils.push(veil);
}

fn install_veil(b: &mut Battle) {
    // chess_char_6_20-agoat2.js agoat2.skills.skchr_agoat2_2.onStart: elementHit priority -2000.
    b.hooks_mut().on_element_hit.on(-2000, false, |b, j, d| {
        if d.cancel || b.actors()[j].is_enemy() {
            return;
        }
        let tile = b.actors()[j].tile();
        let time = b.time();
        let veils = &mut b.content_mut().get_or_default::<Veils>().0;
        veils.retain(|v| v.pool > 1e-9 && time < v.until);
        for veil in veils.iter_mut().filter(|v| v.tiles.contains(&tile)) {
            let effective = d.amount * d.multiplier;
            if effective <= 0. {
                break;
            }
            let take = effective.min(veil.pool);
            veil.pool -= take;
            if take >= effective - 1e-9 {
                d.cancel = true;
                break;
            }
            d.multiplier *= (effective - take) / effective;
        }
    });
}

fn install_agoat(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Agoat>().unwrap();
    let h = b.hooks_mut();
    if c.shots > 0 {
        // chess_char_6_20-agoat2.js agoat2: S3 skill.onStart and first talent install (beforeAttack).
        h.on_before_attack
            .on_owned(i, 0, false, |b, i, _, _, profile| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let actor = &b.actors()[i];
                if actor.active && actor.unit_config::<Agoat>().is_some_and(|c| c.shots > 0) {
                    profile.element_heal_ratio *= profile.heal_scale;
                }
            });
        // S1 / S3 attack modes select their targets before every spell (_selectTargetTiming 1): the repeats go with the
        // target choice, which the engine runs at the cast and again at the strike.
        h.on_select_attack_targets
            .on_owned(i, 0, false, |b, i, targets| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let actor = &b.actors()[i];
                if actor.active
                    && let Some(config) = actor.unit_config::<Agoat>().filter(|c| c.shots > 0)
                {
                    let distinct = targets.len();
                    if distinct > 0 {
                        for j in distinct..config.shots {
                            targets.push(targets[j % distinct]);
                        }
                    }
                }
            });
    }
    if c.mist > 0. {
        // chess_char_6_20-agoat2.js agoat2: mist talent install, heal listener.
        h.on_heal.on_owned(i, 0, false, |b, i, j, _, opts| {
            let owner = b.hook_owner().unwrap();
            if i != Some(owner) {
                return;
            }
            let i = owner;
            let a = &b.actors()[i];
            let c = *a.unit_config::<Agoat>().unwrap();
            if opts.regen
                || a.content
                    .get::<Healing>()
                    .is_some_and(|h| h.applying_secondary)
            {
                return;
            }
            let atk = a.attack();
            let key = format!("agoat2:mist:{}", i + 1);
            let target = b.actor_mut(j);
            let mut buff = target
                .buffs()
                .iter()
                .find(|buff| buff.key == key)
                .cloned()
                .unwrap_or_else(|| {
                    let mut buff = Buff::new(&key, Value::Null);
                    buff.source = Some(i);
                    buff.stacks = 0;
                    buff
                });
            let acc = buff.ticker.map_or(0., |t| t.acc);
            buff.left = c.mist_duration;
            buff.stacks = (buff.stacks + 1).min(c.mist_max);
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc,
                data: atk,
                tick: mist_tick,
            });
            target.put(buff);
        });
    }
    // chess_char_6_20-agoat2.js agoat2: ash talent install, aura every 0.5 s for 0.75 s.
    b.every_owned_effect(i, 0.5, false, move |b| {
        if b.actors()[i].is_alive() {
            let scale = if b.actors()[i].active {
                c.ash_scale
            } else {
                1.
            };
            for j in allies_in_grid(b, i) {
                let mut buff = Buff::new("agoat2:ash", json!({"hpPct": c.ash_hp * scale}));
                buff.source = Some(i);
                buff.left = 0.75;
                let target = b.actor_mut(j);
                let seq = target.assign_buff_seq(&mut buff);
                target.content_mut().insert(AshCut {
                    seq,
                    cut: (c.ash_cut * scale).min(1.),
                });
                target.put(buff);
            }
        }
        true
    });
    // chess_char_6_20-agoat2.js agoat2: ash talent install, elementHit priority 20.
    b.hooks_mut()
        .on_element_hit
        .on_owned(i, 20, false, |b, j, d| {
            let actor = &b.actors()[j];
            if let Some(ash) = actor.content().get::<AshCut>()
                && ash.cut > 0.
                && actor
                    .buffs()
                    .iter()
                    .any(|buff| buff.seq == ash.seq && buff.source == b.hook_owner())
            {
                d.multiplier *= (1. - ash.cut).max(0.);
            }
        });
    if c.linger != 0. {
        b.every_owned_effect(i, 0.25, false, move |b| {
            if b.actors()[i].is_alive()
                && allies_in_grid(b, i)
                    .into_iter()
                    .any(|j| b.actors()[j].element_total() > 0.)
            {
                let mut buff = Buff::new("agoat2:linger", json!({"aspd": c.linger}));
                buff.left = 0.4;
                b.actor_mut(i).put(buff);
            }
            true
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    // chess_char_6_20-agoat2.js agoat2.skills: skchr_agoat2_1 and skchr_agoat2_2 onStart.
    h.on_skill_open.on(0, false, start);
    // chess_char_6_20-agoat2.js agoat2.skills.skchr_agoat2_1.onTick.
    h.on_skill_tick.on_kit::<Agoat>(|b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Agoat>().copied() else {
            return;
        };
        if skill.id != S1 {
            return;
        }
        let state = b.actor_mut(i).content_mut().get_or_default::<Healing>();
        state.elapsed += DT;
        if state.elapsed + 1e-9 < 1. {
            return;
        }
        state.elapsed -= 1.;
        let amount = b.actors()[i].attack() * c.recovery;
        for j in allies_in_grid(b, i) {
            b.heal_element(j, amount, None);
        }
    });
}
