use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context { player, id, p, .. } = *ctx;
    let count = fields(&player["bonds"])
        .filter(|(_, bond)| enabled(&bond["active"]))
        .count() as f64;
    let mut atk = 0.0;
    let mut hp = 0.0;
    for i in 1..=9 {
        let gate = &p[format!("value_{i}")];
        if gate.is_null() {
            break;
        }
        if count >= n(gate) {
            atk = n(&p[format!("atk_{i}")]);
            hp = n(&p[format!("max_hp_{i}")]);
        }
    }
    if atk <= 0.0 && hp <= 0.0 {
        return true;
    }
    let (tag, mods, elite_only) = (format!("band:{id}"), modifiers(atk, 0.0, hp), false);
    ctx.buff(effects, tag, mods, elite_only);
    true
}
