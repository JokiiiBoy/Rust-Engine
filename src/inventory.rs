//! Grid inventories: items take up `w x h` cells and can be rotated, stack up
//! to a limit, wear down, and can be containers with a grid of their own
//! (backpacks, rigs, cases). A [`Loadout`] holds equipment slots, and on
//! death everything not in a `keep_on_death` slot (a secure container) is
//! stripped for the body to drop.
//!
//! Item kinds are registered once in [`ItemDefs`]; inventories store only
//! the kind index, count, durability and contents, and are serde types, so
//! a stash saves to disk and a server can send containers to clients.

use serde::{Deserialize, Serialize};

pub type ItemKind = u32;
/// Bit flags a game assigns to item kinds (ammo, medical, armor, food...),
/// used by slots and containers to restrict what goes in them.
pub type Tags = u32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDef {
    pub name: String,
    /// Width and height in cells.
    pub size: (u8, u8),
    pub max_stack: u32,
    /// Kilograms per unit.
    pub weight: f32,
    /// Trade value per unit.
    pub value: u32,
    pub tags: Tags,
    /// 0 = the item doesn't wear.
    pub max_durability: f32,
    /// Grid size inside, for containers.
    pub container: Option<(u8, u8)>,
    /// Tags a container accepts (0 = anything).
    pub accepts: Tags,
}

impl ItemDef {
    pub fn new(name: impl Into<String>, w: u8, h: u8) -> Self {
        Self { name: name.into(), size: (w.max(1), h.max(1)), max_stack: 1, weight: 0.0, value: 0, tags: 0, max_durability: 0.0, container: None, accepts: 0 }
    }
    pub fn stack(mut self, n: u32) -> Self {
        self.max_stack = n.max(1);
        self
    }
    pub fn weight(mut self, kg: f32) -> Self {
        self.weight = kg;
        self
    }
    pub fn value(mut self, v: u32) -> Self {
        self.value = v;
        self
    }
    pub fn tags(mut self, t: Tags) -> Self {
        self.tags = t;
        self
    }
    pub fn durability(mut self, d: f32) -> Self {
        self.max_durability = d;
        self
    }
    pub fn container(mut self, w: u8, h: u8) -> Self {
        self.container = Some((w, h));
        self
    }
    pub fn accepts(mut self, t: Tags) -> Self {
        self.accepts = t;
        self
    }
}

/// The registry of item kinds.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemDefs {
    pub defs: Vec<ItemDef>,
}

impl ItemDefs {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, def: ItemDef) -> ItemKind {
        self.defs.push(def);
        (self.defs.len() - 1) as ItemKind
    }
    pub fn get(&self, kind: ItemKind) -> &ItemDef {
        &self.defs[kind as usize]
    }
    pub fn find(&self, name: &str) -> Option<ItemKind> {
        self.defs.iter().position(|d| d.name == name).map(|i| i as ItemKind)
    }
    /// A new item at full durability, with an empty grid if it's a container.
    /// `count` is clamped to the stack size.
    pub fn make(&self, kind: ItemKind, count: u32) -> Item {
        let d = self.get(kind);
        Item {
            kind,
            count: count.clamp(1, d.max_stack),
            durability: d.max_durability,
            contents: d.container.map(|(w, h)| Grid::new(w, h).accepting(d.accepts)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: ItemKind,
    pub count: u32,
    pub durability: f32,
    pub contents: Option<Grid>,
}

impl Item {
    /// Total weight including everything inside.
    pub fn weight(&self, defs: &ItemDefs) -> f32 {
        defs.get(self.kind).weight * self.count as f32 + self.contents.as_ref().map_or(0.0, |g| g.weight(defs))
    }
    /// Total value including everything inside; worn items lose value.
    pub fn value(&self, defs: &ItemDefs) -> u32 {
        let d = defs.get(self.kind);
        let wear = if d.max_durability > 0.0 { (self.durability / d.max_durability).clamp(0.0, 1.0) * 0.8 + 0.2 } else { 1.0 };
        (d.value as f32 * self.count as f32 * wear) as u32 + self.contents.as_ref().map_or(0, |g| g.value(defs))
    }
    fn stacks_with(&self, other: &Item) -> bool {
        self.kind == other.kind && self.contents.is_none() && other.contents.is_none() && self.durability == other.durability
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub x: u8,
    pub y: u8,
    pub rotated: bool,
    pub item: Item,
}

/// A grid of cells holding items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub w: u8,
    pub h: u8,
    /// Tags accepted (0 = anything).
    pub accepts: Tags,
    pub items: Vec<Placed>,
}

/// The cells an item covers, rotated or not.
pub fn footprint(defs: &ItemDefs, kind: ItemKind, rotated: bool) -> (u8, u8) {
    let (w, h) = defs.get(kind).size;
    if rotated {
        (h, w)
    } else {
        (w, h)
    }
}

impl Grid {
    pub fn new(w: u8, h: u8) -> Self {
        Self { w, h, accepts: 0, items: Vec::new() }
    }
    pub fn accepting(mut self, tags: Tags) -> Self {
        self.accepts = tags;
        self
    }

    pub fn allows(&self, defs: &ItemDefs, kind: ItemKind) -> bool {
        self.accepts == 0 || defs.get(kind).tags & self.accepts != 0
    }

    /// Whether a `size` rectangle at (x, y) is inside and free, ignoring the
    /// item at index `ignore` (for moving an item within the grid).
    pub fn fits(&self, defs: &ItemDefs, size: (u8, u8), x: u8, y: u8, ignore: Option<usize>) -> bool {
        if x as u32 + size.0 as u32 > self.w as u32 || y as u32 + size.1 as u32 > self.h as u32 {
            return false;
        }
        self.items.iter().enumerate().all(|(i, p)| {
            if Some(i) == ignore {
                return true;
            }
            let (pw, ph) = footprint(defs, p.item.kind, p.rotated);
            x >= p.x + pw || p.x >= x + size.0 || y >= p.y + ph || p.y >= y + size.1
        })
    }

    /// Index of the item covering cell (x, y).
    pub fn at(&self, defs: &ItemDefs, x: u8, y: u8) -> Option<usize> {
        self.items.iter().position(|p| {
            let (pw, ph) = footprint(defs, p.item.kind, p.rotated);
            x >= p.x && x < p.x + pw && y >= p.y && y < p.y + ph
        })
    }

    /// Put an item at a cell. Gives it back if it doesn't fit or isn't allowed.
    pub fn place_at(&mut self, defs: &ItemDefs, item: Item, x: u8, y: u8, rotated: bool) -> Result<usize, Item> {
        if !self.allows(defs, item.kind) || !self.fits(defs, footprint(defs, item.kind, rotated), x, y, None) {
            return Err(item);
        }
        self.items.push(Placed { x, y, rotated, item });
        Ok(self.items.len() - 1)
    }

    /// First free spot for an item (scanning rows, trying both rotations).
    pub fn find_spot(&self, defs: &ItemDefs, kind: ItemKind) -> Option<(u8, u8, bool)> {
        let (w, h) = defs.get(kind).size;
        for y in 0..self.h {
            for x in 0..self.w {
                if self.fits(defs, (w, h), x, y, None) {
                    return Some((x, y, false));
                }
                if w != h && self.fits(defs, (h, w), x, y, None) {
                    return Some((x, y, true));
                }
            }
        }
        None
    }

    /// Add an item: top up matching stacks first, then use the first free
    /// spot. Whatever doesn't fit comes back.
    pub fn insert(&mut self, defs: &ItemDefs, mut item: Item) -> Result<(), Item> {
        if !self.allows(defs, item.kind) {
            return Err(item);
        }
        let max = defs.get(item.kind).max_stack;
        for p in self.items.iter_mut() {
            if p.item.stacks_with(&item) && p.item.count < max {
                let n = (max - p.item.count).min(item.count);
                p.item.count += n;
                item.count -= n;
                if item.count == 0 {
                    return Ok(());
                }
            }
        }
        match self.find_spot(defs, item.kind) {
            Some((x, y, r)) => {
                self.items.push(Placed { x, y, rotated: r, item });
                Ok(())
            }
            None => Err(item),
        }
    }

    pub fn take(&mut self, index: usize) -> Item {
        self.items.remove(index).item
    }

    /// Split `n` off a stack (the rest stays in place).
    pub fn split(&mut self, index: usize, n: u32) -> Option<Item> {
        let p = self.items.get_mut(index)?;
        if n == 0 || n >= p.item.count {
            return None;
        }
        p.item.count -= n;
        Some(Item { count: n, ..p.item.clone() })
    }

    /// Move an item within the grid; false if the target is blocked.
    pub fn move_to(&mut self, defs: &ItemDefs, index: usize, x: u8, y: u8, rotated: bool) -> bool {
        let Some(p) = self.items.get(index) else { return false };
        if !self.fits(defs, footprint(defs, p.item.kind, rotated), x, y, Some(index)) {
            return false;
        }
        let p = &mut self.items[index];
        (p.x, p.y, p.rotated) = (x, y, rotated);
        true
    }

    pub fn weight(&self, defs: &ItemDefs) -> f32 {
        self.items.iter().map(|p| p.item.weight(defs)).sum()
    }

    pub fn value(&self, defs: &ItemDefs) -> u32 {
        self.items.iter().map(|p| p.item.value(defs)).sum()
    }

    /// Units of a kind, including inside nested containers.
    pub fn count(&self, kind: ItemKind) -> u32 {
        self.items.iter().map(|p| if p.item.kind == kind { p.item.count } else { 0 } + p.item.contents.as_ref().map_or(0, |g| g.count(kind))).sum()
    }

    /// Remove `n` units of a kind (nested containers included). Nothing is
    /// removed unless all `n` are there.
    pub fn remove(&mut self, kind: ItemKind, n: u32) -> bool {
        if self.count(kind) < n {
            return false;
        }
        self.remove_up_to(kind, n);
        true
    }

    fn remove_up_to(&mut self, kind: ItemKind, mut n: u32) -> u32 {
        let mut i = 0;
        while i < self.items.len() && n > 0 {
            let p = &mut self.items[i];
            if let Some(g) = p.item.contents.as_mut() {
                n = g.remove_up_to(kind, n);
            }
            if p.item.kind == kind && n > 0 {
                let k = p.item.count.min(n);
                p.item.count -= k;
                n -= k;
                if p.item.count == 0 {
                    self.items.remove(i);
                    continue;
                }
            }
            i += 1;
        }
        n
    }

    /// Every item, depth first, including those inside containers.
    pub fn visit(&self, f: &mut impl FnMut(&Item)) {
        for p in &self.items {
            f(&p.item);
            if let Some(g) = &p.item.contents {
                g.visit(f);
            }
        }
    }
}

/// Anything items can be counted in and taken from: a grid, a loadout, a
/// base's storage. Used to pay build, upgrade and crafting costs.
pub trait Store {
    fn count_of(&self, kind: ItemKind) -> u32;
    /// Remove `n` units; all or nothing.
    fn take_units(&mut self, kind: ItemKind, n: u32) -> bool;
}

impl Store for Grid {
    fn count_of(&self, kind: ItemKind) -> u32 {
        self.count(kind)
    }
    fn take_units(&mut self, kind: ItemKind, n: u32) -> bool {
        self.remove(kind, n)
    }
}

impl Store for Loadout {
    fn count_of(&self, kind: ItemKind) -> u32 {
        self.count(kind)
    }
    fn take_units(&mut self, kind: ItemKind, n: u32) -> bool {
        self.remove(kind, n)
    }
}

/// Whether a store holds every (kind, count) in `cost`.
pub fn can_afford(store: &impl Store, cost: &[(ItemKind, u32)]) -> bool {
    // Sum duplicates so [(wood, 5), (wood, 5)] needs 10.
    cost.iter().all(|(k, _)| store.count_of(*k) >= cost.iter().filter(|(k2, _)| k2 == k).map(|(_, n)| n).sum())
}

/// Take a whole cost from a store, or nothing if it can't be paid.
pub fn pay(store: &mut impl Store, cost: &[(ItemKind, u32)]) -> bool {
    if !can_afford(store, cost) {
        return false;
    }
    cost.iter().all(|(k, n)| store.take_units(*k, *n))
}

/// An equipment slot (head, armor, rig, backpack, primary weapon, secure
/// container...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    /// Tags accepted (0 = anything).
    pub accepts: Tags,
    /// Survives death: the secure container.
    pub keep_on_death: bool,
    pub item: Option<Item>,
}

/// A character's equipment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Loadout {
    pub slots: Vec<Slot>,
}

impl Loadout {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_slot(mut self, name: impl Into<String>, accepts: Tags, keep_on_death: bool) -> Self {
        self.slots.push(Slot { name: name.into(), accepts, keep_on_death, item: None });
        self
    }

    pub fn slot(&self, name: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&Item> {
        self.slot(name).and_then(|i| self.slots[i].item.as_ref())
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Item> {
        let i = self.slot(name)?;
        self.slots[i].item.as_mut()
    }

    /// Equip into a slot. Returns what was there, or gives the item back if
    /// the slot doesn't take it.
    pub fn equip(&mut self, defs: &ItemDefs, slot: usize, item: Item) -> Result<Option<Item>, Item> {
        let Some(s) = self.slots.get_mut(slot) else { return Err(item) };
        if s.accepts != 0 && defs.get(item.kind).tags & s.accepts == 0 {
            return Err(item);
        }
        Ok(s.item.replace(item))
    }

    pub fn unequip(&mut self, slot: usize) -> Option<Item> {
        self.slots.get_mut(slot).and_then(|s| s.item.take())
    }

    /// Put an item into the first equipped container (in slot order) that
    /// takes it, e.g. pockets, then rig, then backpack.
    pub fn insert(&mut self, defs: &ItemDefs, mut item: Item) -> Result<(), Item> {
        for s in self.slots.iter_mut().filter(|s| !s.keep_on_death) {
            if let Some(g) = s.item.as_mut().and_then(|i| i.contents.as_mut()) {
                match g.insert(defs, item) {
                    Ok(()) => return Ok(()),
                    Err(rest) => item = rest,
                }
            }
        }
        Err(item)
    }

    pub fn weight(&self, defs: &ItemDefs) -> f32 {
        self.slots.iter().filter_map(|s| s.item.as_ref()).map(|i| i.weight(defs)).sum()
    }

    pub fn value(&self, defs: &ItemDefs) -> u32 {
        self.slots.iter().filter_map(|s| s.item.as_ref()).map(|i| i.value(defs)).sum()
    }

    /// Units of a kind across all slots and containers.
    pub fn count(&self, kind: ItemKind) -> u32 {
        self.slots
            .iter()
            .filter_map(|s| s.item.as_ref())
            .map(|i| if i.kind == kind { i.count } else { 0 } + i.contents.as_ref().map_or(0, |g| g.count(kind)))
            .sum()
    }

    /// Remove `n` units of a kind from containers (all or nothing).
    pub fn remove(&mut self, kind: ItemKind, n: u32) -> bool {
        if self.count(kind) < n {
            return false;
        }
        let mut left = n;
        for s in self.slots.iter_mut() {
            if let Some(g) = s.item.as_mut().and_then(|i| i.contents.as_mut()) {
                let have = g.count(kind).min(left);
                if have > 0 {
                    g.remove(kind, have);
                    left -= have;
                }
            }
        }
        left == 0
    }

    /// Death: take everything not in a `keep_on_death` slot, for the body to
    /// drop. The kept slots stay.
    pub fn strip_on_death(&mut self) -> Vec<Item> {
        self.slots.iter_mut().filter(|s| !s.keep_on_death).filter_map(|s| s.item.take()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMMO: Tags = 1;

    fn defs() -> (ItemDefs, ItemKind, ItemKind, ItemKind, ItemKind) {
        let mut d = ItemDefs::new();
        let rounds = d.add(ItemDef::new("rounds", 1, 1).stack(60).weight(0.01).value(2).tags(AMMO));
        let rifle = d.add(ItemDef::new("rifle", 4, 2).weight(3.5).value(400).durability(100.0));
        let pack = d.add(ItemDef::new("pack", 4, 4).weight(1.0).container(5, 5));
        let pouch = d.add(ItemDef::new("pouch", 1, 2).container(2, 2).accepts(AMMO));
        (d, rounds, rifle, pack, pouch)
    }

    #[test]
    fn stacking_rotation_and_overflow() {
        let (d, rounds, rifle, _, _) = defs();
        let mut g = Grid::new(2, 4);
        // A 4x2 rifle only fits rotated in a 2-wide grid, and fills it.
        g.insert(&d, d.make(rifle, 1)).unwrap();
        assert!(g.items[0].rotated);
        assert!(g.insert(&d, d.make(rounds, 60)).is_err());
        let mut g = Grid::new(3, 1);
        g.insert(&d, d.make(rounds, 50)).unwrap();
        g.insert(&d, d.make(rounds, 50)).unwrap();
        assert_eq!(g.items.len(), 2);
        assert_eq!(g.count(rounds), 100);
        assert!(g.remove(rounds, 70));
        assert_eq!(g.count(rounds), 30);
        assert!(!g.remove(rounds, 31));
        assert_eq!(g.count(rounds), 30);
        assert!(!pay(&mut g, &[(rounds, 20), (rounds, 20)]));
        assert!(pay(&mut g, &[(rounds, 20), (rounds, 5)]));
        assert_eq!(g.count(rounds), 5);
    }

    #[test]
    fn overlap_and_move() {
        let (d, rounds, rifle, _, _) = defs();
        let mut g = Grid::new(6, 6);
        g.place_at(&d, d.make(rifle, 1), 0, 0, false).unwrap();
        assert!(g.place_at(&d, d.make(rounds, 1), 3, 1, false).is_err());
        assert!(g.place_at(&d, d.make(rounds, 1), 4, 1, false).is_ok());
        assert_eq!(g.at(&d, 2, 1), Some(0));
        assert!(!g.move_to(&d, 0, 3, 0, false));
        assert!(g.move_to(&d, 0, 0, 2, true));
        assert_eq!(g.at(&d, 1, 5), Some(0));
    }

    #[test]
    fn containers_filter_and_nest() {
        let (d, rounds, rifle, pack, pouch) = defs();
        let mut p = d.make(pouch, 1);
        assert!(p.contents.as_mut().unwrap().insert(&d, d.make(rifle, 1)).is_err());
        p.contents.as_mut().unwrap().insert(&d, d.make(rounds, 30)).unwrap();
        let mut bag = d.make(pack, 1);
        bag.contents.as_mut().unwrap().insert(&d, p).unwrap();
        assert_eq!(bag.contents.as_ref().unwrap().count(rounds), 30);
        assert!((bag.weight(&d) - 1.3).abs() < 1e-4);
    }

    #[test]
    fn death_keeps_secure_container() {
        let (d, rounds, rifle, pack, pouch) = defs();
        let mut l = Loadout::new().with_slot("primary", 0, false).with_slot("backpack", 0, false).with_slot("secure", 0, true);
        l.equip(&d, 0, d.make(rifle, 1)).unwrap();
        l.equip(&d, 1, d.make(pack, 1)).unwrap();
        l.equip(&d, 2, d.make(pouch, 1)).unwrap();
        l.insert(&d, d.make(rounds, 20)).unwrap();
        l.slots[2].item.as_mut().unwrap().contents.as_mut().unwrap().insert(&d, d.make(rounds, 10)).unwrap();
        assert_eq!(l.count(rounds), 30);
        let dropped = l.strip_on_death();
        assert_eq!(dropped.len(), 2);
        assert_eq!(l.count(rounds), 10);
        assert!(l.get("secure").is_some());
    }
}
