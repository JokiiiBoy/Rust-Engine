//! Snap-grid base building: foundations, floors, walls, doorways (with
//! doors), windows, stairs and roofs on a square grid. Pieces need support:
//! stability flows from foundations up through walls and out across floors,
//! weakening with height and overhang, and anything that loses support
//! collapses. Pieces have tiers (twig, wood, stone, metal... defined by the
//! game) with hit points, costs and decay, and a base has an owner list
//! (building privilege).
//!
//! [`Base::brushes`] gives collision brushes for the character controller
//! and bullets ([`crate::ballistics::Scene`]), with each brush mapped back
//! to its piece so damage can be applied.

use crate::collision::{Brush, Plane};
use crate::inventory::{pay, ItemKind, Store};
use glam::{IVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PieceKind {
    Foundation,
    Floor,
    Wall,
    Doorway,
    Window,
    Stairs,
    Roof,
}

impl PieceKind {
    pub const ALL: [PieceKind; 7] = [Self::Foundation, Self::Floor, Self::Wall, Self::Doorway, Self::Window, Self::Stairs, Self::Roof];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn on_edge(self) -> bool {
        matches!(self, Self::Wall | Self::Doorway | Self::Window)
    }
    fn is_deck(self) -> bool {
        matches!(self, Self::Foundation | Self::Floor | Self::Roof)
    }
}

/// Which edge of a cell: `North` is the +z edge, `East` the +x edge. South
/// and west edges are stored as the neighbor's north and east.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    North,
    East,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
    Deck(IVec3),
    Interior(IVec3),
    Edge(IVec3, Edge),
}

/// Where a piece goes: a cell (x, level, z), plus an edge for walls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub kind: PieceKind,
    pub cell: IVec3,
    pub edge: Option<Edge>,
}

impl Placement {
    fn slot(&self) -> Slot {
        if self.kind.on_edge() {
            Slot::Edge(self.cell, self.edge.unwrap_or(Edge::North))
        } else if self.kind == PieceKind::Stairs {
            Slot::Interior(self.cell)
        } else {
            Slot::Deck(self.cell)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub kind: PieceKind,
    pub cell: IVec3,
    pub edge: Option<Edge>,
    pub tier: u8,
    pub hp: f32,
    /// 0-1; recomputed on every change.
    pub stability: f32,
    /// Doorways only: `Some(open)` once a door is hung.
    pub door: Option<bool>,
}

impl Piece {
    pub fn placement(&self) -> Placement {
        Placement { kind: self.kind, cell: self.cell, edge: self.edge }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tier {
    pub name: String,
    /// Hit points of a wall at this tier (other kinds scale by `kind_hp`).
    pub hp: f32,
    /// Cost of a wall at this tier (other kinds scale by `kind_cost`).
    pub cost: Vec<(ItemKind, u32)>,
    /// Hit points lost per hour when upkeep isn't paid.
    pub decay: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildRules {
    /// Cell size, meters.
    pub cell: f32,
    /// Wall height (one level).
    pub height: f32,
    pub thickness: f32,
    /// How deep foundations reach: they can stand on ground this far below.
    pub foundation_depth: f32,
    pub tiers: Vec<Tier>,
    /// Per [`PieceKind`] (in `ALL` order) multipliers of tier cost and hp.
    pub kind_cost: [f32; 7],
    pub kind_hp: [f32; 7],
    /// Below this, pieces collapse.
    pub min_stability: f32,
    /// Stability kept per level stacked up.
    pub stack: f32,
    /// Stability kept per cell a floor hangs out past its support.
    pub overhang: f32,
    /// Others can't build within this distance of a base they aren't
    /// authorized on.
    pub privilege_radius: f32,
    /// Fraction of the build cost paid per day as upkeep.
    pub upkeep: f32,
}

impl Default for BuildRules {
    fn default() -> Self {
        Self {
            cell: 3.0,
            height: 3.0,
            thickness: 0.2,
            foundation_depth: 1.5,
            tiers: vec![Tier { name: "basic".into(), hp: 250.0, cost: Vec::new(), decay: 10.0 }],
            kind_cost: [1.5, 1.0, 1.0, 0.7, 0.8, 1.2, 1.0],
            kind_hp: [1.6, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            min_stability: 0.1,
            stack: 0.85,
            overhang: 0.5,
            privilege_radius: 30.0,
            upkeep: 0.1,
        }
    }
}

impl BuildRules {
    pub fn cost(&self, kind: PieceKind, tier: u8) -> Vec<(ItemKind, u32)> {
        let k = self.kind_cost[kind.index()];
        self.tiers.get(tier as usize).map_or(Vec::new(), |t| t.cost.iter().map(|(i, n)| (*i, (*n as f32 * k).ceil() as u32)).collect())
    }
    pub fn max_hp(&self, kind: PieceKind, tier: u8) -> f32 {
        self.tiers.get(tier as usize).map_or(100.0, |t| t.hp) * self.kind_hp[kind.index()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildError {
    Occupied,
    NoSupport,
    /// Foundation not on the ground (floating, or buried).
    NotOnGround,
    NoPrivilege,
    CantAfford,
    NoSuchPiece,
    BadTier,
}

/// One base: a grid with an origin and facing, its pieces and owners.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Base {
    /// World position of cell (0, 0, 0)'s corner at foundation top height.
    pub origin: Vec3,
    pub yaw: f32,
    pub authorized: Vec<u64>,
    /// Piece slots; `None` where a piece was removed (ids stay stable).
    pub pieces: Vec<Option<Piece>>,
}

impl Base {
    pub fn new(owner: u64, origin: Vec3, yaw: f32) -> Self {
        Self { origin, yaw, authorized: vec![owner], pieces: Vec::new() }
    }

    fn rot(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    pub fn to_world(&self, local: Vec3) -> Vec3 {
        self.origin + self.rot() * local
    }

    pub fn to_local(&self, world: Vec3) -> Vec3 {
        self.rot().inverse() * (world - self.origin)
    }

    pub fn authorized(&self, who: u64) -> bool {
        self.authorized.contains(&who)
    }

    /// Whether `who` may build at `p` as far as this base is concerned.
    pub fn allows(&self, rules: &BuildRules, who: u64, p: Vec3) -> bool {
        self.authorized(who) || self.pieces.iter().flatten().all(|pc| self.piece_center(rules, pc).distance(p) > rules.privilege_radius)
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &Piece)> {
        self.pieces.iter().enumerate().filter_map(|(i, p)| p.as_ref().map(|p| (i, p)))
    }

    pub fn get(&self, id: usize) -> Option<&Piece> {
        self.pieces.get(id).and_then(|p| p.as_ref())
    }

    /// The placement nearest a world point a player is aiming at.
    pub fn snap(&self, rules: &BuildRules, kind: PieceKind, aim: Vec3) -> Placement {
        let p = self.to_local(aim);
        let fx = p.x / rules.cell;
        let fz = p.z / rules.cell;
        let mut cell = IVec3::new(fx.floor() as i32, (p.y / rules.height).round() as i32, fz.floor() as i32);
        if kind == PieceKind::Foundation {
            cell.y = 0;
        }
        if kind.is_deck() && kind != PieceKind::Foundation {
            cell.y = cell.y.max(1);
        }
        let mut edge = None;
        if kind.on_edge() {
            let (u, v) = (fx - fx.floor(), fz - fz.floor());
            let d = [(v, 0), (1.0 - v, 1), (u, 2), (1.0 - u, 3)];
            let side = d.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
            edge = Some(match side {
                0 => {
                    cell.z -= 1;
                    Edge::North
                }
                1 => Edge::North,
                2 => {
                    cell.x -= 1;
                    Edge::East
                }
                _ => Edge::East,
            });
        }
        Placement { kind, cell, edge }
    }

    fn index(&self) -> HashMap<Slot, usize> {
        self.iter().map(|(i, p)| (p.placement().slot(), i)).collect()
    }

    /// Recompute stability for every piece. Returns ids that fell below the
    /// minimum (not yet removed).
    fn settle(&mut self, rules: &BuildRules) -> Vec<usize> {
        let idx = self.index();
        let n = self.pieces.len();
        let mut stab = vec![0.0f32; n];
        for (i, p) in self.iter() {
            if p.kind == PieceKind::Foundation {
                stab[i] = 1.0;
            }
        }
        let get = |stab: &[f32], s: Slot| idx.get(&s).map_or(0.0, |&i| stab[i]);
        for _ in 0..n + 2 {
            let mut changed = false;
            for (i, p) in self.pieces.iter().enumerate() {
                let Some(p) = p else { continue };
                if p.kind == PieceKind::Foundation {
                    continue;
                }
                let c = p.cell;
                let s = match p.kind {
                    PieceKind::Wall | PieceKind::Doorway | PieceKind::Window => {
                        let e = p.edge.unwrap_or(Edge::North);
                        let other = c + if e == Edge::North { IVec3::Z } else { IVec3::X };
                        let k = if c.y == 0 { 1.0 } else { rules.stack };
                        let on_deck = get(&stab, Slot::Deck(c)).max(get(&stab, Slot::Deck(other))) * k;
                        let on_wall = get(&stab, Slot::Edge(c - IVec3::Y, e)) * rules.stack;
                        on_deck.max(on_wall)
                    }
                    PieceKind::Floor | PieceKind::Roof => {
                        let below = c - IVec3::Y;
                        let walls = [Slot::Edge(below, Edge::North), Slot::Edge(below, Edge::East), Slot::Edge(below - IVec3::Z, Edge::North), Slot::Edge(below - IVec3::X, Edge::East)];
                        let held = walls.iter().map(|s| get(&stab, *s)).fold(0.0, f32::max);
                        let side = [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z].iter().map(|d| get(&stab, Slot::Deck(c + *d))).fold(0.0, f32::max) * rules.overhang;
                        held.max(side)
                    }
                    PieceKind::Stairs => get(&stab, Slot::Deck(c)),
                    PieceKind::Foundation => 1.0,
                };
                if s > stab[i] + 1e-5 {
                    stab[i] = s;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut weak = Vec::new();
        for (i, p) in self.pieces.iter_mut().enumerate() {
            if let Some(p) = p {
                p.stability = stab[i];
                if stab[i] < rules.min_stability {
                    weak.push(i);
                }
            }
        }
        weak
    }

    /// Remove pieces that lost support. Returns their ids.
    fn collapse(&mut self, rules: &BuildRules) -> Vec<usize> {
        let weak = self.settle(rules);
        for &i in &weak {
            self.pieces[i] = None;
        }
        weak
    }

    /// Check a placement without building it.
    pub fn check(&self, rules: &BuildRules, at: Placement, who: u64, ground: &dyn Fn(Vec3) -> f32) -> Result<(), BuildError> {
        if !self.authorized(who) {
            return Err(BuildError::NoPrivilege);
        }
        if self.index().contains_key(&at.slot()) {
            return Err(BuildError::Occupied);
        }
        if at.kind == PieceKind::Foundation {
            if at.cell.y != 0 {
                return Err(BuildError::NotOnGround);
            }
            let top = self.origin.y;
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                let p = self.to_world(Vec3::new((at.cell.x as f32 + u) * rules.cell, 0.0, (at.cell.z as f32 + v) * rules.cell));
                let g = ground(p);
                if g < top - rules.foundation_depth || g > top + 0.25 {
                    return Err(BuildError::NotOnGround);
                }
            }
            return Ok(());
        }
        let mut trial = self.clone();
        let id = trial.insert(rules, at, 0);
        trial.settle(rules);
        if trial.get(id).map_or(0.0, |p| p.stability) < rules.min_stability {
            return Err(BuildError::NoSupport);
        }
        Ok(())
    }

    fn insert(&mut self, rules: &BuildRules, at: Placement, tier: u8) -> usize {
        let piece = Piece { kind: at.kind, cell: at.cell, edge: at.edge, tier, hp: rules.max_hp(at.kind, tier), stability: 0.0, door: None };
        if let Some(i) = self.pieces.iter().position(|p| p.is_none()) {
            self.pieces[i] = Some(piece);
            i
        } else {
            self.pieces.push(Some(piece));
            self.pieces.len() - 1
        }
    }

    /// Build a piece, paying from `store`. Returns its id.
    pub fn place(&mut self, rules: &BuildRules, at: Placement, tier: u8, who: u64, ground: &dyn Fn(Vec3) -> f32, store: &mut impl Store) -> Result<usize, BuildError> {
        if tier as usize >= rules.tiers.len() {
            return Err(BuildError::BadTier);
        }
        self.check(rules, at, who, ground)?;
        if !pay(store, &rules.cost(at.kind, tier)) {
            return Err(BuildError::CantAfford);
        }
        let id = self.insert(rules, at, tier);
        self.settle(rules);
        Ok(id)
    }

    /// Upgrade a piece to a higher tier (restoring it to full hp).
    pub fn upgrade(&mut self, rules: &BuildRules, id: usize, tier: u8, who: u64, store: &mut impl Store) -> Result<(), BuildError> {
        if !self.authorized(who) {
            return Err(BuildError::NoPrivilege);
        }
        let Some(p) = self.get(id) else { return Err(BuildError::NoSuchPiece) };
        if tier as usize >= rules.tiers.len() || tier <= p.tier {
            return Err(BuildError::BadTier);
        }
        if !pay(store, &rules.cost(p.kind, tier)) {
            return Err(BuildError::CantAfford);
        }
        let kind = p.kind;
        let p = self.pieces[id].as_mut().unwrap();
        p.tier = tier;
        p.hp = rules.max_hp(kind, tier);
        Ok(())
    }

    /// Remove a piece (demolish) and anything that loses support. Returns
    /// every removed id, the piece itself first.
    pub fn remove(&mut self, rules: &BuildRules, id: usize) -> Vec<usize> {
        if self.get(id).is_none() {
            return Vec::new();
        }
        self.pieces[id] = None;
        let mut out = vec![id];
        out.extend(self.collapse(rules));
        out
    }

    /// Damage a piece; returns removed ids if it broke.
    pub fn damage(&mut self, rules: &BuildRules, id: usize, amount: f32) -> Vec<usize> {
        let Some(p) = self.pieces.get_mut(id).and_then(|p| p.as_mut()) else { return Vec::new() };
        p.hp -= amount;
        if p.hp > 0.0 {
            return Vec::new();
        }
        self.remove(rules, id)
    }

    pub fn repair(&mut self, rules: &BuildRules, id: usize, amount: f32) {
        if let Some(p) = self.pieces.get_mut(id).and_then(|p| p.as_mut()) {
            p.hp = (p.hp + amount).min(rules.max_hp(p.kind, p.tier));
        }
    }

    /// Daily upkeep cost of the whole base.
    pub fn upkeep(&self, rules: &BuildRules) -> Vec<(ItemKind, u32)> {
        let mut total: HashMap<ItemKind, f32> = HashMap::new();
        for (_, p) in self.iter() {
            for (k, n) in rules.cost(p.kind, p.tier) {
                *total.entry(k).or_default() += n as f32 * rules.upkeep;
            }
        }
        let mut v: Vec<_> = total.into_iter().map(|(k, n)| (k, n.ceil() as u32)).collect();
        v.sort();
        v
    }

    /// Unpaid upkeep: every piece loses its tier's decay per hour. Returns
    /// removed ids.
    pub fn decay(&mut self, rules: &BuildRules, hours: f32) -> Vec<usize> {
        let mut broken = Vec::new();
        for (i, p) in self.pieces.iter_mut().enumerate() {
            if let Some(p) = p {
                p.hp -= rules.tiers.get(p.tier as usize).map_or(0.0, |t| t.decay) * hours;
                if p.hp <= 0.0 {
                    broken.push(i);
                }
            }
        }
        let mut out = Vec::new();
        for i in broken {
            out.extend(self.remove(rules, i));
        }
        out
    }

    /// Hang a door in a doorway (closed).
    pub fn hang_door(&mut self, id: usize) -> bool {
        match self.pieces.get_mut(id).and_then(|p| p.as_mut()) {
            Some(p) if p.kind == PieceKind::Doorway && p.door.is_none() => {
                p.door = Some(false);
                true
            }
            _ => false,
        }
    }

    /// Open or close a door; only authorized players can.
    pub fn toggle_door(&mut self, id: usize, who: u64) -> Option<bool> {
        if !self.authorized(who) {
            return None;
        }
        let p = self.pieces.get_mut(id).and_then(|p| p.as_mut())?;
        let open = p.door.as_mut()?;
        *open = !*open;
        Some(*open)
    }

    /// Local-space box (center, half extents) of a piece; stairs rise
    /// toward local +z.
    fn local_box(&self, rules: &BuildRules, p: &Piece) -> (Vec3, Vec3) {
        let (c, h, t) = (rules.cell, rules.height, rules.thickness);
        let base = Vec3::new(p.cell.x as f32 * c, p.cell.y as f32 * h, p.cell.z as f32 * c);
        match p.kind {
            PieceKind::Foundation => (base + Vec3::new(c * 0.5, -rules.foundation_depth * 0.5, c * 0.5), Vec3::new(c * 0.5, rules.foundation_depth * 0.5, c * 0.5)),
            PieceKind::Floor | PieceKind::Roof => (base + Vec3::new(c * 0.5, -t * 0.5, c * 0.5), Vec3::new(c * 0.5, t * 0.5, c * 0.5)),
            PieceKind::Stairs => (base + Vec3::new(c * 0.5, h * 0.5, c * 0.5), Vec3::new(c * 0.5, h * 0.5, c * 0.5)),
            _ => match p.edge.unwrap_or(Edge::North) {
                Edge::North => (base + Vec3::new(c * 0.5, h * 0.5, c), Vec3::new(c * 0.5, h * 0.5, t * 0.5)),
                Edge::East => (base + Vec3::new(c, h * 0.5, c * 0.5), Vec3::new(t * 0.5, h * 0.5, c * 0.5)),
            },
        }
    }

    pub fn piece_center(&self, rules: &BuildRules, p: &Piece) -> Vec3 {
        self.to_world(self.local_box(rules, p).0)
    }

    /// World transform for drawing a piece as a box: (center, rotation,
    /// half extents). Edge pieces are given in their own frame (x along the
    /// wall, z through it); draw doorway and window openings yourself or use
    /// [`Base::brushes`].
    pub fn piece_transform(&self, rules: &BuildRules, p: &Piece) -> (Vec3, Quat, Vec3) {
        let (c, half) = self.local_box(rules, p);
        if p.edge == Some(Edge::East) {
            (self.to_world(c), self.rot() * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::new(half.z, half.y, half.x))
        } else {
            (self.to_world(c), self.rot(), half)
        }
    }

    /// Collision brushes for every piece, each with its piece id. Doorways
    /// and windows leave their openings clear (a closed door fills its
    /// doorway); stairs are ramps.
    pub fn brushes(&self, rules: &BuildRules) -> Vec<(usize, Brush)> {
        let mut out = Vec::new();
        for (i, p) in self.iter() {
            let (center, rot, half) = self.piece_transform(rules, p);
            let mut push = |lo: Vec3, hi: Vec3| {
                // lo/hi in the piece's frame, relative to its center.
                if let Some(b) = oriented_box(center + rot * ((lo + hi) * 0.5), (hi - lo) * 0.5, rot) {
                    out.push((i, b));
                }
            };
            let (w, h, t) = (half.x, half.y, half.z);
            match p.kind {
                PieceKind::Doorway => {
                    let (dw, dh) = (0.55f32.min(w * 0.8), (2.2 - h).min(h * 0.6));
                    push(Vec3::new(-w, -h, -t), Vec3::new(-dw, h, t));
                    push(Vec3::new(dw, -h, -t), Vec3::new(w, h, t));
                    push(Vec3::new(-dw, dh, -t), Vec3::new(dw, h, t));
                    if p.door == Some(false) {
                        push(Vec3::new(-dw, -h, -t * 0.4), Vec3::new(dw, dh, t * 0.4));
                    }
                }
                PieceKind::Window => {
                    let (ww, y0, y1) = (0.6f32.min(w * 0.8), -h + 1.0, -h + 2.0);
                    push(Vec3::new(-w, -h, -t), Vec3::new(-ww, h, t));
                    push(Vec3::new(ww, -h, -t), Vec3::new(w, h, t));
                    push(Vec3::new(-ww, -h, -t), Vec3::new(ww, y0, t));
                    push(Vec3::new(-ww, y1, -t), Vec3::new(ww, h, t));
                }
                PieceKind::Stairs => {
                    if let Some(b) = oriented_ramp(center, half, rot) {
                        out.push((i, b));
                    }
                }
                _ => push(-half, half),
            }
        }
        out
    }
}

/// A box brush with any rotation.
pub fn oriented_box(center: Vec3, half: Vec3, rot: Quat) -> Option<Brush> {
    let mut planes = Vec::new();
    for (axis, h) in [(Vec3::X, half.x), (Vec3::Y, half.y), (Vec3::Z, half.z)] {
        let n = rot * axis;
        planes.push(Plane::new(n, n.dot(center) + h));
        planes.push(Plane::new(-n, -n.dot(center) + h));
    }
    Brush::from_planes(planes)
}

/// A wedge brush in a rotated box, rising from the bottom at local -z to the
/// top at local +z.
pub fn oriented_ramp(center: Vec3, half: Vec3, rot: Quat) -> Option<Brush> {
    let mut planes = Vec::new();
    for n in [rot * Vec3::X, rot * -Vec3::X, rot * -Vec3::Y, rot * Vec3::Z] {
        let h = if n.dot(rot * Vec3::X).abs() > 0.5 { half.x } else if n.dot(rot * Vec3::Y).abs() > 0.5 { half.y } else { half.z };
        planes.push(Plane::new(n, n.dot(center) + h));
    }
    let slope = (rot * Vec3::new(0.0, half.z, -half.y)).normalize();
    planes.push(Plane::new(slope, slope.dot(center)));
    Brush::from_planes(planes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::CollisionWorld;
    use crate::inventory::{Grid, ItemDef, ItemDefs};

    fn flat(_: Vec3) -> f32 {
        -0.5
    }

    fn rules(wood: ItemKind) -> BuildRules {
        BuildRules { tiers: vec![Tier { name: "wood".into(), hp: 250.0, cost: vec![(wood, 10)], decay: 25.0 }, Tier { name: "stone".into(), hp: 500.0, cost: vec![(wood, 30)], decay: 10.0 }], ..Default::default() }
    }

    fn setup() -> (BuildRules, Grid, Base) {
        let mut d = ItemDefs::new();
        let wood = d.add(ItemDef::new("wood", 1, 1).stack(1000));
        let mut g = Grid::new(4, 4);
        g.insert(&d, d.make(wood, 1000)).unwrap();
        (rules(wood), g, Base::new(1, Vec3::ZERO, 0.0))
    }

    fn at(kind: PieceKind, x: i32, y: i32, z: i32, edge: Option<Edge>) -> Placement {
        Placement { kind, cell: IVec3::new(x, y, z), edge }
    }

    #[test]
    fn build_a_hut_and_knock_it_down() {
        let (r, mut store, mut b) = setup();
        use Edge::*;
        use PieceKind::*;
        // Floating foundations and unsupported walls are refused.
        assert_eq!(b.place(&r, at(Foundation, 0, 0, 0, None), 0, 1, &|_| -3.0, &mut store), Err(BuildError::NotOnGround));
        assert_eq!(b.place(&r, at(Wall, 0, 0, 0, Some(North)), 0, 1, &flat, &mut store), Err(BuildError::NoSupport));
        let f0 = b.place(&r, at(Foundation, 0, 0, 0, None), 0, 1, &flat, &mut store).unwrap();
        b.place(&r, at(Foundation, 1, 0, 0, None), 0, 1, &flat, &mut store).unwrap();
        assert_eq!(b.place(&r, at(Foundation, 1, 0, 0, None), 0, 1, &flat, &mut store), Err(BuildError::Occupied));
        assert_eq!(b.place(&r, at(Wall, 0, 0, 0, None), 0, 2, &flat, &mut store), Err(BuildError::NoPrivilege));
        let w = b.place(&r, at(Wall, 0, 0, 0, Some(North)), 0, 1, &flat, &mut store).unwrap();
        let door = b.place(&r, at(Doorway, 1, 0, -1, Some(North)), 0, 1, &flat, &mut store).unwrap();
        b.place(&r, at(Window, 1, 0, 0, Some(East)), 0, 1, &flat, &mut store).unwrap();
        // A floor on the wall, a floor hanging off it, and not a second overhang.
        let fl = b.place(&r, at(Floor, 0, 1, 0, None), 0, 1, &flat, &mut store).unwrap();
        assert!((b.get(fl).unwrap().stability - 1.0).abs() < 1e-4);
        let hang = b.place(&r, at(Floor, -1, 1, 0, None), 0, 1, &flat, &mut store).unwrap();
        assert!((b.get(hang).unwrap().stability - 0.5).abs() < 1e-4);
        // A floor with nothing under or beside it isn't held.
        assert_eq!(b.place(&r, at(Floor, 0, 1, 3, None), 0, 1, &flat, &mut store), Err(BuildError::NoSupport));
        let upper = b.place(&r, at(Wall, -1, 1, 0, Some(North)), 0, 1, &flat, &mut store).unwrap();
        let wood = r.tiers[0].cost[0].0;
        assert!(store.count(wood) < 1000);

        // Doors.
        assert!(b.hang_door(door) && !b.hang_door(w));
        assert_eq!(b.toggle_door(door, 2), None);
        assert_eq!(b.toggle_door(door, 1), Some(true));

        // Knocking out the supporting wall drops the floors and the wall on
        // them, but not the foundation.
        let gone = b.remove(&r, w);
        assert!(gone.contains(&fl) && gone.contains(&hang) && gone.contains(&upper));
        assert!(b.get(f0).is_some());

        // Upgrade, damage, decay.
        let w2 = b.place(&r, at(Wall, 1, 0, 0, Some(North)), 0, 1, &flat, &mut store).unwrap();
        assert!(b.upgrade(&r, w2, 1, 1, &mut store).is_ok());
        assert_eq!(b.get(w2).unwrap().hp, 500.0);
        assert!(b.damage(&r, w2, 200.0).is_empty());
        assert_eq!(b.damage(&r, w2, 400.0), vec![w2]);
        assert!(!b.upkeep(&r).is_empty());
        assert!(!b.decay(&r, 100.0).is_empty());
        assert_eq!(b.iter().count(), 0);
    }

    #[test]
    fn snapping_and_collision() {
        let (r, mut store, _) = setup();
        let mut b = Base::new(1, Vec3::new(10.0, 0.0, 10.0), std::f32::consts::FRAC_PI_2);
        let aim = b.to_world(Vec3::new(1.4, 0.1, 0.2));
        let p = b.snap(&r, PieceKind::Wall, aim);
        assert_eq!((p.cell, p.edge), (IVec3::new(0, 0, -1), Some(Edge::North)));
        let p = b.snap(&r, PieceKind::Wall, b.to_world(Vec3::new(2.9, 0.0, 1.5)));
        assert_eq!((p.cell, p.edge), (IVec3::new(0, 0, 0), Some(Edge::East)));
        b.place(&r, b.snap(&r, PieceKind::Foundation, aim), 0, 1, &flat, &mut store).unwrap();
        let d = b.place(&r, at(PieceKind::Doorway, 0, 0, 0, Some(Edge::North)), 0, 1, &flat, &mut store).unwrap();
        b.place(&r, at(PieceKind::Foundation, 1, 0, 0, None), 0, 1, &flat, &mut store).unwrap();
        b.place(&r, at(PieceKind::Stairs, 1, 0, 0, None), 0, 1, &flat, &mut store).unwrap();
        let brushes = b.brushes(&r);
        let world = CollisionWorld::new(brushes.iter().map(|(_, b)| b.clone()).collect());
        // Walk through the open doorway (local +z across the north edge at x=1.5).
        let door_a = b.to_world(Vec3::new(1.5, 1.0, 2.0));
        let door_b = b.to_world(Vec3::new(1.5, 1.0, 4.0));
        assert!(!world.trace_ray(door_a, door_b).hit());
        let beside = b.to_world(Vec3::new(0.3, 1.0, 2.0));
        assert!(world.trace_ray(beside, b.to_world(Vec3::new(0.3, 1.0, 4.0))).hit());
        b.hang_door(d);
        let world = CollisionWorld::new(b.brushes(&r).into_iter().map(|(_, b)| b).collect());
        assert!(world.trace_ray(door_a, door_b).hit());
        // The stair ramp: low at local -z, high at local +z.
        let low = world.trace_ray(b.to_world(Vec3::new(4.5, 5.0, 0.3)), b.to_world(Vec3::new(4.5, -1.0, 0.3)));
        let high = world.trace_ray(b.to_world(Vec3::new(4.5, 5.0, 2.7)), b.to_world(Vec3::new(4.5, -1.0, 2.7)));
        assert!(b.to_local(low.end).y < 0.6 && b.to_local(high.end).y > 2.2, "{} {}", b.to_local(low.end).y, b.to_local(high.end).y);
        assert!(!b.allows(&r, 2, b.to_world(Vec3::ZERO)) && b.allows(&r, 2, Vec3::new(500.0, 0.0, 0.0)));
    }
}
