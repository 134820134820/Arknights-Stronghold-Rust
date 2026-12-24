use super::*;

const PIECES: [&str; 3] = [
    "enemy_10028_vtswd",
    "enemy_10029_vtshld",
    "enemy_10030_vtwand",
];
const HELD: &str = "boss:equipHeld";
const EQUIP_CLIP: f64 = 110. / 30.;
const REPEL_CLIP: f64 = 170. / 30.;
const REPEL_EVENT: f64 = 4.3;

#[derive(Clone, Debug)]
pub(super) struct Params {
    equip: [Value; 2],
    animate: [Value; 2],
    repel: Value,
    equipment: [Value; 3],
    cost: f64,
    advance: [f64; 3],
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let equip = input.skill("equip");
    Params {
        equip: [equip.clone(), input.skill("equipA").clone()],
        animate: [input.skill("store").clone(), input.skill("storeA").clone()],
        repel: input.skill("Suicide").clone(),
        equipment: std::array::from_fn(|i| input.record["equipment"][i].clone()),
        cost: if equip.is_null() {
            f64::INFINITY
        } else {
            let n = num(equip, "spCost", 0.);
            if n > 0. { n } else { 25. }
        },
        advance: [
            input.talent_or("advance.hp_ratio", 0.),
            input.talent_or("advance.def", 0.),
            input.talent_or("advance.magic_resistance", 0.),
        ],
    }
}
#[derive(Debug)]
struct Lion {
    suicide: Option<(f64, f64)>,
    sp: f64,
    advanced: bool,
    animation: Option<f64>,
    wand: bool,
    vest_side: f64,
    vest_cut: f64,
    equip_left: f64,
    repel_left: f64,
}
#[derive(Clone, Copy, Debug)]
struct Held {
    value: f64,
    tremble: f64,
    window: f64,
    until: f64,
}

fn choose<T: Copy>(b: &mut Battle, items: &[T]) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    Some(items[(b.rng_draw() * items.len() as f64) as usize])
}

fn targets(b: &mut Battle, i: usize) -> Vec<usize> {
    let Some(definition) = b.actors()[i].enemy_definition() else {
        b.record_missing_field(i, "enemyDefinition.rangeRadius");
        return Vec::new();
    };
    let range = definition.range_radius;
    let mut targets = b.enemy_skill_targets(i, if range > 0. { range } else { 3.4 });
    targets.sort_unstable();
    targets
}

fn equipment(b: &Battle) -> Vec<(usize, usize)> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            if !a.is_alive() {
                return None;
            }
            PIECES
                .iter()
                .position(|key| *key == a.key())
                .map(|piece| (i, piece))
        })
        .collect()
}

fn can_hold(a: &Actor) -> bool {
    a.is_operator() && !a.buffs().iter().any(|buff| buff.key == HELD)
}

fn give(b: &mut Battle, j: usize, piece: usize, p: &Params) {
    let data = &p.equipment[piece];
    let mods = match piece {
        0 => json!({"atkPct":num(data, "2.atk", 0.)}),
        1 => json!({"defPct":num(data, "2.def", 0.)}),
        _ => json!({}),
    };
    let a = b.actor_mut(j);
    a.put(Buff::new(HELD, mods));
    a.content_mut().insert(Held {
        value: num(data, "2.value", 0.),
        tremble: num(data, "2.not_combat", 0.),
        window: num(data, "2.work_time", 0.),
        until: -1.,
    });
}

fn skill_damage(b: &mut Battle, i: usize, j: usize, kind: DamageType, amount: f64) {
    if amount <= 0. {
        return;
    }
    let mut damage = DamageEvent::new(Some(i), kind, amount);
    damage.is_skill = true;
    damage.can_dodge = false;
    damage.tags.push("enemyAbility");
    b.deal_damage(j, damage);
}

fn decree(b: &mut Battle, i: usize, sk: &Value, p: &Params) {
    let available = targets(b, i);
    let Some(j) = choose(b, &available) else {
        return;
    };
    let (r, c) = b.actors()[j].tile();
    let scale = num(&sk["bb"], "atk_scale", 0.);
    let in_range: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| {
            let (y, x) = a.tile();
            (b.enemy_area_selectable(i, j) && (r - y).abs() + (c - x).abs() <= 1).then_some(j)
        })
        .collect();
    for j in in_range {
        skill_damage(b, i, j, DamageType::Phys, b.actors()[i].attack() * scale);
    }
    let taken = equipment(b);
    let free: Vec<_> = [(r, c), (r + 1, c), (r - 1, c), (r, c + 1), (r, c - 1)]
        .into_iter()
        .filter_map(|tile| {
            let grid = b.battlefield();
            if !grid.inside(tile)
                || !grid.low(tile)
                || !grid.ground_passable(tile)
                || b.actors()[i].tile() == tile
                || taken.iter().any(|(j, _)| b.actors()[*j].tile() == tile)
            {
                return None;
            }
            let holder = b.ally_occupying_tile(tile);
            holder
                .is_none_or(|j| can_hold(&b.actors()[j]))
                .then_some((tile, holder))
        })
        .collect();
    if let Some((tile, holder)) = choose(b, &free)
        && let Some(piece) = choose(b, &[0, 1, 2])
    {
        if let Some(j) = holder {
            give(b, j, piece, p);
        } else {
            // The pieces carry the round's enemy multipliers like every other enemy. They are untargetable and
            // invulnerable here, so nothing reads those yet.
            let mods = b.boss_summon_mods_for(i, 1.);
            let spawn = json!({"enemyKey":PIECES[piece],"tag":"part","countInTotal":false,"mods":mods,
                "route":{"start":tile,"end":tile,"checkpoints":[{"type":"WAIT","time":99999}]}});
            b.spawn_boss_enemy(spawn, None);
        }
    }
}

fn animate(b: &mut Battle, i: usize, sk: &Value, n: usize) {
    let equipment = equipment(b);
    for &(j, piece) in &equipment[equipment.len().saturating_sub(n)..] {
        match piece {
            0 => {
                let candidates = targets(b, i);
                if let Some(target) = choose(b, &candidates) {
                    skill_damage(
                        b,
                        i,
                        target,
                        DamageType::Phys,
                        b.actors()[i].attack() * num(&sk["bb"], "atk_scale", 0.),
                    );
                }
            }
            _ => {
                let a = b.actor_mut(i);
                let Some(data) = a.content_mut().get_mut::<Lion>() else {
                    b.record_missing_field(i, "content.lion");
                    return;
                };
                if piece == 1 {
                    data.vest_side = -data.vest_side;
                    data.vest_cut = num(&sk["bb"], "damage_resistance", 0.);
                    let mut vest = Buff::new("boss:vest", Value::Null);
                    vest.set_absorption(num(&sk["bb"], "dynamic", 0.));
                    vest.persist = true;
                    a.put(vest);
                } else {
                    data.wand = true;
                }
            }
        }
        b.kill_wave_actor(j, None);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.lion.params");
            return;
        };
        let a = b.actor_mut(i);
        super::helpers::bound_leader(a);
        a.content_mut().insert(Lion {
            suicide: None,
            sp: 0.,
            advanced: false,
            animation: None,
            wand: false,
            vest_side: -1.,
            vest_cut: 0.,
            equip_left: 0.,
            repel_left: num(&p.repel, "initCooldown", 0.),
        });

        b.hooks_mut()
            .on_skill_start
            .on_owned(i, 0, false, |b, target, _| {
                let now = b.time();
                let a = b.actor_mut(target);
                if can_hold(a) {
                    return;
                }
                if let Some(held) = a.content_mut().get_mut::<Held>() {
                    held.until = now + held.window;
                }
            });
        b.hooks_mut()
            .on_damage_taken
            .on_owned(i, 0, false, |b, target, event, _| {
                let Some(source) = event.source else { return };
                if !event.is_attack
                    || !b.actors()[target].is_enemy()
                    || !b.actors()[target].is_alive()
                    || can_hold(&b.actors()[source])
                {
                    return;
                }
                let Some(&held) = b.actors()[source].content().get::<Held>() else {
                    return;
                };
                if held.value > 0. && b.time() <= held.until + 1e-9 {
                    b.deal_damage(
                        target,
                        DamageEvent::new(Some(source), DamageType::Arts, held.value),
                    );
                    b.status(source, target, Status::Tremble, held.tremble);
                }
            });
    }),
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.lion.params");
            return;
        };
        let now = b.time();
        let equipped = !equipment(b).is_empty();
        let a = b.actor_mut(i);
        let ratio = a.effective_hp_ratio();
        let can_cast = super::helpers::observe_attack_state(a, now);
        let Some(state) = a.content_mut().get_mut::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        // When the cast ends, normally or interrupted, the boss dies.
        if state.suicide.is_some_and(|(end, _)| !can_cast || now + 1e-9 >= end) {
            let (_, amount) = state.suicide.take().unwrap();
            b.lose_boss_life(amount);
            b.kill_wave_actor(i, None);
            return;
        }
        let advance = !state.advanced && ratio <= p.advance[0];
        state.advanced |= advance;
        state.equip_left -= DT;
        state.repel_left -= DT;
        let mut animation = None;
        if can_cast {
            state.sp += DT;
            if !equipped {
                state.animation = None;
            } else if now >= *state.animation.get_or_insert(now + 2.) {
                let adv = state.advanced && !p.animate[1].is_null();
                animation = Some((
                    usize::from(adv),
                    if adv {
                        num(&p.animate[1]["bb"], "max_target", 2.) as usize
                    } else {
                        1
                    },
                ));
                state.animation = Some(now + if p.cost.is_finite() { p.cost } else { 2. });
            }
        }
        if advance {
            let mut buff = Buff::new(
                "boss:advance",
                json!({"defPct":p.advance[1],"resFlat":p.advance[2]}),
            );
            buff.persist = true;
            a.put(buff);
        }
        if let Some((form, n)) = animation {
            animate(b, i, &p.animate[form], n);
        }
    }),
    attack_turn: Some(|b, i, ability, own| {
        if own {
            return None;
        }
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.lion.params");
            return None;
        };
        let now = b.time();
        let a = &b.actors()[i];
        if !a.can_cast_enemy_skill(now, false) {
            return None;
        }
        let Some(state) = a.content().get::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return None;
        };
        let equip_ready = state.equip_left <= 1e-9 && state.sp >= p.cost;
        let repel = state.repel_left <= 1e-9 && !p.repel.is_null() && can_cast_skill(a, now, "Suicide");
        let equip = equip_ready && !targets(b, i).is_empty();
        let use_equip = match (equip, repel) {
            (true, true) => {
                match num(&p.equip[0], "priority", 0.).total_cmp(&num(&p.repel, "priority", 0.)) {
                    std::cmp::Ordering::Equal => b.rng_draw() < 0.5,
                    order => order.is_gt(),
                }
            }
            (true, false) => true,
            (false, true) => false,
            _ => return None,
        };
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return None;
        };
        if use_equip {
            let advanced = state.advanced && !p.equip[1].is_null();
            state.equip_left = EQUIP_CLIP;
            state.sp = 0.;
            decree(b, i, &p.equip[usize::from(advanced)], p);
            Some(EQUIP_CLIP)
        } else {
            state.repel_left = (num(&p.repel, "cooldown", 0.) + REPEL_CLIP).max(DT);
            state.suicide = Some((now + REPEL_CLIP, num(&p.repel["bb"], "value", 0.).abs()));
            let scale = num(&p.repel["bb"], "atk_scale", 0.);
            // The hit lands at REPEL_EVENT, not as the cast begins, and is lost if the lion cannot finish the
            // cast.
            let started = b.time();
            b.after_effect(REPEL_EVENT, false, move |b| {
                if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), started) {
                    return;
                }
                let targets: Vec<_> = (0..b.actors().len())
                    .filter(|&target| b.enemy_area_selectable(i, target))
                    .collect();
                for target in targets {
                    skill_damage(
                        b,
                        i,
                        target,
                        DamageType::Arts,
                        b.actors()[i].attack() * scale,
                    );
                }
            });
            Some(REPEL_CLIP)
        }
    }),
    incoming: Some(|b, i, _, hit| {
        let Some(source) = hit.source else { return };
        let a = &b.actors()[i];
        let Some(state) = a.content().get::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        let dx = b.actors()[source].x - a.x;
        if dx != 0.
            && dx.signum() == state.vest_side
            && a.buffs()
                .iter()
                .any(|buff| buff.key == "boss:vest" && buff.absorption() > 0.)
        {
            hit.multiplier *= 1. - state.vest_cut;
        }
    }),
    hit_out: Some(|b, i, _, _, hit| {
        if !hit.is_attack {
            return;
        }
        let Some(state) = b.actors()[i].content().get::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        if state.wand {
            hit.kind = DamageType::Arts;
        }
    }),
    dealt: Some(|b, i, target, ability, _, _| {
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        if !std::mem::take(&mut state.wand) {
            return;
        }
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.lion.params");
            return;
        };
        b.status(
            i,
            target,
            Status::Disarm,
            num(&p.equipment[2], "1.disarmed_duration", 0.),
        );
    }),
    ..Hooks::EMPTY
};
