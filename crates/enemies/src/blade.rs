use super::*;
use simcore_engine::engine::{BuffTicker, StatusEvent};
use simcore_model::math::hypot;

#[derive(Clone, Debug)]
pub(super) struct Params {
    origin: String,
    blink: String,
    attack_scale: f64,
    initial: f64,
    stun: f64,
    down: f64,
    down_damage: f64,
    strikes: usize,
    dot: f64,
    duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("1");
    let bb = &skill["bb"];
    let stun = num(bb, "stun", 0.);
    let hand = input.record["hand"].as_str().unwrap_or_default();
    Params {
        origin: format!("{hand}_origin"),
        blink: format!("{hand}_blink"),
        attack_scale: num(input.record, "attackScale", 1.),
        initial: num(skill, "initCooldown", f64::INFINITY),
        stun,
        down: num(bb, "special_stun_duration", stun).min(stun),
        down_damage: num(bb, "damage_scale", 1.),
        strikes: num(bb, "max_hit_cnt", f64::INFINITY) as usize,
        dot: num(bb, "dot_damage", 0.),
        duration: num(bb, "dot_duration", 0.),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Hover,
    Dive((i32, i32)),
    Down,
    Gone,
}

#[derive(Debug)]
struct Blade {
    form: Form,
    home: (f64, f64),
    hits: usize,
    left: f64,
}

#[derive(Debug)]
struct DiveSource(usize);

// The nearest living leader this blade belongs to.
fn leader(b: &Battle, i: usize) -> Option<usize> {
    let (x, y) = b.actors()[i].position();
    let distance = |a: &Actor| hypot(a.x - x, a.y - y);
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_alive() && a.is_boss() && a.key().starts_with("enemy_9013_acstmk"))
        .min_by(|(_, a), (_, c)| distance(a).total_cmp(&distance(c)))
        .map(|(j, _)| j)
}

// Stun the units in the 3x3 area around the tile.
fn stun_blast(b: &mut Battle, source: usize, blade: usize, (r, c): (i32, i32), p: &Params) {
    let targets: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(j, a)| {
            let (row, col) = a.tile();
            (row - r).abs() <= 1 && (col - c).abs() <= 1 && b.enemy_area_selectable(blade, *j)
        })
        .map(|(j, _)| j)
        .collect();
    for j in targets {
        b.status(source, j, Status::Stun, p.stun);
        if p.dot > 0. && p.duration > 0. {
            let a = b.actor_mut(j);
            a.content_mut().insert(DiveSource(source));
            let mut buff = Buff::new("boss:bladeDiveDot", Value::Null);
            buff.left = p.duration;
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: p.dot,
                tick: |b, j, buff| {
                    let Some(source) = b.actors()[j].content().get::<DiveSource>() else {
                        return;
                    };
                    let Some(ticker) = buff.ticker else {
                        return;
                    };
                    let mut hit = DamageEvent::new(Some(source.0), DamageType::Phys, ticker.data);
                    hit.can_dodge = false;
                    hit.ignore_select = true;
                    hit.tags.extend(["enemyAbility", "bladeDive"]);
                    b.deal_damage(j, hit);
                },
            });
            a.put(buff);
        }
    }
}

fn replace(b: &mut Battle, i: usize, p: &Params) {
    let a = b.actor_mut(i);
    let Some(blade) = a.content_mut().get_mut::<Blade>() else {
        return;
    };
    blade.form = Form::Gone;
    let (x, y) = blade.home;
    a.set_enemy_flight(true);
    let mut input = a.spawn_input().clone();
    input["enemyKey"] = json!(a.key());
    input["countInTotal"] = json!(false);
    let route = b.boss_branch_route(&p.origin);
    let pos = route.is_none().then_some((x, y));
    input["route"] = route.cloned().unwrap_or_else(|| {
        let home = [y.round() as i32, x.round() as i32];
        json!({"start":home,"end":home,"checkpoints":[{"type":"WAIT","time":99999}]})
    });
    if let Some(replacement) = b.spawn_boss_enemy(input, pos) {
        let hp = b.actors()[i].current_hp();
        b.actor_mut(replacement).set_enemy_hp(hp);
    }
    b.kill_wave_actor(i, None);
}

fn shot_down(b: &mut Battle, i: usize, p: &Params) {
    let a = b.actor_mut(i);
    let Some(blade) = a.content_mut().get_mut::<Blade>() else {
        return;
    };
    blade.form = Form::Down;
    a.set_enemy_flight(false);
    let mut stun = StatusEvent::new(Status::Stun, p.stun);
    stun.force = true;
    b.apply_status(None, i, stun);
    let mut buff = Buff::new("boss:downed", json!({"dmgTakenMul":p.down_damage}));
    buff.left = p.down;
    b.actor_mut(i).put(buff);
}

// Blink to the route start and lock the lowest-ATK operator's tile.
fn sortie(b: &mut Battle, i: usize, p: &Params) {
    let mut ops: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| (a.is_operator() && a.is_alive() && !a.is_hidden()).then_some(j))
        .collect();
    b.sort_enemy_attack_targets(i, &mut ops);
    let Some(target) = ops
        .into_iter()
        .min_by(|&a, &c| b.actors()[a].attack().total_cmp(&b.actors()[c].attack()))
    else {
        return;
    };
    let tile = b.actors()[target].tile();
    let blink = b
        .boss_branch_route(&p.blink)
        .and_then(|route| Some((route["start"][1].as_f64()?, route["start"][0].as_f64()?)));
    let a = b.actor_mut(i);
    let Some(blade) = a.content_mut().get_mut::<Blade>() else {
        return;
    };
    blade.form = Form::Dive(tile);
    blade.hits = 0;
    a.remove("boss:hover");
    let mut buff = Buff::new("boss:sortie", Value::Null);
    buff.persist = true;
    buff.flags = json!({"disarm":true});
    a.put(buff);
    if let Some(pos) = blink {
        a.step_toward(pos, f64::INFINITY);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let a = b.actor_mut(i);
        let mut hover = Buff::new("boss:hover", Value::Null);
        hover.persist = true;
        hover.flags = json!({"invulnerable":true,"untargetable":true});
        a.put(hover);
        let mut anchor = Buff::new("boss:anchor", Value::Null);
        anchor.persist = true;
        anchor.flags = json!({"noMove":true,"selfBound":true,"unblockable":true,"noDisplace":true});
        a.put(anchor);
        let home = a.position();
        a.content_mut().insert(Blade {
            form: Form::Hover,
            home,
            hits: 0,
            left: p.initial,
        });
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    lock_targets: Some(|b, i, _, targets| {
        let range = b.actors()[i]
            .enemy_definition()
            .map_or(0., |d| d.range_radius);
        let mut candidates = b.enemy_skill_targets(i, if range > 0. { range } else { 1.6 });
        candidates.retain(|&target| !b.actors()[target].is_flying());
        // Attack every ground target in range, in field order.
        candidates.sort_unstable();
        if !candidates.is_empty() {
            *targets = candidates;
        }
    }),
    prepare_strike: Some(|_, _, ability, _, profile| {
        if let Some(p) = ability.config::<Params>() {
            profile.attack_scale = p.attack_scale;
        }
    }),
    taken: Some(|b, i, ability, event, amount| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        if amount > 0.
            && let Some(target) = leader(b, i)
        {
            let credit = event
                .source
                .or(event.credit)
                .filter(|&j| !b.actors()[j].is_enemy());
            b.lose_hp_credited(target, amount, DamageType::True, None, credit, &event.tags);
        }
        let a = b.actor_mut(i);
        if !a.is_alive() {
            return;
        }
        let Some(blade) = a.content_mut().get_mut::<Blade>() else {
            return;
        };
        if matches!(blade.form, Form::Dive(_)) {
            blade.hits += 1;
            if blade.hits >= p.strikes {
                shot_down(b, i, p);
            }
        }
    }),
    buff_expired: Some(|b, i, ability, key| {
        if key == "boss:downed"
            && b.actors()[i].is_alive()
            && b.actors()[i]
                .content()
                .get::<Blade>()
                .is_some_and(|blade| blade.form == Form::Down)
            && let Some(p) = ability.config::<Params>()
        {
            replace(b, i, p);
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = b.time();
        let a = b.actor_mut(i);
        let can_cast = a.can_cast_enemy_skill(now, false);
        // Silence only keeps skill 1 from starting; a dive in progress goes on.
        let can_start = can_cast_skill(a, now, "1");
        let Some(blade) = a.content_mut().get_mut::<Blade>() else {
            return;
        };
        blade.left -= DT;
        let ready = blade.left <= 1e-9;
        match blade.form {
            Form::Dive(tile) if can_cast => {
                let (r, c) = tile;
                let step = a.movement_speed() * 0.5 * DT; // Movement speed 1 is 0.5 tiles per second.
                if a.step_toward((f64::from(c), f64::from(r)), step) {
                    let source = leader(b, i).unwrap_or(i);
                    stun_blast(b, source, i, tile, p);
                    replace(b, i, p);
                }
            }
            Form::Hover if can_start && ready => {
                if (0..b.actors().len())
                    .any(|j| b.actors()[j].is_operator() && b.enemy_can_target(i, j, true))
                {
                    sortie(b, i, p);
                }
            }
            _ => {}
        }
    }),
    ..Hooks::EMPTY
};
