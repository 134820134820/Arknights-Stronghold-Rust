use serde_json::{Value, json};
use simcore_engine::engine::Battle;

pub(crate) fn token(id: &str, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":1,"row":9,"col":col,"dir":"RIGHT","items":[]})
}

#[derive(Debug, Default)]
pub(crate) struct Hits {
    pub(crate) body: usize,
    pub(crate) drone: usize,
    pub(crate) blast: usize,
    pub(crate) extra: usize,
    pub(crate) fire: usize,
    pub(crate) mote: usize,
}

pub(crate) fn watch(b: &mut Battle) {
    b.actor_mut(0).content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, d| {
        if d.source != Some(0) {
            return;
        }
        let h = b.actor_mut(0).content_mut().get_or_default::<Hits>();
        if d.tags.contains(&"gdglow:blast") {
            h.blast += 1;
        }
        if d.tags.contains(&"gdglow:drone") {
            h.drone += 1;
        }
        if d.tags.contains(&"funnel") {
            h.extra += 1;
        }
        if d.tags.contains(&"fireball") {
            h.fire += 1;
        }
        if d.tags.contains(&"mote") {
            h.mote += 1;
        }
        if d.is_attack() {
            h.body += 1;
        }
    });
}

pub(crate) fn hits(b: &Battle) -> &Hits {
    b.actors()[0].content().get::<Hits>().unwrap()
}

pub(crate) fn enemies(b: &Battle) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect()
}
