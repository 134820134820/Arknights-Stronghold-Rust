use super::*;
use simcore_engine::engine::BuffTicker;

#[derive(Debug)]
pub(super) struct Params {
    dot: f64,
    interval: f64,
    duration: f64,
    threshold: f64,
    aspd: f64,
    blast: f64,
    blast_interval: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        dot: input.talent_or("dot.damage", 0.),
        interval: input.talent_or("dot.interval", 1.),
        duration: input.talent_or("dot.duration", 0.),
        threshold: input.talent_or("selfbuff.hp_ratio", 0.5),
        aspd: input.talent_or("selfbuff.attack_speed", 0.),
        blast: input.talent_or("rangedamage.attack@damage", 0.),
        blast_interval: input.talent_or("rangedamage.interval", 10.),
    }
}

#[derive(Debug, Default)]
struct Pompeii {
    enraged: bool,
    held: f64,
}

fn burn(battle: &mut Battle, target: usize, buff: &Buff) {
    let source = buff.ticker.unwrap().data as usize;
    let amount = battle.actors()[source]
        .enemy_ability()
        .unwrap()
        .config::<Params>()
        .unwrap()
        .dot;
    let mut event = DamageEvent::new(Some(source), DamageType::Arts, amount);
    event.can_dodge = false;
    event.tags = vec!["enemyAbility"];
    battle.deal_damage(target, event);
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        max_targets: Some(4),
        ..Default::default()
    }),
    taken: Some(|battle, i, ability, _, _| {
        let p = ability.config::<Params>().unwrap();
        let actor = battle.actor_mut(i);
        let low = actor.effective_hp_ratio() < p.threshold;
        let state = actor.content_mut().get_or_default::<Pompeii>();
        if low && !state.enraged {
            state.enraged = true;
            let mut buff = Buff::new("ab:lowhp", json!({"aspd": p.aspd}));
            buff.persist = true;
            actor.put(buff);
        }
    }),
    dealt: Some(|battle, i, j, ability, _, _| {
        let p = ability.config::<Params>().unwrap();
        if p.duration > 0. {
            let mut buff = Buff::new("ab:burnDot", Value::Null);
            buff.left = p.duration;
            buff.ticker = Some(BuffTicker {
                interval: p.interval,
                acc: 0.,
                data: i as f64,
                tick: burn,
            });
            battle.actor_mut(j).put(buff);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        let actor = battle.actor_mut(i);
        let blocked = actor.blocker().is_some();
        let can_act = !actor.is_hidden() && !actor.flag(Flag::Stun) && !actor.is_born();
        let state = actor.content_mut().get_or_default::<Pompeii>();
        if !blocked {
            state.held = 0.;
            return;
        }
        if !can_act {
            return;
        }
        state.held += DT;
        if state.held + 1e-9 < p.blast_interval {
            return;
        }
        state.held = 0.;
        let (x, y) = actor.position();
        let targets: Vec<_> = battle
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(j, target)| {
                (battle.enemy_area_selectable(i, j)
                    && !target.is_flying()
                    && target.body_near(x, y, 1.4))
                .then_some(j)
            })
            .collect();
        for j in targets {
            let mut event = DamageEvent::new(Some(i), DamageType::Arts, p.blast);
            event.can_dodge = false;
            event.is_skill = true;
            event.tags = vec!["enemyAbility", "splash"];
            battle.deal_damage(j, event);
        }
    }),
    ..Hooks::EMPTY
};
