use super::*;

/// The summon cast plays a 1 s clip; the token appears 0.566667 s into it and follows the summoner's
/// route.
const CLIP: f64 = 1.0;
const SUMMON: f64 = 17. / 30.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    summon_count: usize,
    split: deathrattle_split::Split,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("SummonToken").clone();
    let summon_count = if skill.is_null() {
        0
    } else {
        input.skill_need("SummonToken", "cnt").floor().clamp(0.0, 20.0) as usize
    };
    Params {
        skill,
        summon_count,
        split: deathrattle_split::Split::from_input(&input),
    }
}

/// Once its cooldown is out, the summon replaces the main attack, with or without a target. Silence
/// prevents it. The harchn stands still for the clip, and the token is lost if the cast is interrupted
/// before the summon event.
fn summon(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let e = &b.actors()[i];
    let left = skill_timer(e, "SummonToken").unwrap_or(f64::INFINITY);
    if p.skill.is_null() || left > 1e-9 || !can_cast_skill(e, b.time(), "SummonToken") {
        return None;
    }
    let cast = Cast::Clip(CLIP);
    let e = b.actor_mut(i);
    let seconds = cast.seconds(e);
    begin_skill(e, "SummonToken", num(&p.skill, "cooldown", 0.), seconds);
    let count = p.summon_count;
    on_skill_event(b, i, "SummonToken", cast.at(&b.actors()[i], SUMMON), move |b| {
        let (x, y) = b.passable_center(i, true);
        for _ in 0..count {
            let options = b.walking_child();
            b.spawn_child_at(i, x, y, options);
        }
    });
    Some(seconds)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let skill = &ability.config::<Params>().unwrap().skill;
        if !skill.is_null() {
            tick_skill(b.actor_mut(i), "SummonToken", num(skill, "initCooldown", 0.));
        }
    }),
    attack_turn: Some(|b, i, ability, _| summon(b, i, ability.config::<Params>().unwrap())),
    death: Some(|b, i, ability, _| ability.config::<Params>().unwrap().split.death(b, i)),
    requires_child: true,
    ..Hooks::EMPTY
};
