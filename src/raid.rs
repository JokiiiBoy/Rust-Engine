//! The raid loop: players spawn into a map with a time limit, search
//! containers, and must reach an extraction point and hold there to get out
//! with what they carry. Dying, or still being in the raid when time runs
//! out, loses everything except the secure container (see
//! [`crate::inventory::Loadout::strip_on_death`]).
//!
//! Extracts can be always open, open only some raids, open late, cost
//! something to use, or need an item. Works the same for one player or a
//! server running many.

use crate::inventory::{pay, Grid, Item, ItemKind, Loadout, Store};
use crate::rng::Rng;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExtractRule {
    Always,
    /// Open in a fraction of raids (rolled at the start).
    Chance(f32),
    /// Opens after this many seconds of raid time.
    OpensAfter(f32),
    /// Costs items, paid on extraction.
    Pay(Vec<(ItemKind, u32)>),
    /// Needs an item in the inventory (a key, a flare); not used up.
    Requires(ItemKind),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extract {
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
    /// Seconds to stand in the zone.
    pub time: f32,
    pub rule: ExtractRule,
    pub open: bool,
}

impl Extract {
    pub fn new(name: impl Into<String>, position: Vec3, radius: f32, time: f32, rule: ExtractRule) -> Self {
        Self { name: name.into(), position, radius, time, rule, open: true }
    }

    /// Whether this player's inventory meets the extract's item rule.
    pub fn allows(&self, store: &impl Store) -> bool {
        match &self.rule {
            ExtractRule::Pay(cost) => cost.iter().all(|(k, n)| store.count_of(*k) >= *n),
            ExtractRule::Requires(k) => store.count_of(*k) > 0,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RaidStatus {
    InRaid,
    /// Holding in an extract zone; `left` seconds to go.
    Extracting { extract: usize, left: f32 },
    Extracted { extract: usize },
    Dead { killer: Option<u64> },
    /// Still in when time ran out.
    MissingInAction,
}

impl RaidStatus {
    pub fn active(&self) -> bool {
        matches!(self, RaidStatus::InRaid | RaidStatus::Extracting { .. })
    }
    /// Whether the player keeps their gear.
    pub fn survived(&self) -> bool {
        matches!(self, RaidStatus::Extracted { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Raider {
    pub id: u64,
    pub status: RaidStatus,
    pub spawn: Vec3,
    pub joined_at: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RaidEvent {
    ExtractStarted { raider: u64, extract: usize },
    ExtractCancelled { raider: u64, extract: usize },
    /// Pay any extract cost now with [`Raid::pay_extract`].
    Extracted { raider: u64, extract: usize },
    ExtractOpened { extract: usize },
    /// Seconds left (sent at 10, 5 and 1 minute marks).
    TimeWarning { left: f32 },
    TimeUp { missing: Vec<u64> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Raid {
    pub time: f32,
    pub duration: f32,
    pub extracts: Vec<Extract>,
    pub spawns: Vec<Vec3>,
    pub raiders: Vec<Raider>,
    pub rng: Rng,
    warned: u8,
    over: bool,
}

impl Raid {
    pub fn new(seed: u64, duration: f32, mut extracts: Vec<Extract>, spawns: Vec<Vec3>) -> Self {
        let mut rng = Rng::new(seed);
        for e in &mut extracts {
            e.open = match e.rule {
                ExtractRule::Chance(p) => rng.chance(p),
                ExtractRule::OpensAfter(t) => t <= 0.0,
                _ => true,
            };
        }
        Self { time: 0.0, duration, extracts, spawns, raiders: Vec::new(), rng, warned: 0, over: false }
    }

    pub fn time_left(&self) -> f32 {
        (self.duration - self.time).max(0.0)
    }

    pub fn raider(&self, id: u64) -> Option<&Raider> {
        self.raiders.iter().find(|r| r.id == id)
    }

    fn raider_mut(&mut self, id: u64) -> Option<&mut Raider> {
        self.raiders.iter_mut().find(|r| r.id == id)
    }

    /// Add a player; returns their spawn point, as far as possible from
    /// everyone else in the raid (random among the best few).
    pub fn join(&mut self, id: u64) -> Vec3 {
        let others: Vec<Vec3> = self.raiders.iter().filter(|r| r.status.active()).map(|r| r.spawn).collect();
        let mut scored: Vec<(f32, Vec3)> = self.spawns.iter().map(|s| (others.iter().map(|o| o.distance(*s)).fold(f32::INFINITY, f32::min), *s)).collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Random among the spawns nearly as far from everyone as the best.
        let best = scored.first().map_or(0.0, |s| s.0);
        let top = scored.iter().take_while(|s| !best.is_finite() || s.0 >= best * 0.75).count();
        let spawn = if top == 0 { Vec3::ZERO } else { scored[self.rng.range_u32(0, top as u32 - 1) as usize].1 };
        self.raiders.retain(|r| r.id != id);
        self.raiders.push(Raider { id, status: RaidStatus::InRaid, spawn, joined_at: self.time });
        spawn
    }

    pub fn kill(&mut self, id: u64, killer: Option<u64>) {
        if let Some(r) = self.raider_mut(id) {
            if r.status.active() {
                r.status = RaidStatus::Dead { killer };
            }
        }
    }

    /// Open extracts this player could use now (for the HUD).
    pub fn open_extracts(&self) -> impl Iterator<Item = (usize, &Extract)> {
        self.extracts.iter().enumerate().filter(|(_, e)| e.open)
    }

    /// Advance the raid. `positions` are (id, position) of raiders in the
    /// raid; `allowed(id, extract)` says whether a player meets an
    /// extract's item rule (use [`Extract::allows`] on their inventory).
    pub fn update(&mut self, dt: f32, positions: &[(u64, Vec3)], allowed: impl Fn(u64, usize) -> bool) -> Vec<RaidEvent> {
        let mut ev = Vec::new();
        if self.over {
            return ev;
        }
        self.time += dt;
        for (i, e) in self.extracts.iter_mut().enumerate() {
            if let ExtractRule::OpensAfter(t) = e.rule {
                if !e.open && self.time >= t {
                    e.open = true;
                    ev.push(RaidEvent::ExtractOpened { extract: i });
                }
            }
        }
        for &(id, p) in positions {
            let Some(r) = self.raiders.iter_mut().find(|r| r.id == id) else { continue };
            let zone = self.extracts.iter().position(|e| e.open && e.position.distance(p) <= e.radius);
            match (r.status, zone) {
                (RaidStatus::InRaid, Some(x)) if allowed(id, x) => {
                    r.status = RaidStatus::Extracting { extract: x, left: self.extracts[x].time };
                    ev.push(RaidEvent::ExtractStarted { raider: id, extract: x });
                }
                (RaidStatus::Extracting { extract, left }, Some(x)) if x == extract => {
                    let left = left - dt;
                    if left <= 0.0 {
                        r.status = RaidStatus::Extracted { extract };
                        ev.push(RaidEvent::Extracted { raider: id, extract });
                    } else {
                        r.status = RaidStatus::Extracting { extract, left };
                    }
                }
                (RaidStatus::Extracting { extract, .. }, _) => {
                    r.status = RaidStatus::InRaid;
                    ev.push(RaidEvent::ExtractCancelled { raider: id, extract });
                }
                _ => {}
            }
        }
        let left = self.time_left();
        for (k, mark) in [600.0, 300.0, 60.0].iter().enumerate() {
            if left <= *mark && self.warned <= k as u8 && self.duration > *mark {
                self.warned = k as u8 + 1;
                ev.push(RaidEvent::TimeWarning { left });
            }
        }
        if left <= 0.0 {
            self.over = true;
            let mut missing = Vec::new();
            for r in &mut self.raiders {
                if r.status.active() {
                    r.status = RaidStatus::MissingInAction;
                    missing.push(r.id);
                }
            }
            ev.push(RaidEvent::TimeUp { missing });
        }
        ev
    }

    /// Take an extract's cost (call on `Extracted`).
    pub fn pay_extract(&self, extract: usize, store: &mut impl Store) -> bool {
        match self.extracts.get(extract).map(|e| &e.rule) {
            Some(ExtractRule::Pay(cost)) => pay(store, cost),
            _ => true,
        }
    }

    /// Everyone is out, dead or missing.
    pub fn finished(&self) -> bool {
        self.over || (!self.raiders.is_empty() && self.raiders.iter().all(|r| !r.status.active()))
    }
}

/// Apply the outcome to a player's loadout: on death or MIA, strip it and
/// return what's lost (to drop as a body, or delete); on extraction,
/// nothing is lost.
pub fn settle(status: RaidStatus, loadout: &mut Loadout) -> Vec<Item> {
    if status.survived() {
        Vec::new()
    } else {
        loadout.strip_on_death()
    }
}

/// A searchable container (crate, body, safe). Items are revealed one by
/// one as a player searches, like rummaging through it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LootBox {
    pub position: Vec3,
    pub grid: Grid,
    /// Seconds to reveal each item.
    pub per_item: f32,
    /// (player, seconds searched).
    pub searched: Vec<(u64, f32)>,
    /// Locked until opened with this key item.
    pub key: Option<ItemKind>,
}

impl LootBox {
    pub fn new(position: Vec3, grid: Grid, per_item: f32) -> Self {
        Self { position, grid, per_item, searched: Vec::new(), key: None }
    }

    /// Search for `dt` seconds; returns how many items this player can see.
    pub fn search(&mut self, who: u64, dt: f32) -> usize {
        let i = match self.searched.iter().position(|(w, _)| *w == who) {
            Some(i) => i,
            None => {
                self.searched.push((who, 0.0));
                self.searched.len() - 1
            }
        };
        self.searched[i].1 += dt;
        self.revealed(who)
    }

    pub fn revealed(&self, who: u64) -> usize {
        let t = self.searched.iter().find(|(w, _)| *w == who).map_or(0.0, |s| s.1);
        if self.per_item <= 0.0 {
            return self.grid.items.len();
        }
        ((t / self.per_item) as usize).min(self.grid.items.len())
    }

    /// Unlock with a key from the player's inventory.
    pub fn unlock(&mut self, store: &impl Store) -> bool {
        match self.key {
            Some(k) if store.count_of(k) == 0 => false,
            _ => {
                self.key = None;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{ItemDef, ItemDefs};

    fn raid() -> Raid {
        Raid::new(
            1,
            900.0,
            vec![
                Extract::new("road", Vec3::new(100.0, 0.0, 0.0), 5.0, 8.0, ExtractRule::Always),
                Extract::new("tunnel", Vec3::new(-100.0, 0.0, 0.0), 5.0, 8.0, ExtractRule::OpensAfter(300.0)),
                Extract::new("boat", Vec3::new(0.0, 0.0, 100.0), 5.0, 8.0, ExtractRule::Pay(vec![(0, 500)])),
            ],
            vec![Vec3::new(0.0, 0.0, -50.0), Vec3::new(50.0, 0.0, 50.0), Vec3::new(-50.0, 0.0, 50.0)],
        )
    }

    #[test]
    fn extract_hold_and_cancel() {
        let mut r = raid();
        let s1 = r.join(1);
        let s2 = r.join(2);
        assert_ne!(s1, s2);
        let at_road = [(1, Vec3::new(98.0, 0.0, 0.0))];
        assert!(matches!(r.update(1.0, &at_road, |_, _| true)[0], RaidEvent::ExtractStarted { raider: 1, extract: 0 }));
        r.update(5.0, &at_road, |_, _| true);
        // Step out: cancelled.
        assert!(matches!(r.update(1.0, &[(1, Vec3::ZERO)], |_, _| true)[0], RaidEvent::ExtractCancelled { .. }));
        r.update(1.0, &at_road, |_, _| true);
        let ev = r.update(8.5, &at_road, |_, _| true);
        assert!(ev.contains(&RaidEvent::Extracted { raider: 1, extract: 0 }));
        assert!(r.raider(1).unwrap().status.survived());
        // The tunnel is closed early, then opens.
        assert!(r.update(1.0, &[(2, Vec3::new(-100.0, 0.0, 0.0))], |_, _| true).is_empty());
        let ev = r.update(300.0, &[(2, Vec3::new(-100.0, 0.0, 0.0))], |_, _| true);
        assert!(ev.contains(&RaidEvent::ExtractOpened { extract: 1 }));
        // The paid boat refuses a player who can't pay.
        let mut r = raid();
        r.join(3);
        assert!(r.update(1.0, &[(3, Vec3::new(0.0, 0.0, 100.0))], |_, x| x != 2).is_empty());
    }

    #[test]
    fn time_up_and_gear_loss() {
        let mut d = ItemDefs::new();
        let rifle = d.add(ItemDef::new("rifle", 4, 2));
        let case = d.add(ItemDef::new("case", 2, 2).container(2, 2));
        let mut r = raid();
        r.join(1);
        r.join(2);
        r.kill(2, Some(1));
        let mut warnings = 0;
        let mut missing = Vec::new();
        for _ in 0..95 {
            for e in r.update(10.0, &[], |_, _| true) {
                match e {
                    RaidEvent::TimeWarning { .. } => warnings += 1,
                    RaidEvent::TimeUp { missing: m } => missing = m,
                    _ => {}
                }
            }
        }
        assert_eq!(warnings, 3);
        assert_eq!(missing, vec![1]);
        assert!(r.finished());
        let mut l = Loadout::new().with_slot("primary", 0, false).with_slot("secure", 0, true);
        l.equip(&d, 0, d.make(rifle, 1)).unwrap();
        l.equip(&d, 1, d.make(case, 1)).unwrap();
        let lost = settle(r.raider(1).unwrap().status, &mut l);
        assert_eq!(lost.len(), 1);
        assert!(l.get("secure").is_some());
    }

    #[test]
    fn searching_reveals_items() {
        let mut d = ItemDefs::new();
        let can = d.add(ItemDef::new("can", 1, 1));
        let key = d.add(ItemDef::new("key", 1, 1));
        let mut g = Grid::new(3, 3);
        for _ in 0..4 {
            g.insert(&d, d.make(can, 1)).unwrap();
        }
        let mut b = LootBox::new(Vec3::ZERO, g, 1.5);
        assert_eq!(b.search(1, 1.0), 0);
        assert_eq!(b.search(1, 2.5), 2);
        assert_eq!(b.revealed(2), 0);
        assert_eq!(b.search(1, 10.0), 4);
        b.key = Some(key);
        assert!(!b.unlock(&Grid::new(1, 1)));
        let mut pocket = Grid::new(1, 1);
        pocket.insert(&d, d.make(key, 1)).unwrap();
        assert!(b.unlock(&pocket));
    }
}
