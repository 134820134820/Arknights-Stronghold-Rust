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
        // The bugs appear 0.7 s after the cast starts, one tile to each side and one on the spot, even if the drone dies or
        // its cast is cut meanwhile. The wave does not end before they do.
        let (x, y) = e.position();
        for offset in [1., 0., -1.] {
            b.schedule_wave(SUMMON_DELAY, Bug(i, x + offset, y), true);
        }
        Some(cast)
    }),
    ..Hooks::EMPTY
};

#[derive(Debug)]
struct Bug(usize, f64, f64);
impl WaveTimer for Bug {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        battle.spawn_child_at(self.0, self.1, self.2, WaveChildSpawn { counted: true, ..Default::default() });
        None
    }
}
