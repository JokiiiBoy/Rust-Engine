//! Grid navigation for AI: a walkability grid over the ground (built from a
//! height function and the brush world), A* paths with corner-cut checks,
//! string-pulled smoothing, and a path follower.
//!
//! Player-built walls can be stamped in at runtime with
//! [`NavGrid::block_box`] / [`NavGrid::rebuild_area`].

use crate::collision::CollisionWorld;
use crate::rng::Rng;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavGrid {
    /// World x/z of cell (0, 0)'s corner.
    pub origin: Vec2,
    pub cell: f32,
    pub w: u32,
    pub h: u32,
    /// 0 = blocked, otherwise a cost multiplier (1 = normal ground; higher
    /// for swamp, thick brush, or near anomalies so AI walks around them).
    pub cost: Vec<u8>,
    /// Ground height per cell.
    pub height: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
struct Node {
    f: f32,
    i: u32,
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then(o.i.cmp(&self.i))
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl NavGrid {
    /// Flat, fully walkable grid.
    pub fn new(origin: Vec2, cell: f32, w: u32, h: u32) -> Self {
        let n = (w * h) as usize;
        Self { origin, cell, w, h, cost: vec![1; n], height: vec![0.0; n] }
    }

    /// Grid over terrain: cells steeper than `max_slope_deg` to any
    /// neighbor are blocked.
    pub fn from_height(origin: Vec2, cell: f32, w: u32, h: u32, height: impl Fn(f32, f32) -> f32, max_slope_deg: f32) -> Self {
        let mut g = Self::new(origin, cell, w, h);
        for y in 0..h {
            for x in 0..w {
                let c = g.center_xz(x, y);
                g.height[(y * w + x) as usize] = height(c.x, c.y);
            }
        }
        let max_rise = cell * max_slope_deg.to_radians().tan();
        for y in 0..h {
            for x in 0..w {
                let hh = g.height[(y * w + x) as usize];
                let steep = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h && (g.height[(ny as u32 * w + nx as u32) as usize] - hh).abs() > max_rise
                });
                if steep {
                    g.cost[(y * w + x) as usize] = 0;
                }
            }
        }
        g
    }

    /// Block cells where an agent (`radius`, `height`) would overlap a brush
    /// standing on the ground. Steps lower than `step` are ignored.
    pub fn block_brushes(&mut self, world: &CollisionWorld, radius: f32, height: f32, step: f32) {
        self.rebuild_area(world, Vec2::new(f32::MIN, f32::MIN), Vec2::new(f32::MAX, f32::MAX), radius, height, step);
    }

    /// Re-check brushes for cells inside a world-space x/z rectangle (after
    /// a building piece is placed or destroyed). Cells are only blocked,
    /// never unblocked, by this; call [`NavGrid::clear_area`] first to
    /// re-open them.
    pub fn rebuild_area(&mut self, world: &CollisionWorld, min: Vec2, max: Vec2, radius: f32, height: f32, step: f32) {
        let (x0, y0, x1, y1) = self.cell_range(min, max);
        let half = Vec3::new(radius, (height - step) * 0.5, radius);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = (y * self.w + x) as usize;
                let c = self.center(x, y) + Vec3::Y * (step + half.y);
                if world.box_overlaps(c, half) {
                    self.cost[i] = 0;
                }
            }
        }
    }

    /// Set cost for every cell inside a world x/z rectangle.
    pub fn set_area(&mut self, min: Vec2, max: Vec2, cost: u8) {
        let (x0, y0, x1, y1) = self.cell_range(min, max);
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.cost[(y * self.w + x) as usize] = cost;
            }
        }
    }

    pub fn block_box(&mut self, min: Vec2, max: Vec2) {
        self.set_area(min, max, 0);
    }

    pub fn clear_area(&mut self, min: Vec2, max: Vec2) {
        self.set_area(min, max, 1);
    }

    fn cell_range(&self, min: Vec2, max: Vec2) -> (u32, u32, u32, u32) {
        let a = ((min - self.origin) / self.cell).floor().max(Vec2::ZERO);
        let b = ((max - self.origin) / self.cell).floor().min(Vec2::new(self.w as f32 - 1.0, self.h as f32 - 1.0)).max(Vec2::ZERO);
        (a.x as u32, a.y as u32, b.x as u32, b.y as u32)
    }

    pub fn center_xz(&self, x: u32, y: u32) -> Vec2 {
        self.origin + (Vec2::new(x as f32, y as f32) + 0.5) * self.cell
    }

    /// Cell center on the ground.
    pub fn center(&self, x: u32, y: u32) -> Vec3 {
        let c = self.center_xz(x, y);
        Vec3::new(c.x, self.height[(y * self.w + x) as usize], c.y)
    }

    pub fn cell_of(&self, p: Vec3) -> Option<(u32, u32)> {
        let c = ((Vec2::new(p.x, p.z) - self.origin) / self.cell).floor();
        if c.x < 0.0 || c.y < 0.0 || c.x >= self.w as f32 || c.y >= self.h as f32 {
            None
        } else {
            Some((c.x as u32, c.y as u32))
        }
    }

    pub fn walkable(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as u32) < self.w && (y as u32) < self.h && self.cost[(y as u32 * self.w + x as u32) as usize] > 0
    }

    /// The nearest walkable cell within `radius` cells.
    pub fn nearest_walkable(&self, p: Vec3, radius: u32) -> Option<(u32, u32)> {
        let c = ((Vec2::new(p.x, p.z) - self.origin) / self.cell).floor();
        let (cx, cy) = (c.x as i32, c.y as i32);
        if self.walkable(cx, cy) {
            return Some((cx as u32, cy as u32));
        }
        let mut best: Option<(i32, (u32, u32))> = None;
        for r in 1..=radius as i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    if self.walkable(cx + dx, cy + dy) {
                        let d = dx * dx + dy * dy;
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, ((cx + dx) as u32, (cy + dy) as u32)));
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        best.map(|(_, c)| c)
    }

    /// A* from one world point to another (both snapped to the nearest
    /// walkable cell), smoothed. `None` if unreachable.
    pub fn find_path(&self, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        let s = self.nearest_walkable(from, 4)?;
        let g = self.nearest_walkable(to, 4)?;
        let (w, n) = (self.w, (self.w * self.h) as usize);
        let si = s.1 * w + s.0;
        let gi = g.1 * w + g.0;
        let mut dist = vec![f32::INFINITY; n];
        let mut prev = vec![u32::MAX; n];
        let mut open = BinaryHeap::new();
        let heur = |i: u32| {
            let dx = (i % w).abs_diff(g.0) as f32;
            let dy = (i / w).abs_diff(g.1) as f32;
            dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
        };
        dist[si as usize] = 0.0;
        open.push(Node { f: heur(si), i: si });
        while let Some(Node { i, f }) = open.pop() {
            if i == gi {
                break;
            }
            if f - heur(i) > dist[i as usize] + 1e-4 {
                continue;
            }
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if !self.walkable(nx, ny) {
                    continue;
                }
                // No squeezing diagonally past a blocked corner.
                if dx != 0 && dy != 0 && (!self.walkable(x + dx, y) || !self.walkable(x, y + dy)) {
                    continue;
                }
                let ni = ny as u32 * w + nx as u32;
                let step = if dx != 0 && dy != 0 { std::f32::consts::SQRT_2 } else { 1.0 };
                let d = dist[i as usize] + step * self.cost[ni as usize] as f32;
                if d < dist[ni as usize] {
                    dist[ni as usize] = d;
                    prev[ni as usize] = i;
                    open.push(Node { f: d + heur(ni), i: ni });
                }
            }
        }
        if !dist[gi as usize].is_finite() {
            return None;
        }
        let mut cells = vec![gi];
        let mut c = gi;
        while c != si {
            c = prev[c as usize];
            cells.push(c);
        }
        cells.reverse();
        // String-pull: skip cells while the straight line stays walkable and
        // no costlier than the cells it replaces.
        let mut out = vec![from];
        let mut anchor = 0;
        for k in 2..cells.len() {
            let a = cells[anchor];
            if !self.line_clear(self.center(a % w, a / w), self.center(cells[k] % w, cells[k] / w)) {
                anchor = k - 1;
                out.push(self.center(cells[anchor] % w, cells[anchor] / w));
            }
        }
        out.push(Vec3::new(to.x, self.center(g.0, g.1).y, to.z));
        if self.cell_of(to) != Some(g) {
            let last = out.len() - 1;
            out[last] = self.center(g.0, g.1);
        }
        Some(out)
    }

    /// Whether a straight walk from a to b stays on walkable, normal-cost
    /// cells (checked with a little width so paths don't hug walls).
    pub fn line_clear(&self, a: Vec3, b: Vec3) -> bool {
        let d = Vec2::new(b.x - a.x, b.z - a.z);
        let len = d.length();
        let steps = (len / (self.cell * 0.25)).ceil().max(1.0) as u32;
        let side = d.perp().normalize_or_zero() * self.cell * 0.3;
        for s in 0..=steps {
            let p = Vec2::new(a.x, a.z) + d * (s as f32 / steps as f32);
            for o in [Vec2::ZERO, side, -side] {
                let c = ((p + o - self.origin) / self.cell).floor();
                let (x, y) = (c.x as i32, c.y as i32);
                if !self.walkable(x, y) || self.cost[(y as u32 * self.w + x as u32) as usize] > 1 {
                    return false;
                }
            }
        }
        true
    }

    /// A random walkable point within `radius` of `p` (wandering, patrols).
    pub fn random_point_near(&self, p: Vec3, radius: f32, rng: &mut Rng) -> Option<Vec3> {
        for _ in 0..16 {
            let o = rng.in_circle() * radius;
            if let Some((x, y)) = self.cell_of(p + Vec3::new(o.x, 0.0, o.y)) {
                if self.walkable(x as i32, y as i32) {
                    return Some(self.center(x, y));
                }
            }
        }
        None
    }
}

/// Walks an agent along a path.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PathFollower {
    pub path: Vec<Vec3>,
    pub index: usize,
    /// Distance at which a waypoint counts as reached.
    pub arrive: f32,
}

impl PathFollower {
    pub fn new(path: Vec<Vec3>) -> Self {
        Self { path, index: 1, arrive: 0.6 }
    }

    pub fn done(&self) -> bool {
        self.index >= self.path.len()
    }

    pub fn target(&self) -> Option<Vec3> {
        self.path.get(self.index).copied()
    }

    /// Horizontal unit direction to walk in, or `None` when finished.
    pub fn steer(&mut self, pos: Vec3) -> Option<Vec3> {
        while let Some(t) = self.target() {
            let d = Vec3::new(t.x - pos.x, 0.0, t.z - pos.z);
            if d.length() > self.arrive {
                return Some(d.normalize());
            }
            self.index += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Brush;

    #[test]
    fn path_around_a_wall() {
        let mut g = NavGrid::new(Vec2::ZERO, 1.0, 20, 20);
        g.block_box(Vec2::new(10.0, 0.0), Vec2::new(10.9, 15.9));
        let p = g.find_path(Vec3::new(2.5, 0.0, 2.5), Vec3::new(17.5, 0.0, 2.5)).unwrap();
        assert!(p.iter().any(|q| q.z > 15.0), "goes round the end of the wall");
        for w in p.windows(2) {
            assert!(g.line_clear(w[0], w[1]) || w[0].distance(w[1]) < 1.5);
        }
        assert!(p.len() < 8, "smoothed: {}", p.len());
        let mut f = PathFollower::new(p);
        let mut pos = Vec3::new(2.5, 0.0, 2.5);
        for _ in 0..2000 {
            match f.steer(pos) {
                Some(d) => pos += d * 0.1,
                None => break,
            }
        }
        assert!(pos.distance(Vec3::new(17.5, 0.0, 2.5)) < 1.0);
        g.block_box(Vec2::new(10.0, 0.0), Vec2::new(10.9, 19.9));
        assert!(g.find_path(Vec3::new(2.5, 0.0, 2.5), Vec3::new(17.5, 0.0, 2.5)).is_none());
    }

    #[test]
    fn slopes_costs_and_brushes() {
        let g = NavGrid::from_height(Vec2::ZERO, 1.0, 10, 10, |x, _| if x > 5.0 { 3.0 } else { 0.0 }, 40.0);
        assert!(!g.walkable(5, 3) && g.walkable(2, 3));
        assert_eq!(g.center(8, 1).y, 3.0);

        // Swamp in the middle: the path goes around it when that's cheap.
        let mut g = NavGrid::new(Vec2::ZERO, 1.0, 20, 9);
        g.set_area(Vec2::new(5.0, 2.0), Vec2::new(14.9, 6.9), 9);
        let p = g.find_path(Vec3::new(1.5, 0.0, 4.5), Vec3::new(18.5, 0.0, 4.5)).unwrap();
        assert!(p.iter().any(|q| q.z < 2.0 || q.z > 7.0));

        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(4.0, 0.0, 4.0), Vec3::new(6.0, 3.0, 6.0)), Brush::cuboid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.2, 2.0))]);
        let mut g = NavGrid::new(Vec2::ZERO, 1.0, 10, 10);
        g.block_brushes(&world, 0.6, 1.8, 0.35);
        assert!(!g.walkable(4, 4) && !g.walkable(3, 5) && g.walkable(2, 5));
        assert!(g.walkable(0, 0), "a low step doesn't block");
    }
}
