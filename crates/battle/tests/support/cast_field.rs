use crate::spell_field::{enemy, step};
use simcore_engine::engine::Battle;
use simcore_model::combat::Status;

pub(crate) fn open(b: &mut Battle) {
    for _ in 0..1800 {
        if b.actors()[0].active {
            return;
        }
        step(b, 1);
    }
    panic!("skill did not open");
}

pub(crate) fn control(b: &mut Battle) {
    let j = enemy(b);
    assert!(b.status(j, 0, Status::Stun, 2.));
}

#[derive(Debug, Default)]
pub(crate) struct Impacts(pub(crate) Vec<f64>);

pub(crate) fn watch_impacts(b: &mut Battle) {
    b.content_mut().insert(Impacts::default());
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0)
            && b.actors()[j].is_enemy()
            && d.is_skill
            && !d.tags.contains(&"cloudbeast")
            && !d.tags.contains(&"airstrike")
        {
            let now = b.time();
            b.content_mut().get_or_default::<Impacts>().0.push(now);
        }
    });
}
