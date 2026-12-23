use super::*;
const SUMMON_DELAY: f64 = 0.7;
pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("BornBugs").clone()
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    requires_child: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        if !s.is_null() {
            tick_skill(b.actor_mut(i), "BornBugs", num(s, "initCooldown", 0.));
        }
    }),
    // The drone has no real attack, so the summon waits only for its own timer.
    attack_turn: Some(|b, i, a, _| {
        let s = a.config::<Value>().unwrap();
        let e = &b.actors()[i];
        if s.is_null() || !skill_turn::ready(e, "BornBugs", num(s, "initCooldown", 0.)) || !can_cast_skill(e, b.time(), "BornBugs")
        {
            return None;
        }
        let e = b.actor_mut(i);
        // The cast stretches to the whole attack interval.
        let cast = Cast::AttackSpeed { clip: 25. / 30., max_scale: None }.seconds(e);
        begin_skill(e, "BornBugs", num(s, "cooldown", 0.), cast);
        // The bugs appear 0.7 s after the cast starts, even if the drone dies or its cast is cut meanwhile.
        let (x, y) = e.position();
        b.after_effect(SUMMON_DELAY, false, move |b| {
            for n in 0..3 {
                b.spawn_child_at(
                    i,
                    x + (f64::from(n) - 1.) * 0.2,
                    y,
                    WaveChildSpawn {
                        counted: true,
                        ..Default::default()
                    },
                );
            }
        });
        Some(cast)
    }),
    ..Hooks::EMPTY
};
