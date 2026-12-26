use super::*;
use simcore_engine::engine::EnemyShotTarget;
use simcore_model::projectile_flight::flight;

const PIECES: [&str; 3] = [
    "enemy_10028_vtswd",
    "enemy_10029_vtshld",
    "enemy_10030_vtwand",
];
const HELD: &str = "boss:equipHeld";
/// Throwing a piece of equipment: an attack whose shot leaves at the clip's first event. From then on beyond any
/// interrupt, the shot goes off on its target after `EQUIP_SHOT`.
const EQUIP_CAST: Cast = Cast::Clip(110. / 30.);
const EQUIP_EVENT: f64 = 0.9;
const EQUIP_SHOT: f64 = 0.12;
/// Waking the equipment takes the place of an attack and has no cooldown; the equipment comes alive at the clip's event.
const STORE_CLIP: f64 = 100. / 30.;
const STORE_EVENT: f64 = 49. / 30.;
/// The last blow: it lands at the clip's event, and the lion goes as the cast ends, finished or interrupted.
const REPEL_CAST: Cast = Cast::Clip(170. / 30.);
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
    /// The repel has begun: the lives it takes as it ends.
    suicide: Option<f64>,
    sp: f64,
    advanced: bool,
    /// The way it faces, 1 to the right: it turns to the target of each attack and skill.
    facing: f64,
    /// Whether the shield covers its front. The first one does, and each new one covers the other side.
    vest_front: bool,
    vest_cut: f64,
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
    b.enemy_skill_targets(i, if range > 0. { range } else { 3.4 })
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

fn face(b: &mut Battle, i: usize, target: usize) {
    let dx = b.actors()[target].tile().1 - b.actors()[i].tile().1;
    if dx != 0
        && let Some(state) = b.actor_mut(i).content_mut().get_mut::<Lion>()
    {
        state.facing = f64::from(dx.signum());
    }
}

/// The thrown piece goes off on `(r, c)`.
fn decree(b: &mut Battle, i: usize, (r, c): (i32, i32), sk: &Value, p: &Params) {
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
    let mut taken: Vec<_> = equipment(b).into_iter().map(|(j, _)| j).collect();
    taken.extend((0..b.actors().len()).filter(|&j| b.actors()[j].alive && b.actors()[j].key() == super::golden_echo::KEY));
    let free: Vec<_> = [(r, c), (r + 1, c), (r - 1, c), (r, c + 1), (r, c - 1)]
        .into_iter()
        .filter_map(|tile| {
            let grid = b.battlefield();
            if !grid.inside(tile)
                || !grid.low(tile)
                || !grid.ground_passable(tile)
                || b.actors()[i].tile() == tile
                || taken.iter().any(|&j| b.actors()[j].tile() == tile)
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
            // The pieces carry the round's enemy multipliers like every other enemy.
            let mods = b.boss_summon_mods_for(i, 1.);
            let spawn = json!({"enemyKey":PIECES[piece],"tag":"part","countInTotal":false,"mods":mods,
                "route":{"start":tile,"end":tile,"checkpoints":[{"type":"WAIT","time":99999}]}});
            b.spawn_boss_enemy(spawn, None);
        }
    }
}

/// The equipment the lion would wake now: the latest `n` pieces. A sword only counts
/// with someone in reach for it to strike.
fn stored(b: &mut Battle, i: usize, n: usize) -> Vec<(usize, usize)> {
    let reach = !targets(b, i).is_empty();
    let mut pieces: Vec<_> = equipment(b).into_iter().filter(|&(_, piece)| piece != 0 || reach).collect();
    pieces.reverse();
    pieces.truncate(n);
    pieces
}

fn animate(b: &mut Battle, i: usize, sk: &Value, n: usize) {
    for (j, piece) in stored(b, i, n) {
        match piece {
            0 => {
                // The sword itself strikes at the leader's most hated operator in reach.
                if let Some(&target) = targets(b, i).first() {
                    let from = b.actors()[j].position();
                    let amount = b.actors()[i].attack() * num(&sk["bb"], "atk_scale", 0.);
                    let speed = flight("projectile_enemy_vtlionk_s2").speed;
                    b.enemy_projectile_from(i, from, EnemyShotTarget::Homing(target), speed, false, move |b, hit, _, _| {
                        if let Some(target) = hit {
                            skill_damage(b, i, target, DamageType::Phys, amount);
                        }
                    });
                }
            }
            1 => {
                let a = b.actor_mut(i);
                let Some(data) = a.content_mut().get_mut::<Lion>() else {
                    b.record_missing_field(i, "content.lion");
                    return;
                };
                data.vest_front = !data.vest_front;
                data.vest_cut = num(&sk["bb"], "damage_resistance", 0.);
                let mut vest = Buff::new("boss:vest", Value::Null);
                vest.set_absorption(num(&sk["bb"], "dynamic", 0.));
                vest.persist = true;
                a.put(vest);
            }
            _ => super::golden_echo::place(b, b.actors()[j].tile()),
        }
        b.kill_wave_actor(j, None);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        let a = b.actor_mut(i);
        super::helpers::bound_leader(a);
        a.content_mut().insert(Lion {
            suicide: None,
            sp: 0.,
            advanced: false,
            facing: -1.,
            vest_front: false,
            vest_cut: 0.,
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
        let dt = b.dt();
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.lion.params");
            return;
        };
        let a = b.actor_mut(i);
        let ratio = a.effective_hp_ratio();
        tick_skill(a, "store", 0.);
        tick_skill(a, "equip", 0.);
        tick_skill(a, "Suicide", num(&p.repel, "initCooldown", 0.));
        let (equipping, repelling) = (skill_casting(a, "equip"), skill_casting(a, "Suicide"));
        let Some(state) = a.content_mut().get_mut::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        // When the cast ends, normally or interrupted, the boss dies.
        if !repelling && let Some(amount) = state.suicide.take() {
            b.lose_boss_life(amount);
            b.kill_wave_actor(i, None);
            return;
        }
        let advance = !state.advanced && ratio <= p.advance[0];
        state.advanced |= advance;
        // The SP stands still through the cast that spent it.
        if !equipping {
            state.sp += dt;
        }
        if advance {
            let mut buff = Buff::new(
                "boss:advance",
                json!({"defPct":p.advance[1],"resFlat":p.advance[2]}),
            );
            buff.persist = true;
            a.put(buff);
            switch_mode(a, 1);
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
        let equip_ready = skill_ready(a, "equip") && state.sp >= p.cost;
        let repel = skill_ready(a, "Suicide") && !p.repel.is_null() && can_cast_skill(a, now, "Suicide");
        let form = usize::from(state.advanced && !p.animate[1].is_null());
        let equip = equip_ready && !targets(b, i).is_empty();
        let count = if form == 1 { num(&p.animate[1]["bb"], "max_target", 2.) as usize } else { 1 };
        let use_equip = match (equip, repel) {
            (true, true) => {
                match num(&p.equip[0], "priority", 0.).total_cmp(&num(&p.repel, "priority", 0.)) {
                    std::cmp::Ordering::Equal => b.rng_draw() < 0.5,
                    order => order.is_gt(),
                }
            }
            (true, false) => true,
            (false, true) => false,
            _ => {
                if p.animate[form].is_null() || stored(b, i, count).is_empty() {
                    return None;
                }
                let cast = Cast::AttackSpeed { clip: STORE_CLIP, max_scale: Some(1.) };
                let (seconds, event) = (cast.seconds(&b.actors()[i]), cast.at(&b.actors()[i], STORE_EVENT));
                begin_skill(b.actor_mut(i), "store", 0., seconds);
                let sk = p.animate[form].clone();
                on_skill_event(b, i, "store", event, move |b| animate(b, i, &sk, count));
                return Some(seconds);
            }
        };
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return None;
        };
        if use_equip {
            let advanced = state.advanced && !p.equip[1].is_null();
            state.sp = 0.;
            let (sk, p) = (p.equip[usize::from(advanced)].clone(), p.clone());
            let &target = targets(b, i).first()?;
            face(b, i, target);
            let a = &b.actors()[i];
            let (seconds, event) = (EQUIP_CAST.seconds(a), EQUIP_CAST.at(a, EQUIP_EVENT));
            begin_skill(b.actor_mut(i), "equip", 0., seconds);
            on_skill_event(b, i, "equip", event, move |b| {
                // A target lost meanwhile is struck where it stood.
                let tile = b.actors()[target].tile();
                b.after_effect(EQUIP_SHOT, false, move |b| decree(b, i, tile, &sk, &p));
            });
            Some(seconds)
        } else {
            state.suicide = Some(num(&p.repel["bb"], "value", 0.).abs());
            let scale = num(&p.repel["bb"], "atk_scale", 0.);
            let a = &b.actors()[i];
            let (seconds, event) = (REPEL_CAST.seconds(a), REPEL_CAST.at(a, REPEL_EVENT));
            begin_skill(b.actor_mut(i), "Suicide", num(&p.repel, "cooldown", 0.), seconds);
            on_skill_event(b, i, "Suicide", event, move |b| {
                let targets: Vec<_> = (0..b.actors().len())
                    .filter(|&target| b.enemy_area_selectable(i, target))
                    .collect();
                for target in targets {
                    skill_damage(b, i, target, DamageType::Arts, b.actors()[i].attack() * scale);
                }
            });
            Some(seconds)
        }
    }),
    incoming: Some(|b, i, _, hit| {
        let Some(source) = hit.source else { return };
        let a = &b.actors()[i];
        let Some(state) = a.content().get::<Lion>() else {
            b.record_missing_field(i, "content.lion");
            return;
        };
        // The shield cuts only physical and arts damage; what it absorbs has no such limit.
        if !matches!(hit.kind, DamageType::Phys | DamageType::Arts) {
            return;
        }
        // Sides go by grid column, and one in the same column is on neither side.
        let dx = f64::from(b.actors()[source].tile().1 - a.tile().1);
        if dx != 0.
            && (dx.signum() == state.facing) == state.vest_front
            && a.buffs()
                .iter()
                .any(|buff| buff.key == "boss:vest" && buff.absorption() > 0.)
        {
            hit.multiplier *= 1. - state.vest_cut;
        }
    }),
    after_attack: Some(|b, i, _, targets| {
        if let Some(&(target, ..)) = targets.first() {
            face(b, i, target);
        }
    }),
    ..Hooks::EMPTY
};
