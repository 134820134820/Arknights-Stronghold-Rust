use super::*;
use crate::grid::rotate_offset;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TokenKind {
    Hand,
    Map,
    Summoned,
    Mobile,
}

#[derive(Clone, Copy, Debug)]
pub enum SummonPlacement {
    Tile,
    Mobile { x: f64, y: f64 },
}

#[derive(Clone, Copy, Debug)]
pub enum RedeployCost {
    Free,
    BeforeDeploy,
    AfterDeploy,
    DiscountedAfterDeploy(fn(&Battle, usize) -> f64),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Token {
    pub(super) owner: usize,
    pub(super) kind: TokenKind,
    pub(super) removed: bool,
}

#[derive(Debug, Default)]
struct HealThrough(BTreeSet<usize>);

#[derive(Debug)]
struct OriginalCombatForm(Stats, Rc<UnitContent>);

#[derive(Debug, Default)]
struct Dock {
    ready_at: f64,
    retry: bool,
}

#[derive(Debug, Default)]
struct SkillSummonStock(std::collections::BTreeMap<String, usize>);

#[derive(Clone, Copy)]
enum ReturnClock {
    Periodic(f64),
    After(f64),
}

#[derive(Debug)]
struct HandTokenDue(f64);

#[derive(Debug, Default)]
struct Reinforcement(Option<usize>);

pub(super) fn attach(
    actors: &mut [Actor],
    inputs: &[Value],
    rows: &[Value],
    definitions: &[Value],
) -> SimResult<()> {
    for (i, row) in rows.iter().take(actors.len()).enumerate() {
        let mut defs = row["summons"].clone();
        // Older packed fields supplied the selected reinforcement separately.
        if let Some(legacy) = definitions.get(i).filter(|v| v.is_object()) {
            let def = &legacy["definition"];
            let id = def["id"]
                .as_str()
                .ok_or("missing reinforcement definition")?;
            if defs[id].is_null() {
                let mut def = def.clone();
                def["packed"] = legacy.clone();
                defs[id] = def;
            }
        }
        if defs.as_object().is_some_and(|v| !v.is_empty()) {
            actors[i].fields.content.insert(SummonDefinitions(defs));
        }
    }
    for (i, input) in inputs
        .iter()
        .enumerate()
        .filter(|(_, u)| u["kind"] == "token")
    {
        let uid = &input["ownerUid"];
        let Some((owner, host)) = actors.iter().enumerate().find_map(|(j, a)| {
            if !uid.is_null() && &a.uid == uid {
                Some((j, a.op.clone()?))
            } else {
                None
            }
        }) else {
            return Err(format!(
                "unsupported board token owner for {}",
                actors[i].key
            ));
        };
        let def = &rows[i]["definition"];
        let accepted = if let (Some(bind), Some(token)) = (host.board_token, actors[i].op.as_mut())
        {
            bind(&host, Rc::make_mut(token), def)?
        } else {
            false
        };
        if !accepted {
            return Err(format!("unsupported board token {}", actors[i].key));
        }
        actors[i].token = Some(Token {
            owner,
            kind: TokenKind::Hand,
            removed: false,
        });
        actors[i].apply_token_flags(def);
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct MapSlots(pub(super) Vec<Tile>);

#[derive(Debug)]
struct BoundToOwnerSkill(bool);

#[derive(Debug)]
struct DeviceStock {
    available: f64,
    capacity: f64,
    requires_owner: bool,
}

#[derive(Debug, Default)]
struct MoveDeployment(bool);

#[derive(Debug, Default)]
struct ReservedTile(Option<Tile>);

#[derive(Debug)]
struct TokenRoutes(Vec<Vec<Tile>>);

pub(super) fn prepare_routes(
    content: &mut ContentState,
    spawns: &[Value],
    data: &Value,
) -> SimResult<()> {
    let rows = list(&data["routes"]);
    let used: BTreeSet<usize> = spawns
        .iter()
        .filter(|s| !s["route"].is_object())
        .map(|s| num(s, "routeIndex", 0.0) as usize)
        .filter(|&i| rows.get(i).is_some_and(|r| r["motion"] != "FLY"))
        .collect();
    let routes = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| r["motion"] != "FLY" && (used.is_empty() || used.contains(i)))
        .map(|(_, r)| {
            let mut path = vec![tile(&r["start"])?];
            for cp in list(&r["checkpoints"]) {
                if matches!(cp["type"].as_str(), Some("MOVE" | "APPEAR")) {
                    path.push(tile(&cp["pos"])?);
                }
            }
            path.push(tile(&r["end"])?);
            Ok(path)
        })
        .collect::<SimResult<_>>()?;
    content.insert(TokenRoutes(routes));
    Ok(())
}

fn extend_line(tiles: &mut BTreeSet<Tile>, (mut r, mut c): Tile, (end_r, end_c): Tile) {
    let dr = (end_r - r).abs();
    let dc = (end_c - c).abs();
    let sr = (end_r - r).signum();
    let sc = (end_c - c).signum();
    let mut error = dc - dr;
    tiles.insert((r, c));
    while (r, c) != (end_r, end_c) {
        let twice = 2 * error;
        if twice > -dr {
            error -= dr;
            c += sc;
        }
        if twice < dc {
            error += dc;
            r += sr;
        }
        tiles.insert((r, c));
    }
}

#[derive(Debug)]
struct SummonDefinitions(Value);

/// Non-combat item/device tokens that cannot be selected by enemy attacks or skills.
const TRAP_OR_ITEM_TOKENS: &[&str] = &[
    "token_10008_cqbw_box",
    "token_10009_weedy_cannon",
    "token_10017_skadi2_dedant",
    "token_10018_robrta_mach",
    "token_10024_ebnhlz_rcube",
    "token_10026_bgsnow_subbow",
    "token_10027_ironmn_pile1",
    "token_10027_ironmn_pile2",
    "token_10029_slent2_protrb",
    "token_10039_ulpia_block",
    "token_10041_cathy_catsld",
    "token_10054_phatm2_encdool",
];

impl Actor {
    /// The selected operator form, skill and module determine the summon variant.
    pub fn summon_definition(&self, id: &str) -> Option<&Value> {
        self.content.get::<SummonDefinitions>()?.0.get(id)
    }

    fn apply_token_flags(&mut self, def: &Value) {
        let content = self.op.clone();
        if let Some(u) = &content {
            for (key, flags) in &u.initial_token_flags.before {
                self.persistent_token_flags(key, flags.clone());
            }
        }
        if def["untargetable"] == true || TRAP_OR_ITEM_TOKENS.contains(&self.key.as_str()) {
            self.persistent_token_flags("trait:untargetable", json!({"untargetable":true}));
        }
        let abnormal = list(&def["abnormal"]);
        if abnormal.iter().any(|f| f == "isolated") {
            self.persistent_token_flags("trait:abnormal", json!({"isolated":true,"noHeal":true}));
        } else if abnormal.iter().any(|f| f == "healFree") {
            self.persistent_token_flags("trait:abnormal", json!({"noHeal":true}));
        }
        if let Some(u) = &content {
            for (key, flags) in &u.initial_token_flags.after {
                self.persistent_token_flags(key, flags.clone());
            }
        }
    }

    pub(super) fn clear_fallen_tile(&mut self) {
        if let Some(p) = self.fields.content.get_mut::<ReservedTile>() {
            p.0 = None;
        }
    }

    fn persistent_token_flags(&mut self, key: &str, flags: Value) {
        if !self.buffs.iter().any(|b| b.key == key) {
            let mut buff = Buff::new(key, Value::Null);
            buff.flags = flags;
            buff.persist = true;
            self.put(buff);
        }
    }

    pub fn is_move_deployment(&self) -> bool {
        self.content.get::<MoveDeployment>().is_some_and(|m| m.0)
    }

    /// Moving a hover position leaves the deployment square occupied.
    pub fn hover_to(&mut self, x: f64, y: f64) {
        if self
            .content
            .get::<ReservedTile>()
            .and_then(|p| p.0)
            .is_none()
        {
            self.fields.content.insert(ReservedTile(Some(self.tile())));
        }
        self.fields.x = x;
        self.fields.y = y;
    }

    pub fn rest_tile(&self) -> Tile {
        self.content
            .get::<ReservedTile>()
            .and_then(|p| p.0)
            .unwrap_or_else(|| {
                if self.alive
                    || self.is_waiting_operator() && self.seq != 0 && self.respawn.is_finite()
                {
                    self.tile()
                } else {
                    self.home
                }
            })
    }

    pub fn allow_heal_from(&mut self, healer: usize) {
        self.fields
            .content
            .get_or_default::<HealThrough>()
            .0
            .insert(healer);
    }

    pub(super) fn heals_through(&self, healer: usize) -> bool {
        self.content
            .get::<HealThrough>()
            .is_some_and(|h| h.0.contains(&healer))
    }

    pub fn summon_owner(&self) -> Option<usize> {
        self.token.map(|token| token.owner)
    }

    pub(super) fn has_tactician(&self) -> bool {
        self.op
            .as_ref()
            .is_some_and(|c| c.profile.reinforcement_scale.is_some())
    }

    pub(super) fn uses_ground_path_tiles(&self) -> bool {
        self.has_tactician() || self.op.as_ref().is_some_and(|c| c.uses_ground_path_tiles)
    }

    /// Mobile summons travel without occupying a deployment tile.
    pub fn mobile_summon(&self) -> bool {
        self.token.is_some_and(|t| t.kind == TokenKind::Mobile)
    }

    pub fn field_seat(&self) -> Option<usize> {
        self.field_owner
    }

    pub fn is_summon(&self) -> bool {
        self.token.is_some()
    }
}

impl Battle {
    /// A placed marker follows only the timed activation already running on deployment.
    pub fn bind_to_owner_skill(&mut self, i: usize) {
        let bound = self.actors[i].summon_owner().is_some_and(|owner| {
            let a = &self.actors[owner];
            a.active
                && a.op
                    .as_ref()
                    .and_then(|u| u.skill.as_ref())
                    .is_some_and(|s| {
                        matches!(
                            s.kind,
                            SkillKind::Duration | SkillKind::Toggle | SkillKind::Ammo
                        )
                    })
        });
        self.actors[i]
            .fields
            .content
            .insert(BoundToOwnerSkill(bound));
    }

    pub fn bound_skill_tokens(&self, owner: usize) -> Vec<usize> {
        self.actors
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                a.alive
                    && a.summon_owner() == Some(owner)
                    && a.content.get::<BoundToOwnerSkill>().is_some_and(|v| v.0)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn free_summon_tiles(&self, owner: usize) -> impl Iterator<Item = Tile> + '_ {
        self.range_tiles_of(owner)
            .filter(|&p| self.grid.can_stand_ranged(p) && !self.reserved(p, None))
    }

    pub fn free_ground_tiles_in_grid(
        &self,
        i: usize,
        grid: &[[i32; 2]],
        walkable: bool,
    ) -> Vec<Tile> {
        let a = &self.actors[i];
        let (r, c) = a.tile();
        targeting::range_keys(grid, r, c, &a.dir, 0)
            .into_iter()
            .map(|key| {
                (
                    i32::from(key) / targeting::COLS,
                    i32::from(key) % targeting::COLS,
                )
            })
            .filter(|&p| {
                self.grid.can_stand(p)
                    && !self.reserved(p, None)
                    && (!walkable || self.grid.ground_passable(p))
            })
            .collect()
    }

    pub fn free_ground_summon_tile(&self, p: Tile) -> bool {
        self.grid.can_stand(p)
            && self.grid.obstacle[(p.0 * 21 + p.1) as usize] == 0
            && !self.reserved(p, None)
    }

    pub fn open_field_tile(&self, p: Tile) -> bool {
        self.grid.inside(p) && self.grid.obstacle[(p.0 * 21 + p.1) as usize] == 0
    }

    pub fn lay_at_home(&mut self, i: usize) {
        let home = self.actors[i].home;
        // The knocked-out actor can still reserve its own home until its redeploy timer is set.
        if self.grid.inside(home) && !self.tile_reserved(home, Some(i), true) {
            self.actors[i]
                .fields
                .content
                .insert(ReservedTile(Some(home)));
        }
    }

    // Token copyInto: copy the source's base combat attributes and plain attack shape.
    pub fn copy_combat_form(&mut self, target: usize, source: usize, scale: f64, ranged: bool) {
        let Some(src) = self.actors[source].op.clone() else {
            return;
        };
        let base = self.actors[source].base.clone();
        let a = &mut self.actors[target];
        let Some(def) = &mut a.op else { return };
        if a.fields.content.get::<OriginalCombatForm>().is_none() {
            a.fields
                .content
                .insert(OriginalCombatForm(a.base.clone(), def.clone()));
        }
        let def = Rc::make_mut(def);
        a.base.hp = (base.hp * scale).max(1.);
        a.base.atk = base.atk * scale;
        a.base.def = base.def * scale;
        a.base.res = base.res * scale;
        a.base.block = base.block;
        a.base.bat = base.bat;
        a.base.aspd = base.aspd;
        if !src.range.is_empty() {
            def.range.clone_from(&src.range);
        }
        let p = &mut def.profile;
        p.attack = if ranged { "ranged" } else { "melee" }.into();
        p.projectile = if !ranged {
            Projectile::None
        } else {
            match src.profile.projectile {
                Projectile::None | Projectile::Orb | Projectile::Beam => Projectile::Bolt,
                projectile => projectile,
            }
        };
        p.can_hit_fly = ranged || src.profile.can_hit_fly;
        if !matches!(src.profile.damage, DamageType::Heal | DamageType::None)
            && !src.profile.no_attack
            && !src.profile.no_attack_unless_skill
        {
            p.damage = src.profile.damage;
        }
        p.no_attack = false;
        p.no_attack_unless_skill = false;
        a.recalc();
        a.set_full();
        self.refresh_range(target);
    }

    pub fn restore_combat_form(&mut self, i: usize) {
        let a = &mut self.actors[i];
        let Some(saved) = a.fields.content.get::<OriginalCombatForm>() else {
            return;
        };
        a.base.clone_from(&saved.0);
        let def = Rc::make_mut(a.op.as_mut().unwrap());
        def.range.clone_from(&saved.1.range);
        def.profile.clone_from(&saved.1.profile);
        a.recalc();
        a.set_full();
        self.refresh_range(i);
    }

    pub fn move_redeploy(&mut self, i: usize, p: Tile, clear_sp: bool) -> bool {
        if !self.relocate_ally(i, p) {
            return false;
        }
        if !self.actors[i].is_summon() && !self.actors[i].is_device() {
            self.clear_deployment_overlap(p);
        }
        let time = self.time();
        let a = &mut self.actors[i];
        a.fields.buffs.retain(|b| b.flags["burstLock"] != true);
        a.reset_element_gauges();
        a.recalc();
        self.seq += 1;
        a.seq = self.seq;
        a.aggro = i64::from(self.seq);
        a.deployed_at = time;
        if let Some(k) = a.op.as_ref().and_then(|c| c.skill.as_ref()) {
            if clear_sp
                && k.kind != SkillKind::Passive
                && !(a.active
                    && matches!(
                        k.kind,
                        SkillKind::Duration | SkillKind::Toggle | SkillKind::Ammo
                    ))
            {
                a.sp = 0.;
                a.charges = if a.sp_cost(k) <= 0. { k.charges } else { 0 };
            }
        }
        a.fields.content.insert(MoveDeployment(true));
        self.on_deploy(i, false);
        self.actors[i].fields.content.insert(MoveDeployment(false));
        true
    }

    pub fn relocate_ally(&mut self, i: usize, p: Tile) -> bool {
        let a = &self.actors[i];
        if a.op.is_none() || !a.alive || a.mobile_summon() || !self.grid.combat_tile(p) {
            return false;
        }
        if self.reserved(p, Some(i)) {
            return false;
        }
        self.release(i);
        self.actors[i].fields.x = p.1.into();
        self.actors[i].fields.y = p.0.into();
        self.refresh_range(i);
        true
    }

    pub fn shuffle_tiles(&mut self, tiles: &mut [Tile]) {
        for i in (1..tiles.len()).rev() {
            let j = (self.rng.draw() * (i + 1) as f64) as usize;
            tiles.swap(i, j);
        }
    }

    pub fn preferred_melee_summon_tile(&self, owner: usize) -> Option<Tile> {
        let a = &self.actors[owner];
        let foes: Vec<_> = self
            .actors
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_enemy() && e.alive && !e.hidden)
            .collect();
        let mut nearest = f64::INFINITY;
        let mut focus = a.position();
        for &(i, e) in &foes {
            let d = self.remaining(i);
            if d < nearest - 1e-9 {
                nearest = d;
                focus = e.position();
            }
        }
        let score = |(r, c): Tile| {
            let cover = foes
                .iter()
                .filter(|(_, e)| {
                    let (y, x) = e.tile();
                    (y - r).abs() <= 1 && (x - c).abs() <= 1
                })
                .count();
            let (y, x) = a.tile();
            let (dr, dc) = (r - y, c - x);
            let (row, col) = match a.dir.as_str() {
                "UP" => (-dc, dr),
                "DOWN" => (dc, -dr),
                "LEFT" => (-dr, -dc),
                _ => (dr, dc),
            };
            [
                -(cover as f64),
                -(self.grid.ground_terrain((r, c)) as u8 as f64),
                crate::math::hypot(c as f64 - focus.0, r as f64 - focus.1),
                row as f64,
                col as f64,
            ]
        };
        self.range_tiles_of(owner)
            .filter(|&p| self.grid.can_stand(p) && !self.reserved(p, None))
            .map(|p| (p, score(p)))
            .min_by(|(_, a), (_, b)| {
                a.iter()
                    .zip(b)
                    .find_map(|(x, y)| ((x - y).abs() > 1e-9).then(|| x.total_cmp(y)))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(p, _)| p)
    }

    pub fn ordered_ground_foes(&self, owner: usize) -> Vec<usize> {
        let mut foes = (0..self.actors.len())
            .filter(|&i| self.can_target_enemy(i, targeting::Aim::default()))
            .collect::<Vec<_>>();
        self.sort_enemy_targets(owner, &mut foes, None);
        foes
    }

    pub fn spawn_kit_token(
        &mut self,
        owner: usize,
        id: &str,
        tile: Tile,
        configure: impl FnOnce(&mut UnitContent, &Value),
    ) -> Option<usize> {
        let def = self.actors[owner].summon_definition(id)?.clone();
        self.spawn_defined_token(Some(owner), &def, tile, SummonPlacement::Tile, configure)
    }

    pub fn air_tile(&self, player: usize, taken: &[Tile]) -> Option<Tile> {
        let [r0, r1, mut c0, mut c1] = self.grid.rect;
        if self.field.players.len() > 1 {
            if self.field.owner_for_column(Some(11.)) == Some(player) {
                c0 = c0.max(11);
            } else {
                c1 = c1.min(10);
            }
        }
        let mid = (f64::from(r0 + r1) / 2., f64::from(c0 + c1) / 2.);
        let held = &self.content.get::<MapSlots>()?.0;
        (r0..=r1)
            .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
            .filter(|p| {
                self.grid.combat_tile(*p)
                    && !taken.contains(p)
                    && !held.contains(p)
                    && !self.reserved(*p, None)
            })
            .min_by(|&a, &b| {
                let rank = |p| {
                    if self.grid.buildable(p) {
                        2
                    } else if self.grid.passable(p) {
                        1
                    } else {
                        0
                    }
                };
                let distance =
                    |(r, c)| crate::math::hypot(f64::from(r) - mid.0, f64::from(c) - mid.1);
                rank(a)
                    .cmp(&rank(b))
                    .then_with(|| distance(a).total_cmp(&distance(b)))
                    .then(a.cmp(&b))
            })
    }

    pub fn spawn_defined_token(
        &mut self,
        owner: impl Into<Option<usize>>,
        def: &Value,
        tile: Tile,
        placement: SummonPlacement,
        configure: impl FnOnce(&mut UnitContent, &Value),
    ) -> Option<usize> {
        self.spawn_defined_token_from(owner.into(), None, def, tile, placement, configure)
    }

    /// Spawn an inline token for a player without attaching it to one of their operators.
    pub fn spawn_defined_token_for_seat(
        &mut self,
        seat: usize,
        def: &Value,
        tile: Tile,
        placement: SummonPlacement,
        configure: impl FnOnce(&mut UnitContent, &Value),
    ) -> Option<usize> {
        self.field.players.get(seat)?;
        self.spawn_defined_token_from(None, Some(seat), def, tile, placement, configure)
    }

    fn spawn_defined_token_from(
        &mut self,
        owner: Option<usize>,
        seat: Option<usize>,
        def: &Value,
        tile: Tile,
        placement: SummonPlacement,
        configure: impl FnOnce(&mut UnitContent, &Value),
    ) -> Option<usize> {
        let mode =
            if owner.is_none() && seat.is_none() && matches!(placement, SummonPlacement::Tile) {
                "map"
            } else {
                "none"
            };
        let mut content = match (self.registry.unit)(&json!({"definition": def}), mode) {
            Ok(unit) => unit,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                return None;
            }
        };
        configure(&mut content, def);
        let name = def["name"].clone();
        self.spawn_token_with_setup(
            Rc::new(content),
            name,
            owner,
            seat,
            tile,
            placement,
            |actor| actor.apply_token_flags(def),
        )
    }

    /// Attach all unblocked, non-immune enemies sharing a summon’s tile.
    /// Explicit capture ignores contact radius, air targeting and block capacity.
    pub fn block_enemies_on_summon_tile(&mut self, summon: usize) -> bool {
        let tile = self.actors[summon].tile();
        let mut added = false;
        for i in 0..self.actors.len() {
            let enemy = &self.actors[i];
            if !enemy.alive
                || !enemy.is_enemy()
                || enemy.hidden
                || enemy.blocker.is_some()
                || enemy.tile() != tile
                || [Flag::Unblockable, Flag::Levitate, Flag::Fear, Flag::Sleep]
                    .into_iter()
                    .any(|flag| enemy.flag(flag))
            {
                continue;
            }
            self.actors[i].fields.blocker = Some(summon);
            self.actors[summon].held.push(i);
            self.actors[i].moving = false;
            self.on_blocked(summon, i);
            added = true;
        }
        added
    }

    /// Spawn a fresh instance of the selected summon, paying its call cost only on success.
    pub fn spawn_paid_kit_token(
        &mut self,
        owner: usize,
        id: &str,
        tile: Tile,
        cost: f64,
        configure: impl FnOnce(&mut UnitContent, &Value),
    ) -> Option<usize> {
        let paid = self.available_dp(owner).min(cost);
        if !self.spend_dp(owner, cost, 1e-9) {
            return None;
        }
        let spawned = self.spawn_kit_token(owner, id, tile, configure);
        if spawned.is_none() {
            self.add_dp(owner, paid);
        }
        spawned
    }

    pub fn withdraw_token(&mut self, i: usize) {
        if self.actors[i].alive && self.actors[i].token.is_some() {
            self.retreat(i, DeathReason::Expired, true, false);
        }
    }

    pub fn set_device_stock(
        &mut self,
        owner: usize,
        capacity: f64,
        initial: f64,
        requires_owner: bool,
    ) {
        self.actors[owner].fields.content.insert(DeviceStock {
            available: initial.min(capacity),
            capacity,
            requires_owner,
        });
    }

    pub fn recharge_devices(&mut self, owner: usize, amount: f64) {
        if let Some(stock) = self.actors[owner].fields.content.get_mut::<DeviceStock>() {
            stock.available = (stock.available + amount.max(0.)).min(stock.capacity);
        }
    }

    pub fn withdraw_owned_devices(&mut self, owner: usize) {
        for i in 0..self.n_ops {
            if i != owner && self.actors[i].summon_owner() == Some(owner) {
                self.withdraw_token(i);
            }
        }
    }

    fn waiting_summon_owner(&self, i: usize, deployment: Option<u32>) -> Option<usize> {
        let actor = &self.actors[i];
        actor
            .token
            .filter(|token| {
                !actor.alive && !token.removed && deployment.is_none_or(|seq| actor.seq == seq)
            })
            .map(|token| token.owner)
    }

    fn retry_summon(
        &mut self,
        i: usize,
        deployment: Option<u32>,
        clock: ReturnClock,
        attempt: impl Fn(&mut Battle, Option<usize>) -> Option<ReturnClock> + Copy + 'static,
    ) {
        let fire = move |b: &mut Battle| {
            let owner = b.waiting_summon_owner(i, deployment);
            attempt(b, owner)
        };
        match clock {
            ReturnClock::Periodic(period) => {
                self.every_effect(period, false, move |b| match fire(b) {
                    Some(ReturnClock::Periodic(_)) => true,
                    Some(next) => {
                        b.retry_summon(i, deployment, next, attempt);
                        false
                    }
                    None => false,
                })
            }
            // A fresh after timer has a new ordering sequence and is timed from this tick.
            ReturnClock::After(delay) => self.after_effect(delay, false, move |b| {
                if let Some(next) = fire(b) {
                    b.retry_summon(i, deployment, next, attempt);
                }
            }),
        }
    }

    pub fn return_stocked_device(
        &mut self,
        i: usize,
        delay: f64,
        interval: Option<f64>,
        payment: RedeployCost,
    ) {
        let Some(token) = self.actors[i].token.as_mut() else {
            return;
        };
        token.removed = false;
        let deployment = self.actors[i].seq;
        let due = self.time() + delay.max(0.);
        let start = interval.map_or(ReturnClock::After(delay.max(0.)), ReturnClock::Periodic);
        self.retry_summon(i, Some(deployment), start, move |b, owner| {
            let owner = owner?;
            if let Some(period) = interval.filter(|_| b.time() + 1e-9 < due) {
                return Some(ReturnClock::Periodic(period));
            }
            let ready = b.actors[owner]
                .content
                .get::<DeviceStock>()
                .is_some_and(|stock| {
                    stock.available > 0. && (!stock.requires_owner || b.actors[owner].alive)
                });
            if ready && b.redeploy_home(i, payment) {
                if let Some(stock) = b.actors[owner].fields.content.get_mut::<DeviceStock>() {
                    stock.available -= 1.;
                }
                None
            } else {
                // A Battle.every retry keeps its original phase while stock or DP is short.
                Some(interval.map_or(ReturnClock::After(0.25), ReturnClock::Periodic))
            }
        });
    }

    pub fn redeploy_home(&mut self, i: usize, payment: RedeployCost) -> bool {
        self.redeploy_at(i, payment, None, false)
    }

    pub fn redeploy_operator(&mut self, i: usize, tile: Option<Tile>, keep_sp: bool) -> bool {
        self.actors.get(i).is_some_and(Actor::is_waiting_operator)
            && self.redeploy_at(i, RedeployCost::Free, tile, keep_sp)
    }

    pub fn redeploy_token_at(&mut self, i: usize, tile: Tile) -> bool {
        self.actors.get(i).is_some_and(Actor::is_summon)
            && self.redeploy_at(i, RedeployCost::Free, Some(tile), false)
    }

    fn redeploy_at(
        &mut self,
        i: usize,
        payment: RedeployCost,
        tile: Option<Tile>,
        keep_sp: bool,
    ) -> bool {
        let a = &self.actors[i];
        if a.op.is_none() || a.alive || a.removed || a.token.is_some_and(|t| t.removed) {
            return false;
        }
        if tile.is_some_and(|p| !self.grid.inside(p)) {
            return false;
        }
        let keep = keep_sp.then_some((a.sp, a.charges));
        let cost = match payment {
            RedeployCost::Free => 0.,
            RedeployCost::BeforeDeploy => a.redeployment_cost(),
            RedeployCost::AfterDeploy => a.base_deployment_cost().max(0.),
            RedeployCost::DiscountedAfterDeploy(discount) => {
                (a.base_deployment_cost() - discount(self, i)).max(0.)
            }
        };
        let available = self.available_dp(i);
        if available + 1e-9 < cost {
            return false;
        }
        let before = matches!(payment, RedeployCost::BeforeDeploy);
        if before && !self.spend_dp(i, cost, 1e-9) {
            return false;
        }
        if !self.deploy_at(i, false, tile, keep) {
            if before {
                self.add_dp(i, available.min(cost));
            }
            return false;
        }
        if matches!(
            payment,
            RedeployCost::AfterDeploy | RedeployCost::DiscountedAfterDeploy(_)
        ) {
            self.add_dp(i, -cost);
        }
        true
    }

    /// A removed token may reserve its tile again while content schedules its return.
    pub fn keep_token_tile(&mut self, i: usize) {
        if let Some(token) = &mut self.actors[i].token {
            token.removed = false;
        }
    }

    pub fn dock_skill_token(&mut self, i: usize) {
        let Some(u) = self.actors[i]
            .unit_content()
            .filter(|_| self.actors[i].is_summon())
        else {
            return;
        };
        let ready_at = self.time() + u.stats.respawn_time.max(0.);
        self.keep_token_tile(i);
        self.actors[i]
            .fields
            .content
            .get_or_default::<Dock>()
            .ready_at = ready_at;
        self.deploy_docked(i);
    }

    fn deploy_docked(&mut self, i: usize) -> bool {
        let a = &self.actors[i];
        let Some(owner) = self.waiting_summon_owner(i, None) else {
            return false;
        };
        let stock = self.actors[owner]
            .content
            .get::<SkillSummonStock>()
            .and_then(|s| s.0.get(a.key()))
            .copied()
            .unwrap_or(0);
        if stock == 0 || !self.actors[owner].alive || a.removed {
            return false;
        }
        let wait = a
            .content
            .get::<Dock>()
            .map_or(0., |d| d.ready_at - self.time());
        if wait <= 1e-9 && self.redeploy_home(i, RedeployCost::Free) {
            let key = self.actors[i].key.clone();
            if let Some(stock) = self.actors[owner]
                .fields
                .content
                .get_mut::<SkillSummonStock>()
                .and_then(|stock| stock.0.get_mut(&key))
            {
                *stock = stock.saturating_sub(1);
            }
            return true;
        }
        let d = self.actors[i].fields.content.get_or_default::<Dock>();
        if !d.retry {
            d.retry = true;
            self.retry_summon(
                i,
                None,
                ReturnClock::After(wait.max(0.5)),
                move |b, owner| {
                    b.actors[i].fields.content.get_or_default::<Dock>().retry = false;
                    owner?;
                    b.deploy_docked(i);
                    None
                },
            );
        }
        false
    }

    pub fn release_skill_summon(&mut self, owner: usize, key: &str, cap: usize) -> Option<usize> {
        let pieces: Vec<_> = (0..self.n_ops)
            .filter(|&i| {
                let a = &self.actors[i];
                a.token
                    .is_some_and(|t| t.kind == TokenKind::Hand && t.owner == owner)
                    && a.key() == key
            })
            .collect();
        if pieces.is_empty() {
            return None;
        }
        let stock = self.actors[owner]
            .fields
            .content
            .get_or_default::<SkillSummonStock>()
            .0
            .entry(key.to_owned())
            .or_default();
        *stock = (*stock + 1).min(cap.max(1));
        pieces.into_iter().find(|&i| self.deploy_docked(i))
    }

    pub fn clear_skill_summon_stock(&mut self, owner: usize, key: &str) {
        if let Some(s) = self.actors[owner]
            .fields
            .content
            .get_mut::<SkillSummonStock>()
        {
            s.0.remove(key);
        }
    }

    pub fn ready_hand_token(&mut self, i: usize) {
        let now = self.time();
        if let Some(due) = self.actors[i].fields.content.get_mut::<HandTokenDue>() {
            due.0 = now;
        }
    }

    pub fn respawn_hand_token_after(&mut self, i: usize, delay: f64, retry: f64) {
        self.respawn_hand_token_when(i, delay, retry, |_, _| 1.);
    }

    pub fn respawn_hand_token_when(
        &mut self,
        i: usize,
        delay: f64,
        retry: f64,
        multiplier: fn(&Battle, usize) -> f64,
    ) {
        if self.actors[i].token.is_none() {
            return;
        }
        self.keep_token_tile(i);
        let left = self.time();
        self.actors[i]
            .fields
            .content
            .insert(HandTokenDue(left + delay.max(0.)));
        let clock = ReturnClock::Periodic(retry);
        self.retry_summon(i, None, clock, move |b, owner| {
            let owner = owner?;
            let due = b.actors[i].content.get::<HandTokenDue>()?.0;
            let due = if due > left {
                left + (due - left) * multiplier(b, owner)
            } else {
                due
            };
            if b.time() + 1e-9 < due || !b.actors[owner].alive {
                return Some(clock);
            }
            (!b.redeploy_home(i, RedeployCost::BeforeDeploy)).then_some(clock)
        });
    }

    pub fn wait_for_summon_deck(&mut self, i: usize, max_deployed: usize) {
        if self.actors[i].token.is_none() {
            return;
        }
        let Some(u) = self.actors[i].unit_content() else {
            return;
        };
        let ready_at = self.time() + u.stats.respawn_time.max(0.);
        let deployment = self.actors[i].seq;
        self.keep_token_tile(i);
        let clock = ReturnClock::Periodic(0.25);
        self.retry_summon(i, Some(deployment), clock, move |b, owner| {
            let owner = owner?;
            if b.time() + 1e-9 < ready_at
                || !b.actors[owner].alive
                || !b.actors[owner]
                    .content
                    .get::<DeviceStock>()
                    .is_some_and(|s| s.available >= 1.)
            {
                return Some(clock);
            }
            let on_field = b.actors[..b.n_ops]
                .iter()
                .filter(|a| a.alive && a.summon_owner() == Some(owner))
                .count();
            if on_field >= max_deployed || !b.redeploy_home(i, RedeployCost::BeforeDeploy) {
                return Some(clock);
            }
            if let Some(stock) = b.actors[owner].fields.content.get_mut::<DeviceStock>() {
                stock.available -= 1.;
            }
            None
        });
    }

    pub fn start_token_countdown(&mut self, i: usize, lifetime: f64) {
        if lifetime > 0. {
            self.actors[i].persistent_token_flags(
                "token:countdown",
                json!({"invulnerable":true,"noHeal":true,"healFree":true}),
            );
            self.expire_token_after(i, lifetime);
        }
    }

    pub fn expire_token_after(&mut self, i: usize, lifetime: f64) {
        let seq = self.actors[i].seq;
        self.after_effect(lifetime, false, move |b| {
            if b.actors[i].seq == seq {
                b.withdraw_token(i);
            }
        });
    }

    /// Spawn an already resolved ally definition. Ordinary summons observe live
    /// occupants and downed operators. A mobile summon can share its birth cell.
    pub fn spawn_token(
        &mut self,
        definition: Rc<UnitContent>,
        name: Value,
        owner: Option<usize>,
        tile: Tile,
        placement: SummonPlacement,
    ) -> Option<usize> {
        self.spawn_token_with_setup(definition, name, owner, None, tile, placement, |_| {})
    }

    fn spawn_token_with_setup(
        &mut self,
        definition: Rc<UnitContent>,
        name: Value,
        owner: Option<usize>,
        seat: Option<usize>,
        tile: Tile,
        placement: SummonPlacement,
        setup: impl FnOnce(&mut Actor),
    ) -> Option<usize> {
        if !self.grid.inside(tile) {
            return None;
        }
        let index = self.actors.len();
        let mut actor = Actor::from_unit(definition, tile, name, &self.buff_seq);
        if let Some(owner) = owner {
            actor.fields.dir.clone_from(&self.actors.get(owner)?.dir);
            actor.field_owner = self.actors[owner].field_owner;
        } else if let Some(slot) =
            seat.or_else(|| self.field.owner_for_column(Some(f64::from(tile.1))))
        {
            actor.field_owner = Some(slot);
            actor.fields.dir = self.field.players[slot]
                .map_unit(tile, "RIGHT", false)
                .1
                .to_owned();
        }
        let kind = match placement {
            SummonPlacement::Tile => {
                if !self.grid.combat_tile(tile) || self.ally_occupying_tile(tile).is_some() {
                    return None;
                }
                TokenKind::Summoned
            }
            SummonPlacement::Mobile { x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                actor.fields.x = x;
                actor.fields.y = y;
                TokenKind::Mobile
            }
        };
        actor.token = Some(Token {
            owner: owner.unwrap_or(index),
            kind,
            removed: false,
        });
        if let Some(init) = actor.op.as_ref().and_then(|c| c.init_actor_state) {
            init(&mut actor.fields.content);
        }
        setup(&mut actor);
        self.push_actor(actor);
        self.install_actor_hooks(index);
        if self.deploy(index, false) {
            Some(index)
        } else {
            self.actors[index].removed = true;
            self.remove_actor_handlers(index);
            None
        }
    }

    pub fn ally_occupying_tile(&self, tile: Tile) -> Option<usize> {
        self.actors
            .iter()
            .position(|a| a.alive && !a.is_enemy() && !a.mobile_summon() && a.rest_tile() == tile)
    }

    pub fn reserved(&self, tile: Tile, deploying: Option<usize>) -> bool {
        self.tile_reserved(tile, deploying, deploying.is_none())
    }

    pub(super) fn clear_deployment_overlap(&mut self, tile: Tile) {
        for i in 0..self.actors.len() {
            let a = &self.actors[i];
            if a.alive && a.is_summon() && a.rest_tile() == tile && a.flag(Flag::DeployOverlap) {
                self.retreat(i, DeathReason::Killed, true, true);
            }
        }
    }

    pub fn occupied_or_down(&self, tile: Tile) -> bool {
        self.tile_reserved(tile, None, false)
    }

    fn tile_reserved(&self, tile: Tile, except: Option<usize>, include_waiting: bool) -> bool {
        if !(0..targeting::ROWS).contains(&tile.0) || !(0..targeting::COLS).contains(&tile.1) {
            return true;
        }
        let can_overlap = except
            .and_then(|i| self.actors.get(i))
            .is_some_and(|a| a.op.is_some() && !a.is_summon() && !a.is_device());
        self.actors.iter().enumerate().any(|(i, a)| {
            if Some(i) == except || a.is_enemy() || a.mobile_summon() {
                return false;
            }
            if a.alive {
                return a.rest_tile() == tile
                    && !(can_overlap && a.is_summon() && a.flag(Flag::DeployOverlap));
            }
            if a.removed || a.op.is_none() || a.token.is_some_and(|t| t.removed) {
                return false;
            }
            let down = a.is_waiting_operator() && a.seq != 0 && a.respawn.is_finite();
            (down || include_waiting) && a.rest_tile() == tile
        })
    }

    /// Current routes used by the wave, expanded to their traversed ground tiles.
    pub fn ground_path_tiles(&self) -> BTreeSet<Tile> {
        let mut on_path = BTreeSet::new();
        let [r0, r1, c0, c1] = self.grid.rect;
        let clamp = |p: Tile| (p.0.clamp(r0, r1), p.1.clamp(c0, c1));
        let routes = self
            .content
            .get::<TokenRoutes>()
            .map_or(&[][..], |routes| routes.0.as_slice());
        for route in routes {
            for leg in route.windows(2) {
                let mut point = clamp(leg[0]);
                // An unreachable leg contributes no tiles to the tactical path.
                for next in self.grid.field_path(point, clamp(leg[1])) {
                    extend_line(&mut on_path, point, next);
                    point = next;
                }
            }
        }
        on_path
    }

    pub fn tactical_point_with_preference(
        &self,
        owner: usize,
        preferred: Option<Tile>,
    ) -> Option<Tile> {
        preferred
            .filter(|&tile| {
                self.grid.ground_passable(tile)
                    && self.free_ground_summon_tile(tile)
                    && self.base_range_tiles_of(owner).any(|entry| entry == tile)
            })
            .or_else(|| self.tactical_point(owner))
    }

    pub fn tactical_point(&self, owner: usize) -> Option<Tile> {
        let actor = &self.actors[owner];
        let home = actor.tile();
        let on_path = self.ground_path_tiles();
        actor
            .op
            .as_ref()?
            .range
            .iter()
            .filter_map(|&local| {
                let [row, col] = local;
                let (r, c) = rotate_offset((row, col), &actor.dir);
                let p = (home.0 + r, home.1 + c);
                (self.grid.ground_passable(p) && self.grid.can_stand(p) && !self.reserved(p, None))
                    .then_some((
                        (
                            !on_path.contains(&p),
                            r.abs().max(c.abs()),
                            local[0].abs(),
                            local,
                        ),
                        p,
                    ))
            })
            .min_by_key(|&(k, _)| k)
            .map(|(_, p)| p)
    }

    pub fn reinforcement(&self, owner: usize) -> Option<usize> {
        self.actors[owner]
            .content
            .get::<Reinforcement>()?
            .0
            .filter(|&i| self.actors[i].alive)
    }

    pub fn set_reinforcement(&mut self, owner: usize, token: Option<usize>) {
        self.actors[owner]
            .fields
            .content
            .insert(Reinforcement(token));
    }

    pub(super) fn retire_token(&mut self, index: usize) {
        let actor = &mut self.actors[index];
        let Some(token) = actor.token.as_mut() else {
            return;
        };
        if let Some(pursuit) = actor.pursuit.take() {
            pursuit.tick.remove();
        }
        actor.fields.alive = false;
        actor.fields.active = false;
        token.removed = true;
        actor.fields.buffs.retain(|b| b.persist);
        actor.recalc();
        self.release(index);
    }

    pub(super) fn reinforcement_scale(&self, owner: usize, target: usize) -> f64 {
        self.reinforcement(owner)
            .filter(|&i| self.actors[target].blocker == Some(i))
            .and_then(|_| self.actors[owner].op.as_ref()?.profile.reinforcement_scale)
            .unwrap_or(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enemy_selectors_exclude_item_tokens_without_granting_damage_immunity() {
        for (id, selectable) in [
            ("token_10024_ebnhlz_rcube", false),
            ("token_10009_weedy_cannon", false),
            ("token_10019_nearl2_sword", true),
        ] {
            let mut token = Actor::new(id.into(), (0, 0), Stats::default());
            token.fields.alive = true;
            token.apply_token_flags(&Value::Null);
            assert_eq!(token.is_ally_aura_target(), selectable, "{id}");
            assert!(!token.flag(Flag::Invulnerable), "{id}");
        }
    }

    #[test]
    fn tactical_path_includes_cells_between_smoothed_points() {
        let mut tiles = BTreeSet::new();
        extend_line(&mut tiles, (9, 10), (12, 7));
        assert_eq!(tiles, BTreeSet::from([(9, 10), (10, 9), (11, 8), (12, 7)]));
    }
}
