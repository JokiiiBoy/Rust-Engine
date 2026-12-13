//! Weighted loot tables: containers, bodies and anomaly artifact spawns roll
//! a table to fill themselves. Entries can point at other tables (a "medical"
//! table inside a "military crate" table), and rolls are seeded, so a server
//! and a replay get the same loot.

use crate::inventory::{Grid, Item, ItemDefs, ItemKind};
use crate::rng::Rng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Drop {
    /// An item with a count range (inclusive) and a durability range as a
    /// fraction of the maximum.
    Item { kind: ItemKind, count: (u32, u32), durability: (f32, f32) },
    /// Roll another table (by index in [`LootTables`]).
    Table(usize),
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LootEntry {
    pub weight: f32,
    pub drop: Drop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LootTable {
    pub name: String,
    /// How many times to roll (inclusive range).
    pub rolls: (u32, u32),
    pub entries: Vec<LootEntry>,
}

impl LootTable {
    pub fn new(name: impl Into<String>, min_rolls: u32, max_rolls: u32) -> Self {
        Self { name: name.into(), rolls: (min_rolls, max_rolls.max(min_rolls)), entries: Vec::new() }
    }
    pub fn item(mut self, weight: f32, kind: ItemKind, min: u32, max: u32) -> Self {
        self.entries.push(LootEntry { weight, drop: Drop::Item { kind, count: (min, max.max(min)), durability: (1.0, 1.0) } });
        self
    }
    /// An item that spawns worn, with durability between `lo` and `hi` of max.
    pub fn worn(mut self, weight: f32, kind: ItemKind, lo: f32, hi: f32) -> Self {
        self.entries.push(LootEntry { weight, drop: Drop::Item { kind, count: (1, 1), durability: (lo, hi.max(lo)) } });
        self
    }
    pub fn table(mut self, weight: f32, table: usize) -> Self {
        self.entries.push(LootEntry { weight, drop: Drop::Table(table) });
        self
    }
    pub fn nothing(mut self, weight: f32) -> Self {
        self.entries.push(LootEntry { weight, drop: Drop::Nothing });
        self
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LootTables {
    pub tables: Vec<LootTable>,
}

impl LootTables {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, table: LootTable) -> usize {
        self.tables.push(table);
        self.tables.len() - 1
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.tables.iter().position(|t| t.name == name)
    }

    /// Roll a table into a list of items (stacks split to their max size).
    pub fn roll(&self, defs: &ItemDefs, table: usize, rng: &mut Rng) -> Vec<Item> {
        let mut out = Vec::new();
        self.roll_into(defs, table, rng, &mut out, 0);
        out
    }

    fn roll_into(&self, defs: &ItemDefs, table: usize, rng: &mut Rng, out: &mut Vec<Item>, depth: u32) {
        let Some(t) = self.tables.get(table) else { return };
        if depth > 8 {
            return;
        }
        let weights: Vec<f32> = t.entries.iter().map(|e| e.weight).collect();
        for _ in 0..rng.range_u32(t.rolls.0, t.rolls.1) {
            let Some(i) = rng.weighted(&weights) else { return };
            match &t.entries[i].drop {
                Drop::Item { kind, count, durability } => {
                    let def = defs.get(*kind);
                    let mut n = rng.range_u32(count.0, count.1);
                    let wear = rng.range(durability.0, durability.1.max(durability.0 + 1e-6)).min(1.0);
                    while n > 0 {
                        let mut item = defs.make(*kind, n);
                        item.durability = def.max_durability * wear;
                        n -= item.count;
                        out.push(item);
                    }
                }
                Drop::Table(sub) => self.roll_into(defs, *sub, rng, out, depth + 1),
                Drop::Nothing => {}
            }
        }
    }

    /// Roll a table straight into a container grid; returns what didn't fit.
    pub fn fill(&self, defs: &ItemDefs, table: usize, rng: &mut Rng, grid: &mut Grid) -> Vec<Item> {
        let mut items = self.roll(defs, table, rng);
        // Big items first, so small ones fill the gaps.
        items.sort_by_key(|i| {
            let (w, h) = defs.get(i.kind).size;
            std::cmp::Reverse(w as u32 * h as u32)
        });
        items.into_iter().filter_map(|i| grid.insert(defs, i).err()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemDef;

    #[test]
    fn nested_tables_and_fill() {
        let mut d = ItemDefs::new();
        let bandage = d.add(ItemDef::new("bandage", 1, 1).stack(5));
        let rifle = d.add(ItemDef::new("rifle", 4, 2).durability(100.0));
        let mut t = LootTables::new();
        let med = t.add(LootTable::new("med", 1, 1).item(1.0, bandage, 2, 4));
        let crate_ = t.add(LootTable::new("crate", 3, 3).table(1.0, med).worn(1.0, rifle, 0.3, 0.6));
        let mut rng = Rng::new(42);
        let mut g = Grid::new(6, 6);
        let mut total = 0;
        for _ in 0..20 {
            g.items.clear();
            let rest = t.fill(&d, crate_, &mut rng, &mut g);
            assert!(rest.is_empty() || g.items.len() > 2);
            for p in &g.items {
                if p.item.kind == rifle {
                    assert!((30.0..=60.0).contains(&p.item.durability));
                } else {
                    assert!(p.item.count <= 5);
                }
            }
            total += g.count(bandage);
        }
        assert!(total > 0);
        // Same seed, same loot.
        assert_eq!(t.roll(&d, crate_, &mut Rng::new(5)), t.roll(&d, crate_, &mut Rng::new(5)));
    }
}
