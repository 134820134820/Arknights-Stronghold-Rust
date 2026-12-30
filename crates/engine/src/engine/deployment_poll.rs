use super::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) enum CardPolicy {
    Default,
    Unique,
    Queued,
}

#[derive(Clone, Copy, Debug)]
enum CardState {
    Ready,
    Occupied,
    Cooling(f64),
    QueueCooling(f64),
}

#[derive(Clone, Copy, Debug)]
pub(in crate::engine) struct SummonCard {
    policy: CardPolicy,
    state: CardState,
    period: f64,
    pub stock: f64,
    pub capacity: f64,
    pending: u32,
    pub deployed: usize,
    pub limit: usize,
    last_draw: f64,
    last_recycle: f64,
    paused_at: Option<f64>,
}

impl SummonCard {
    pub fn new(def: &Value, id: &str, period: f64) -> Self {
        // Season data without a `cardPolicy` field: these are the policies of the corresponding hand cards.
        let policy = match def["cardPolicy"].as_u64() {
            Some(1) => CardPolicy::Unique,
            Some(2) => CardPolicy::Queued,
            Some(_) => CardPolicy::Default,
            None => match id {
                "token_10002_kalts_mon3tr"
                | "token_10017_skadi2_dedant"
                | "token_10009_weedy_cannon"
                | "token_10026_bgsnow_subbow"
                | "token_10034_ray_sndbst"
                | "token_10032_jesca2_jckshd"
                | "token_10069_mcnist_mcgraf" => CardPolicy::Unique,
                "token_10070_aphris_pc" => CardPolicy::Queued,
                _ => CardPolicy::Default,
            },
        };
        let limit = def["maxDeployCount"].as_u64().or_else(|| {
            list(&def["talents"])
                .iter()
                .find_map(|talent| talent["bb"]["max_deploy_count"].as_u64())
        });
        let capacity = num(
            def,
            "inventoryCapacity",
            if policy == CardPolicy::Queued {
                num(def, "count", 1.)
            } else {
                f64::INFINITY
            },
        )
        .max(0.);
        Self {
            policy,
            state: CardState::Ready,
            period: period.max(0.),
            stock: num(def, "remainingCount", capacity).clamp(0., capacity),
            capacity,
            pending: 0,
            deployed: 0,
            limit: limit.map_or(usize::MAX, |n| n as usize),
            last_draw: f64::NEG_INFINITY,
            last_recycle: f64::NEG_INFINITY,
            paused_at: None,
        }
    }

    fn update(&mut self, now: f64) {
        if self.paused_at.is_some() {
            return;
        }
        loop {
            match self.state {
                CardState::Cooling(until) if until <= now + 1e-9 => self.state = CardState::Ready,
                CardState::QueueCooling(until) if until <= now + 1e-9 => {
                    self.pending = self.pending.saturating_sub(1);
                    self.state = if self.pending == 0 {
                        CardState::Ready
                    } else {
                        CardState::QueueCooling(until + self.period)
                    };
                }
                _ => break,
            }
        }
    }

    pub fn can_draw(&mut self, now: f64, occupies: bool) -> bool {
        self.update(now);
        let ready = match self.state {
            CardState::Ready => true,
            CardState::QueueCooling(_) => self.stock >= f64::from(self.pending) + 1.,
            _ => false,
        };
        ready && self.stock >= 1. && (!occupies || self.deployed < self.limit)
    }

    fn draw(&mut self, now: f64, reduce: bool, occupies: bool, update_state: bool) {
        self.update(now);
        self.deployed += usize::from(occupies);
        if reduce && self.stock.is_finite() {
            self.stock = (self.stock - 1.).max(0.);
        }
        if !update_state {
            return;
        }
        self.last_draw = now;
        self.state = match self.policy {
            CardPolicy::Default => CardState::Cooling(now + self.period),
            CardPolicy::Unique => CardState::Occupied,
            CardPolicy::Queued => match self.state {
                CardState::QueueCooling(_) => self.state,
                _ => CardState::Cooling(now + self.period),
            },
        };
    }

    fn recycle(&mut self, now: f64, occupied: bool) {
        self.deployed -= usize::from(occupied);
        self.last_recycle = now;
        if self.policy == CardPolicy::Unique && matches!(self.state, CardState::Occupied) {
            self.state = CardState::Cooling(now + self.period);
        }
    }

    pub fn recharge(&mut self, now: f64, amount: f64, queue: bool) {
        self.update(now);
        self.stock = (self.stock + amount.max(0.)).min(self.capacity);
        if self.policy == CardPolicy::Queued && queue {
            self.pending = self
                .pending
                .saturating_add(amount.max(0.) as u32)
                .min(self.stock as u32);
            if self.pending > 0 && !matches!(self.state, CardState::QueueCooling(_)) {
                let until = match self.state {
                    CardState::Cooling(until) => until,
                    _ => now + self.period,
                };
                self.state = CardState::QueueCooling(until);
            }
        }
    }

    /// Nothing is drawn from the card before the piece on the board has recovered.
    fn hold(&mut self, now: f64, seconds: f64) {
        self.state = CardState::Cooling(now + seconds.max(0.));
    }

    fn set_period(&mut self, now: f64, period: f64) {
        let period = period.max(0.);
        if self.period == period {
            return;
        }
        self.period = period;
        // A kit can set the effective period from the deploy or recycle hook.
        if let CardState::Cooling(until) = &mut self.state {
            if self.last_draw == now && self.policy != CardPolicy::Unique
                || self.last_recycle == now && self.policy == CardPolicy::Unique
            {
                *until = now + period;
            }
        }
    }

    fn adjust_remaining(&mut self, now: f64, seconds: f64) {
        let time = self.paused_at.unwrap_or(now);
        if let CardState::Cooling(until) | CardState::QueueCooling(until) = &mut self.state {
            *until = (*until + seconds).max(time);
        }
    }

    fn pause(&mut self, now: f64, pause: bool) {
        if pause {
            self.update(now);
            self.paused_at.get_or_insert(now);
        } else if let Some(at) = self.paused_at.take() {
            if let CardState::Cooling(until) | CardState::QueueCooling(until) = &mut self.state {
                *until += now - at;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::engine) struct BoardPiece {
    pub actor: usize,
    tile: Tile,
    dir: &'static str,
}

#[derive(Debug, Default)]
pub(in crate::engine) struct SeatDeployments {
    pieces: Vec<BoardPiece>,
    suppress_next: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::engine) struct DeployTerms {
    pub cost: Option<f64>,
    pub dir: Option<&'static str>,
    pub force_reduce: bool,
}

pub(super) fn board_dir(a: &Actor) -> &'static str {
    match a.direction() {
        "UP" => "UP",
        "DOWN" => "DOWN",
        "LEFT" => "LEFT",
        _ => "RIGHT",
    }
}

fn board_piece(actor: usize, a: &Actor) -> BoardPiece {
    BoardPiece {
        actor,
        tile: a.home,
        dir: board_dir(a),
    }
}

pub(super) fn board_seats(
    field: &TeamField,
    actors: &[Actor],
    inputs: &[Value],
) -> Vec<SeatDeployments> {
    field
        .players
        .iter()
        .zip(inputs)
        .enumerate()
        .map(|(seat, (player, input))| {
            let mut pieces: Vec<_> = (player.roster_start..player.roster_end)
                .filter(|&i| !actors[i].defer_deploy)
                .map(|i| board_piece(i, &actors[i]))
                .collect();
            if input["deploymentOrderSorted"] != true {
                pieces.sort_by_key(|piece| {
                    board_order(field, seat, piece, actors[piece.actor].is_summon())
                });
            }
            SeatDeployments {
                pieces,
                suppress_next: false,
            }
        })
        .collect()
}

fn board_order(
    field: &TeamField,
    seat: usize,
    piece: &BoardPiece,
    token: bool,
) -> (bool, Reverse<i32>, i32, Reverse<i32>) {
    let (row, col) = piece.tile;
    let distance = field.players[seat]
        .boss_deployment_boundary(col)
        .map_or(0, |edge| (col - edge).abs());
    (token, Reverse(distance), col, Reverse(row))
}

impl Battle {
    /// The seat's operators on the board in deployment order, including those on cooldown.
    pub fn board_operators(&self, seat: usize) -> impl Iterator<Item = usize> + '_ {
        self.seat_deployments[seat].pieces.iter().filter_map(|p| {
            let a = &self.actors[p.actor];
            (a.is_operator() && !a.removed).then_some(p.actor)
        })
    }

    /// Replacements join the end of the hand. Sort only the opening roster.
    pub(super) fn replace_board_piece(&mut self, replaced: usize, arrived: usize) {
        let seat = self.field_slot(replaced);
        let pieces = &mut self.seat_deployments[seat].pieces;
        pieces.retain(|p| p.actor != replaced);
        pieces.push(board_piece(arrived, &self.actors[arrived]));
    }

    pub fn board_tile_taken(&self, tile: Tile) -> bool {
        self.seat_deployments
            .iter()
            .flat_map(|seat| &seat.pieces)
            .any(|p| p.tile == tile && !self.actors[p.actor].removed)
    }

    /// Move the board position for future redeployments and replacements.
    pub fn move_board_piece(&mut self, i: usize, from: Tile, to: Tile) {
        let seat = self.field_slot(i);
        let pieces = &mut self.seat_deployments[seat].pieces;
        if let Some(piece) = pieces.iter_mut().find(|p| p.actor == i && p.tile == from) {
            piece.tile = to;
            self.actors[i].home = to;
        }
    }

    /// Whether the tile takes the piece; a melee piece placeable on ranged tiles fits both kinds.
    pub(super) fn tile_suits(&self, i: usize, p: Tile) -> bool {
        let ground = self.grid.can_stand(p);
        let ranged = self.grid.can_stand_ranged(p);
        let op = self.actors[i].op.as_ref();
        match op.and_then(|u| u.deployment_position) {
            Some(DeploymentPosition::Melee) if op.is_some_and(|u| u.place_on_ranged) => {
                ground || ranged
            }
            Some(DeploymentPosition::Melee) => ground,
            Some(DeploymentPosition::Ranged) => ranged,
            Some(DeploymentPosition::Either) => ground || ranged,
            _ => true,
        }
    }

    pub fn suppress_auto_deploy_next_poll(&mut self, actor: usize) {
        let seat = self.field_slot(actor);
        self.seat_deployments[seat].suppress_next = true;
    }

    pub(super) fn ordinary_deployment_poll(&mut self, seat: usize) {
        let poll = &mut self.seat_deployments[seat];
        if poll.pieces.is_empty() || std::mem::take(&mut poll.suppress_next) {
            return;
        }
        for n in 0..self.seat_deployments[seat].pieces.len() {
            let piece = self.seat_deployments[seat].pieces[n];
            if self.auto_deploy(piece) {
                return;
            }
        }
    }

    fn auto_deploy(&mut self, piece: BoardPiece) -> bool {
        let i = piece.actor;
        let a = &self.actors[i];
        if a.alive || a.removed || a.removing || a.defer_deploy || a.op.is_none() {
            return false;
        }
        let now = self.time();
        let payment = if let Some(token) = a.token {
            let payment = if a.recovering { RedeployCost::Free } else { a.return_payment };
            let Some(card) = a.summon_card else {
                return false;
            };
            if token.removed
                || !token.owner.is_none_or(|host| self.actors[host].alive)
                || !self.summon_cards[card].can_draw(now, !a.summon_no_occupy)
            {
                return false;
            }
            payment
        } else if a.respawn <= now + 1e-9 {
            RedeployCost::Effective
        } else {
            return false;
        };
        let p = piece.tile;
        if !self.grid.combat_tile(p) || self.reserved(p, Some(i)) {
            return false;
        }
        let buildable = self.tile_suits(i, p);
        if a.summon_excludes_walk_enemy
            && self.walk_enemy_on(p)
            && !(a.summon_allows_walk_enemy_in_range
                && a.summon_owner().is_some_and(|host| {
                    !self.actors[host].hidden && self.range_tiles_of(host).any(|tile| tile == p)
                }))
        {
            return false;
        }
        if !a
            .auto_deploy_condition
            .map_or(buildable, |check| check(self, i, p))
        {
            return false;
        }
        let cost = self.redeploy_charge(i, payment);
        self.deploy_at(
            i,
            false,
            Some(p),
            None,
            DeployTerms {
                cost,
                dir: Some(piece.dir),
                force_reduce: false,
            },
        )
    }

    pub(super) fn draw_summon_card(&mut self, i: usize, reduce: bool) {
        let now = self.time();
        let a = &mut self.actors[i];
        a.recovering = false;
        if let Some(index) = a.summon_card {
            a.summon_counted = true;
            self.summon_cards[index].draw(
                now,
                reduce,
                !a.summon_no_occupy,
                !a.summon_no_state_update,
            );
        }
    }

    pub(in crate::engine) fn recycle_summon_card(&mut self, i: usize) {
        let now = self.time();
        let a = &mut self.actors[i];
        if let Some(index) = a.summon_card
            && std::mem::take(&mut a.summon_counted)
        {
            self.summon_cards[index].recycle(now, !a.summon_no_occupy);
        }
    }

    /// The rally point revives on its tile after `seconds` at no cost.
    pub fn recover_token_after(&mut self, i: usize, seconds: f64) {
        self.keep_token_tile(i);
        let now = self.time();
        let a = &mut self.actors[i];
        if let Some(index) = a.summon_card {
            a.recovering = true;
            self.summon_cards[index].hold(now, seconds);
        }
    }

    pub fn set_summon_redeploy_period(&mut self, i: usize, period: f64) {
        let now = self.time();
        if let Some(index) = self.actors[i].summon_card {
            self.summon_cards[index].set_period(now, period);
        }
    }

    pub fn adjust_summon_cooldown(&mut self, i: usize, seconds: f64) {
        let now = self.time();
        if let Some(index) = self.actors[i].summon_card {
            self.summon_cards[index].adjust_remaining(now, seconds);
        }
    }

    pub fn pause_summon_cooldown(&mut self, i: usize, pause: bool) {
        let now = self.time();
        if let Some(index) = self.actors[i].summon_card {
            self.summon_cards[index].pause(now, pause);
        }
    }

    pub fn walk_enemy_on(&self, tile: Tile) -> bool {
        self.actors[self.n_ops..]
            .iter()
            .any(|a| a.alive && !a.hidden && a.is_enemy() && !a.is_flying() && a.tile() == tile)
    }

    pub fn set_summon_deployment_condition(
        &mut self,
        i: usize,
        check: fn(&Self, usize, Tile) -> bool,
    ) {
        self.actors[i].auto_deploy_condition = Some(check);
    }
}
