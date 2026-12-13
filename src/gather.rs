//! Gathering and crafting: resource nodes (trees, ore, scrap piles) that
//! yield items per hit with the right tool and respawn after being used up,
//! and a crafting queue that takes ingredients from any
//! [`crate::inventory::Store`] and produces items over time.

use crate::inventory::{can_afford, pay, ItemKind, Store, Tags};
use crate::rng::Rng;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceNode {
    /// The game's node type (for its model and hit sounds).
    pub tag: u32,
    pub position: Vec3,
    pub yields: ItemKind,
    pub amount: u32,
    pub max: u32,
    /// Units per hit at power 1.
    pub per_hit: u32,
    /// Tool tags that can work it (0 = bare hands work).
    pub tool: Tags,
    /// A rarer extra item and its chance per hit.
    pub bonus: Option<(ItemKind, f32)>,
    /// Seconds until a used-up node comes back.
    pub respawn: f32,
    pub timer: f32,
}

impl ResourceNode {
    pub fn new(tag: u32, position: Vec3, yields: ItemKind, amount: u32, per_hit: u32) -> Self {
        Self { tag, position, yields, amount, max: amount, per_hit, tool: 0, bonus: None, respawn: 600.0, timer: 0.0 }
    }
    pub fn tool(mut self, tags: Tags) -> Self {
        self.tool = tags;
        self
    }
    pub fn bonus(mut self, kind: ItemKind, chance: f32) -> Self {
        self.bonus = Some((kind, chance));
        self
    }
    pub fn respawn(mut self, seconds: f32) -> Self {
        self.respawn = seconds;
        self
    }

    pub fn depleted(&self) -> bool {
        self.amount == 0
    }

    /// Hit with a tool (its tags and power, e.g. 1 for a stone hatchet, 2
    /// for a steel axe). Returns what was gathered, or `None` with the wrong
    /// tool or when used up.
    pub fn hit(&mut self, tool_tags: Tags, power: f32, rng: &mut Rng) -> Option<Vec<(ItemKind, u32)>> {
        if self.depleted() || (self.tool != 0 && self.tool & tool_tags == 0) {
            return None;
        }
        let want = (self.per_hit as f32 * power.max(0.0)).round().max(1.0) as u32;
        let n = want.min(self.amount);
        self.amount -= n;
        if self.amount == 0 {
            self.timer = self.respawn;
        }
        let mut out = vec![(self.yields, n)];
        if let Some((k, p)) = self.bonus {
            if rng.chance(p) {
                out.push((k, 1));
            }
        }
        Some(out)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceField {
    pub nodes: Vec<ResourceNode>,
}

impl ResourceField {
    pub fn add(&mut self, n: ResourceNode) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    /// Count down used-up nodes; returns the ones that came back.
    pub fn update(&mut self, dt: f32) -> Vec<usize> {
        let mut back = Vec::new();
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if n.depleted() {
                n.timer -= dt;
                if n.timer <= 0.0 {
                    n.amount = n.max;
                    back.push(i);
                }
            }
        }
        back
    }

    /// The nearest node with something left, within `radius`.
    pub fn nearest(&self, p: Vec3, radius: f32) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.depleted())
            .map(|(i, n)| (i, n.position.distance(p)))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    pub inputs: Vec<(ItemKind, u32)>,
    pub output: (ItemKind, u32),
    /// Seconds to craft.
    pub time: f32,
    /// Station needed (a tag the game gives workbenches; 0 = anywhere).
    pub station: Tags,
}

impl Recipe {
    pub fn new(name: impl Into<String>, inputs: Vec<(ItemKind, u32)>, output: (ItemKind, u32), time: f32) -> Self {
        Self { name: name.into(), inputs, output, time, station: 0 }
    }
    pub fn at(mut self, station: Tags) -> Self {
        self.station = station;
        self
    }

    /// What breaking the output down gives back (`fraction` of each input,
    /// rounded down).
    pub fn salvage(&self, fraction: f32) -> Vec<(ItemKind, u32)> {
        self.inputs.iter().map(|(k, n)| (*k, (*n as f32 * fraction) as u32)).filter(|(_, n)| *n > 0).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CraftError {
    NoRecipe,
    NeedStation,
    MissingItems,
    QueueFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub recipe: usize,
    pub left: f32,
}

/// A crafting queue: ingredients are taken when a job is queued and
/// refunded if it's cancelled; the front job progresses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Crafter {
    pub queue: VecDeque<Job>,
    pub max_queue: usize,
}

impl Crafter {
    pub fn new(max_queue: usize) -> Self {
        Self { queue: VecDeque::new(), max_queue }
    }

    pub fn can_craft(recipes: &[Recipe], recipe: usize, store: &impl Store, stations: Tags) -> Result<(), CraftError> {
        let r = recipes.get(recipe).ok_or(CraftError::NoRecipe)?;
        if r.station != 0 && r.station & stations == 0 {
            return Err(CraftError::NeedStation);
        }
        if !can_afford(store, &r.inputs) {
            return Err(CraftError::MissingItems);
        }
        Ok(())
    }

    /// Queue a recipe, taking its ingredients from `store`. `stations` are
    /// the station tags in reach.
    pub fn start(&mut self, recipes: &[Recipe], recipe: usize, store: &mut impl Store, stations: Tags) -> Result<(), CraftError> {
        if self.queue.len() >= self.max_queue.max(1) {
            return Err(CraftError::QueueFull);
        }
        Self::can_craft(recipes, recipe, store, stations)?;
        pay(store, &recipes[recipe].inputs);
        self.queue.push_back(Job { recipe, left: recipes[recipe].time });
        Ok(())
    }

    /// Cancel a queued job; returns its ingredients to give back.
    pub fn cancel(&mut self, recipes: &[Recipe], index: usize) -> Vec<(ItemKind, u32)> {
        self.queue.remove(index).map_or(Vec::new(), |j| recipes[j.recipe].inputs.clone())
    }

    /// Advance; returns finished outputs.
    pub fn update(&mut self, recipes: &[Recipe], mut dt: f32) -> Vec<(ItemKind, u32)> {
        let mut done = Vec::new();
        while let Some(job) = self.queue.front_mut() {
            job.left -= dt;
            if job.left > 0.0 {
                break;
            }
            dt = -job.left;
            done.push(recipes[job.recipe].output);
            self.queue.pop_front();
        }
        done
    }

    /// 0-1 progress of the front job.
    pub fn progress(&self, recipes: &[Recipe]) -> Option<f32> {
        self.queue.front().map(|j| 1.0 - j.left / recipes[j.recipe].time.max(1e-3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{Grid, ItemDef, ItemDefs};

    const AXE: Tags = 1;
    const BENCH: Tags = 1;

    #[test]
    fn gather_with_tools_and_respawn() {
        let mut d = ItemDefs::new();
        let wood = d.add(ItemDef::new("wood", 1, 1).stack(1000));
        let sap = d.add(ItemDef::new("sap", 1, 1).stack(10));
        let mut f = ResourceField::default();
        f.add(ResourceNode::new(0, Vec3::new(5.0, 0.0, 0.0), wood, 100, 10).tool(AXE).bonus(sap, 1.0).respawn(60.0));
        let mut rng = Rng::new(1);
        assert_eq!(f.nearest(Vec3::ZERO, 10.0), Some(0));
        assert!(f.nodes[0].hit(0, 1.0, &mut rng).is_none(), "needs an axe");
        let got = f.nodes[0].hit(AXE, 2.0, &mut rng).unwrap();
        assert_eq!(got, vec![(wood, 20), (sap, 1)]);
        let mut total = 20;
        while let Some(g) = f.nodes[0].hit(AXE, 3.0, &mut rng) {
            total += g[0].1;
        }
        assert_eq!(total, 100);
        assert_eq!(f.nearest(Vec3::ZERO, 10.0), None);
        assert!(f.update(30.0).is_empty());
        assert_eq!(f.update(31.0), vec![0]);
        assert_eq!(f.nodes[0].amount, 100);
    }

    #[test]
    fn crafting_queue() {
        let mut d = ItemDefs::new();
        let scrap = d.add(ItemDef::new("scrap", 1, 1).stack(500));
        let pipe = d.add(ItemDef::new("pipe", 1, 2).stack(5));
        let recipes = vec![Recipe::new("pipe", vec![(scrap, 30)], (pipe, 1), 5.0), Recipe::new("bench pipe", vec![(scrap, 10)], (pipe, 2), 2.0).at(BENCH)];
        let mut g = Grid::new(4, 4);
        g.insert(&d, d.make(scrap, 70)).unwrap();
        let mut c = Crafter::new(3);
        assert_eq!(c.start(&recipes, 1, &mut g, 0), Err(CraftError::NeedStation));
        c.start(&recipes, 0, &mut g, 0).unwrap();
        c.start(&recipes, 1, &mut g, BENCH).unwrap();
        assert_eq!(g.count(scrap), 30);
        assert_eq!(c.start(&recipes, 0, &mut g, 0), Ok(()));
        assert_eq!(c.start(&recipes, 1, &mut g, BENCH), Err(CraftError::QueueFull));
        assert_eq!(c.cancel(&recipes, 2), vec![(scrap, 30)]);
        assert!(c.update(&recipes, 4.0).is_empty());
        assert!((c.progress(&recipes).unwrap() - 0.8).abs() < 1e-5);
        // One long tick finishes both: time carries over between jobs.
        assert_eq!(c.update(&recipes, 3.0), vec![(pipe, 1), (pipe, 2)]);
        assert_eq!(recipes[0].salvage(0.5), vec![(scrap, 15)]);
    }
}
