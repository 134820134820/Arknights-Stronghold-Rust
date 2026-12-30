use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, DamageEvent, Flag,
};

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", "skchr_thorns_2", "skchr_thorns_3"];
const TIDE: &str = "talent:thorns:tide";
const SPIKES: &str = "skill:thorns:spikes";
const DESTREZA: &str = "skill:thorns:destreza";
// Default ranges, used when the skill data has none.
const R3_1: &[[i32; 2]] = &[
    [1, 0],
    [1, 1],
    [1, 2],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
    [-1, 2],
];
const R3_3: &[[i32; 2]] = &[
    [1, 0],
    [1, 1],
    [1, 2],
    [1, 3],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
    [-1, 2],
    [-1, 3],
];

#[derive(Debug)]
struct Thorns {
    poison: [f64; 2],
    poison_duration: f64,
    max_stacks: usize,
    break_scale: f64,
    regen: f64,
    regen_delay: f64,
    arts_addition: f64,
    neural_ratio: f64,
    ranged_scale: f64,
    spike_grid: Vec<[i32; 2]>,
    spike_cooldown: f64,
    spike_targets: usize,
    destreza_atk: [f64; 2],
    destreza_aspd: [f64; 2],
    destreza_infinite: bool,
}

#[derive(Debug)]
struct State {
    attack_at: f64,
    spike_at: f64,
    destreza_uses: u32,
    spike_cast: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            attack_at: f64::NEG_INFINITY,
            spike_at: f64::NEG_INFINITY,
            destreza_uses: 0,
            spike_cast: 0,
        }
    }
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let skill = &d["skill"];
    let bb = &skill["bb"];
    let trait_bb = &d["traitBb"];
    let poison = &d["namedTalents"][0]["bb"];
    let tide = &d["namedTalents"][1]["bb"];
    let atk = n(bb, "atk", 0.);
    let aspd = n(bb, "attack_speed", 0.);
    match k.id.as_str() {
        "skcom_atk_up[3]" => attack_bonus(k, bb),
        "skchr_thorns_2" => {
            attack_bonus(k, bb);
            push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
            k.attack.no_attack = true;
        }
        "skchr_thorns_3" => {
            k.kind = SkillKind::Duration;
            k.range = Some(grid(&skill["rangeGrid"]).unwrap_or_else(|| R3_3.to_vec()));
            k.attack.ignore_ranged_scale = true;
            k.attack.ranged_scale_at_launch = true;
        }
        _ => return Err(format!("Thorns skill {}", k.id)),
    }
    u.install_owned_hooks = Some(install_tide);
    u.kit_config = Some(std::sync::Arc::new(Thorns {
        poison: [
            n(poison, "damage[normal]", 0.),
            n(poison, "damage[ranged]", 0.),
        ],
        poison_duration: n(poison, "duration", 3.),
        max_stacks: n(poison, "max_cnt", 1.).floor().max(1.) as usize,
        break_scale: n(poison, "ep_break_multi", 0.),
        regen: n(tide, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        regen_delay: n(tide, "delay", 2.),
        arts_addition: n(trait_bb, "atk_scale_m", 0.),
        neural_ratio: n(trait_bb, "ep_damage_ratio", 0.),
        ranged_scale: n(trait_bb, "atk_scale", 0.8),
        spike_grid: grid(&skill["rangeGrid"]).unwrap_or_else(|| R3_1.to_vec()),
        spike_cooldown: n(bb, "cooldown", 0.8),
        spike_targets: n(bb, "max_target", 4.).floor().max(1.) as usize,
        destreza_atk: [atk, n(bb, "thorns_s_3[b].atk", 2. * atk)],
        destreza_aspd: [aspd, n(bb, "thorns_s_3[b].attack_speed", 2. * aspd)],
        destreza_infinite: n(bb, "thorns_s_3[b].duration", -1.) < 0.,
    }));
    Ok(())
}

fn up(a: &Actor) -> bool {
    a.alive && !a.hidden
}

fn poison_damage(a: &Actor, c: &Thorns) -> f64 {
    c.poison[usize::from(a.enemy_definition().is_some_and(|e| e.ranged_apply_way))]
}

fn poison_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let target = &b.actors()[j];
    let Some(c) = b.actors()[i].unit_config::<Thorns>() else {
        return;
    };
    if !target.alive || !(target.hp() > 0.) {
        return;
    }
    let burst = c.break_scale > 0. && target.buffs().iter().any(|buff| buff.key == "neuralBurst");
    let mut hit = if burst {
        let mut hit = DamageEvent::from_value(
            i, DamageType::Elemental, ticker.data * c.break_scale,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        hit.element = Some("neural");
        hit
    } else {
        DamageEvent::from_value(
            i, DamageType::Arts, ticker.data,
            DamagePath::NotApplicable,
            AttackType::Buff,
        )
    };
    hit.tags = vec!["talent", "dot", "thorns:poison"];
    b.deal_damage(j, hit);
}

fn poison(b: &mut Battle, i: usize, j: usize, c: &Thorns) {
    let a = &b.actors()[j];
    let base = poison_damage(a, c);
    if !a.alive || !a.is_enemy() || !(a.hp() > 0. && base > 0. && c.poison_duration > 0.) {
        return;
    }
    let key = if c.break_scale > 0. {
        "thorns:poison".into()
    } else {
        format!("thorns:poison:{}", i + 1)
    };
    let buff = if let Some(old) = a.buffs().iter().find(|f| f.key == key) {
        let mut buff = old.clone();
        buff.left = buff.left.max(c.poison_duration);
        if c.max_stacks > 1
            && let Some(t) = buff.ticker.as_mut()
        {
            t.data = (t.data + base).min(base * c.max_stacks as f64);
        }
        buff
    } else {
        let mut buff = Buff::new(&key, Value::Null);
        buff.source = Some(i);
        buff.left = c.poison_duration;
        buff.ticker = Some(Cadence::delayed(1.).ticker(base, poison_tick));
        buff
    };
    b.actor_mut(j).put(buff);
}

fn tide(b: &mut Battle, i: usize) {
    let now = b.time();
    if b.actors()[i].in_attack_state(now) {
        b.actor_mut(i).content_mut().get_or_default::<State>().attack_at = now;
    }
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Thorns>() else {
        return;
    };
    let attack_at = a
        .content
        .get::<State>()
        .map_or(f64::NEG_INFINITY, |s| s.attack_at);
    let want = c.regen > 0. && up(a) && b.time() - attack_at >= c.regen_delay - 1e-9;
    let has = a.buffs().iter().any(|f| f.key == TIDE);
    if want && !has {
        let buff = Buff::new(TIDE, json!({"hpRegenRatio":c.regen}));
        b.actor_mut(i).put(buff);
    } else if !want && has {
        b.actor_mut(i).remove(TIDE);
    }
}

fn observe_spikes(b: &mut Battle, i: usize, _: &Buff, d: &DamageEvent, _: f64, _: bool) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Thorns>() else {
        return;
    };
    if !a.active
        || !up(a)
        || a.flag(Flag::Stun)
        || d.attack_type != AttackType::Normal
        || !d.source.is_some_and(|j| b.actors()[j].is_enemy())
    {
        return;
    }
    let now = b.time();
    let cooldown = c.spike_cooldown;
    let deployment = a.deployment();
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    if now < state.spike_at + cooldown - 1e-9 {
        return;
    }
    state.spike_at = now;
    let cast = state.spike_cast;
    // Delay before the S2 counterattack lands.
    b.after_effect(0.5, false, move |b| emit_spikes(b, i, deployment, cast));
}

fn emit_spikes(b: &mut Battle, i: usize, deployment: u32, cast: u32) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Thorns>() else {
        return;
    };
    if !a.active
        || !up(a)
        || a.flag(Flag::Stun)
        || a.deployment() != deployment
        || !a
            .content
            .get::<State>()
            .is_some_and(|s| s.spike_cast == cast)
    {
        return;
    }
    let mut targets = b.grid_targets(i, &c.spike_grid, false);
    b.sort_enemy_targets(i, &mut targets, None);
    targets.truncate(c.spike_targets);
    let amount = a.attack() * c.ranged_scale * a.mul(Attr::AtkScaleMul);
    for j in targets {
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Phys, amount,
            DamagePath::Melee,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "thorns:spike"];
        b.deal_damage(j, hit);
    }
}

fn install_tide(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().insert(State::default());
            tide(b, i);
        }
    });
    h.on_battle_start.on_owned(unit, 0, false, |b| tide(b, b.hook_owner().unwrap()));
    h.on_tick.on_owned(unit, 0, false, |b, _| tide(b, b.hook_owner().unwrap()));
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, k| {
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Thorns>() else {
            return;
        };
        if k.id == SKILLS[1] {
            a.content_mut().get_or_default::<State>().spike_cast += 1;
            let mut buff = Buff::new(SPIKES, Value::Null);
            buff.injury.observe = Some(observe_spikes);
            a.put(buff);
        } else if k.id == SKILLS[2] {
            let atk = c.destreza_atk;
            let aspd = c.destreza_aspd;
            let infinite = c.destreza_infinite;
            let state = a.content_mut().get_or_default::<State>();
            state.destreza_uses += 1;
            let phase = usize::from(state.destreza_uses >= 2);
            a.put(Buff::new(
                DESTREZA,
                json!({"atkPct":atk[phase],"aspd":aspd[phase]}),
            ));
            // S3: a negative duration means no time limit from the second use on.
            a.set_skill_time_left((phase == 0 || !infinite).then_some(k.duration));
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Thorns>().is_some() {
            let a = b.actor_mut(i);
            a.remove(DESTREZA);
            a.remove(SPIKES);
        }
    });
    h.on_damage_taken.from_kit::<Thorns>(1, false, |b, j, d, _| {
        if let Some(i) = d.source
            && let Some(c) = b.actors()[i].unit_config::<Thorns>()
            && d.kind != DamageType::Element
            && !d.tags.contains(&"hpLoss")
            && (d.is_attack() || (c.break_scale <= 0. && d.tags.contains(&"thorns:spike")))
        {
            // Retain the configuration during nested damage dispatch.
            if let Some(config) = b.actors()[i]
                .unit_content()
                .and_then(|u| u.kit_config.clone())
                && let Some(c) = config.downcast_ref::<Thorns>()
            {
                poison(b, i, j, c);
            }
        }
    });
    h.on_damage_calculate.from_kit::<Thorns>(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Thorns>() else {
            return;
        };
        if c.arts_addition > 0.
            && b.actors()[j].is_enemy()
            && b.actors()[j].hp() > 0.
            && !d.tags.contains(&"lord:rider")
        {
            let mut hit = DamageEvent::from_value(
                i, DamageType::Arts, a.attack() * c.arts_addition,
                DamagePath::NotApplicable,
                AttackType::Addition,
            );
            hit.tags = vec!["module", "addition", "thorns:lorx", "lord:rider"];
            b.deal_damage(j, hit);
        }
    });
    h.on_damage_output.from_kit::<Thorns>(0, false, |b, j, d, amount| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Thorns>() else {
            return;
        };
        if c.neural_ratio > 0.
            && b.actors()[j].is_enemy()
            && b.actors()[j].hp() > 0.
            && *amount > 0.
            && d.kind != DamageType::Element
        {
            let mut hit = DamageEvent::classified(
                Some(i), DamageType::Element, *amount * c.neural_ratio,
                DamagePath::NotApplicable,
                AttackType::None,
            );
            hit.element = Some("neural");
            hit.tags = vec!["module", "thorns:lord"];
            b.deal_damage(j, hit);
        }
    });
}
