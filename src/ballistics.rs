//! Simulated bullets: gravity drop, air drag, penetration through walls by
//! material and thickness, ricochets off grazing hits, and armor classes
//! that wear down.
//!
//! Bullets are stepped against anything implementing [`BallisticWorld`];
//! [`Scene`] combines the brush [`CollisionWorld`] (with a material per
//! brush) and character hitboxes. All state is plain data, so a server can
//! simulate shots authoritatively and send impacts to clients.

use crate::collision::CollisionWorld;
use crate::rng::Rng;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// A cartridge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ammo {
    /// Muzzle velocity, m/s.
    pub speed: f32,
    pub damage: f32,
    /// Penetration power (armor class 4 is 40 at full durability).
    pub penetration: f32,
    /// How hard it wears armor (0-1).
    pub armor_damage: f32,
    /// Drag coefficient: deceleration = drag * speed² (per meter).
    pub drag: f32,
    /// Projectiles per shot (buckshot).
    pub pellets: u32,
    /// Spread cone half-angle per pellet, radians.
    pub spread: f32,
    /// Chance scale for ricochets off grazing hits (0-1).
    pub ricochet: f32,
    /// Chance per hit to cause bleeding and fractures (game applies them).
    pub bleed_chance: f32,
    pub fracture_chance: f32,
}

impl Ammo {
    pub fn new(speed: f32, damage: f32, penetration: f32) -> Self {
        Self { speed, damage, penetration, armor_damage: 0.5, drag: 0.0012, pellets: 1, spread: 0.0, ricochet: 0.3, bleed_chance: 0.2, fracture_chance: 0.1 }
    }
    pub fn pellets(mut self, n: u32, spread: f32) -> Self {
        self.pellets = n.max(1);
        self.spread = spread;
        self
    }
    pub fn drag(mut self, d: f32) -> Self {
        self.drag = d;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bullet {
    pub position: Vec3,
    pub velocity: Vec3,
    pub muzzle_speed: f32,
    pub damage: f32,
    pub penetration: f32,
    pub armor_damage: f32,
    pub drag: f32,
    pub ricochet: f32,
    pub owner: u64,
    pub traveled: f32,
    pub ricochets: u8,
    pub alive: bool,
}

impl Bullet {
    /// Fire one shot: one bullet per pellet, spread by `ammo.spread` plus
    /// the weapon's `extra_spread` (sway, movement, injuries).
    pub fn fire(ammo: &Ammo, owner: u64, origin: Vec3, dir: Vec3, extra_spread: f32, rng: &mut Rng) -> Vec<Bullet> {
        (0..ammo.pellets)
            .map(|_| {
                let d = rng.cone(dir, ammo.spread + extra_spread);
                Bullet {
                    position: origin,
                    velocity: d * ammo.speed,
                    muzzle_speed: ammo.speed,
                    damage: ammo.damage,
                    penetration: ammo.penetration,
                    armor_damage: ammo.armor_damage,
                    drag: ammo.drag,
                    ricochet: ammo.ricochet,
                    owner,
                    traveled: 0.0,
                    ricochets: 0,
                    alive: true,
                }
            })
            .collect()
    }

    /// Damage scaled by remaining speed (energy falls off downrange).
    pub fn current_damage(&self) -> f32 {
        let k = self.velocity.length() / self.muzzle_speed.max(1.0);
        self.damage * k.clamp(0.0, 1.0)
    }
}

/// What a ray hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    pub point: Vec3,
    pub normal: Vec3,
    /// Distance from the cast's start.
    pub distance: f32,
    pub material: u16,
    /// Meters of material along the ray (for penetration).
    pub thickness: f32,
    /// A character or other damageable target.
    pub target: Option<u64>,
}

pub trait BallisticWorld {
    /// First hit between `from` and `to`, ignoring the target `ignore`.
    fn cast(&self, from: Vec3, to: Vec3, ignore: Option<u64>) -> Option<SurfaceHit>;
}

/// Penetration cost and ricochet behavior of a surface material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SurfaceMaterial {
    /// Penetration used up per meter of material (wood ~150, brick ~600,
    /// steel ~3000).
    pub resistance: f32,
    /// Ricochet chance scale (0-1).
    pub ricochet: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ImpactKind {
    /// Stopped in the surface.
    Stopped,
    /// Went through; the bullet continues.
    Penetrated,
    /// Bounced off.
    Ricochet,
    /// Hit a target (character, mutant).
    Target(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Impact {
    pub owner: u64,
    pub kind: ImpactKind,
    pub point: Vec3,
    pub normal: Vec3,
    pub material: u16,
    /// Damage carried at impact (for targets: before armor).
    pub damage: f32,
    pub penetration: f32,
    pub armor_damage: f32,
    pub velocity: Vec3,
}

/// Bullet simulation settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ballistics {
    pub gravity: Vec3,
    pub max_range: f32,
    /// Bullets slower than this are dropped.
    pub min_speed: f32,
    pub max_ricochets: u8,
    /// Indexed by material id; missing ids use `materials[0]`.
    pub materials: Vec<SurfaceMaterial>,
}

impl Default for Ballistics {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            max_range: 1500.0,
            min_speed: 60.0,
            max_ricochets: 2,
            materials: vec![SurfaceMaterial { resistance: 600.0, ricochet: 0.5 }],
        }
    }
}

impl Ballistics {
    fn material(&self, id: u16) -> SurfaceMaterial {
        self.materials.get(id as usize).or(self.materials.first()).copied().unwrap_or(SurfaceMaterial { resistance: 600.0, ricochet: 0.5 })
    }

    /// Advance bullets by `dt`, returning every impact. Dead bullets are
    /// removed.
    pub fn step(&self, bullets: &mut Vec<Bullet>, dt: f32, world: &impl BallisticWorld, rng: &mut Rng) -> Vec<Impact> {
        let mut impacts = Vec::new();
        for b in bullets.iter_mut() {
            let speed = b.velocity.length();
            b.velocity += (self.gravity - b.velocity * (b.drag * speed)) * dt;
            let mut remaining = b.velocity.length() * dt;
            let mut ignore = None;
            let mut guard = 0;
            while b.alive && remaining > 1e-4 && guard < 8 {
                guard += 1;
                let dir = b.velocity.normalize_or_zero();
                let to = b.position + dir * remaining;
                let Some(hit) = world.cast(b.position, to, ignore.or(if b.traveled < 2.0 { Some(b.owner) } else { None })) else {
                    b.traveled += remaining;
                    b.position = to;
                    break;
                };
                b.traveled += hit.distance;
                remaining -= hit.distance;
                let mut impact = Impact {
                    owner: b.owner,
                    kind: ImpactKind::Stopped,
                    point: hit.point,
                    normal: hit.normal,
                    material: hit.material,
                    damage: b.current_damage(),
                    penetration: b.penetration,
                    armor_damage: b.armor_damage,
                    velocity: b.velocity,
                };
                if let Some(t) = hit.target {
                    impact.kind = ImpactKind::Target(t);
                    impacts.push(impact);
                    b.alive = false;
                    break;
                }
                let m = self.material(hit.material);
                let cos = (-dir.dot(hit.normal)).clamp(0.0, 1.0);
                // Grazing hits (past ~75°) can skip off.
                let graze = 1.0 - cos / 0.26;
                if graze > 0.0 && b.ricochets < self.max_ricochets && rng.chance((graze * 1.6).min(1.0) * m.ricochet.max(b.ricochet)) {
                    impact.kind = ImpactKind::Ricochet;
                    impacts.push(impact);
                    let reflected = dir - 2.0 * dir.dot(hit.normal) * hit.normal;
                    b.velocity = rng.cone(reflected, 0.08) * b.velocity.length() * 0.6;
                    b.penetration *= 0.5;
                    b.ricochets += 1;
                    b.position = hit.point + hit.normal * 0.01;
                    remaining *= 0.6;
                    continue;
                }
                // Penetration falls off at shallow angles: the path is longer.
                let cost = m.resistance * hit.thickness / cos.max(0.2);
                if b.penetration > cost {
                    let keep = 1.0 - cost / b.penetration;
                    impact.kind = ImpactKind::Penetrated;
                    impacts.push(impact);
                    b.penetration -= cost;
                    b.velocity *= 0.5 + 0.5 * keep;
                    b.position = hit.point + dir * (hit.thickness / cos.max(0.2) + 0.01);
                    ignore = None;
                } else {
                    impacts.push(impact);
                    b.alive = false;
                }
            }
            if b.velocity.length() < self.min_speed || b.traveled > self.max_range {
                b.alive = false;
            }
        }
        bullets.retain(|b| b.alive);
        impacts
    }
}

/// A capsule hitbox for a character or creature.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hitbox {
    pub id: u64,
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}

impl Hitbox {
    /// Ray vs capsule: distance along the unit direction and the surface
    /// normal, if hit within `max`.
    pub fn ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3)> {
        let ba = self.b - self.a;
        let oa = origin - self.a;
        let baba = ba.dot(ba);
        let bard = ba.dot(dir);
        let baoa = ba.dot(oa);
        let a = baba - bard * bard;
        let mut t = None;
        if a > 1e-8 {
            let b = baba * dir.dot(oa) - baoa * bard;
            let c = baba * oa.dot(oa) - baoa * baoa - self.radius * self.radius * baba;
            let h = b * b - a * c;
            if h < 0.0 {
                return None;
            }
            let tb = (-b - h.sqrt()) / a;
            let y = baoa + tb * bard;
            if y > 0.0 && y < baba {
                t = Some(tb);
            }
        }
        if t.is_none() {
            // The end caps.
            t = [self.a, self.b].iter().filter_map(|c| ray_sphere(origin, dir, *c, self.radius)).min_by(f32::total_cmp);
        }
        let t = t.filter(|t| *t >= 0.0 && *t <= max)?;
        let p = origin + dir * t;
        let axis = self.a + ba * ((p - self.a).dot(ba) / baba.max(1e-8)).clamp(0.0, 1.0);
        Some((t, (p - axis).normalize_or(-dir)))
    }
}

fn ray_sphere(o: Vec3, d: Vec3, c: Vec3, r: f32) -> Option<f32> {
    let oc = o - c;
    let b = oc.dot(d);
    let h = b * b - (oc.dot(oc) - r * r);
    if h < 0.0 {
        return None;
    }
    Some(-b - h.sqrt())
}

/// Brush world with per-brush materials, plus character hitboxes.
pub struct Scene<'a> {
    pub world: &'a CollisionWorld,
    /// Material id per brush (missing = 0).
    pub brush_materials: &'a [u16],
    pub hitboxes: &'a [Hitbox],
}

impl BallisticWorld for Scene<'_> {
    fn cast(&self, from: Vec3, to: Vec3, ignore: Option<u64>) -> Option<SurfaceHit> {
        let len = from.distance(to);
        if len <= 0.0 {
            return None;
        }
        let dir = (to - from) / len;
        let mut best: Option<SurfaceHit> = None;
        if let Some(s) = self.world.ray_segments(from, dir, len).into_iter().find(|s| s.enter > 1e-4 || s.exit > 1e-3) {
            best = Some(SurfaceHit {
                point: from + dir * s.enter,
                normal: if s.enter_normal == Vec3::ZERO { -dir } else { s.enter_normal },
                distance: s.enter,
                material: self.brush_materials.get(s.brush).copied().unwrap_or(0),
                thickness: s.thickness(),
                target: None,
            });
        }
        for h in self.hitboxes.iter().filter(|h| Some(h.id) != ignore) {
            if let Some((d, n)) = h.ray(from, dir, len) {
                if best.is_none_or(|b| d < b.distance) {
                    best = Some(SurfaceHit { point: from + dir * d, normal: n, distance: d, material: 0, thickness: 0.0, target: Some(h.id) });
                }
            }
        }
        best
    }
}

/// Body armor or a helmet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Armor {
    /// 1-6.
    pub class: u8,
    pub durability: f32,
    pub max_durability: f32,
    /// How fast this armor material wears (1 = normal, ceramics ~1.5).
    pub wear: f32,
    /// Body parts it covers (bit per part index).
    pub zones: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArmorResult {
    pub penetrated: bool,
    /// Damage that reaches the body (blunt trauma when stopped).
    pub damage: f32,
    pub durability_lost: f32,
}

impl Armor {
    pub fn new(class: u8, durability: f32, zones: u32) -> Self {
        Self { class: class.clamp(1, 6), durability, max_durability: durability, wear: 1.0, zones }
    }

    pub fn covers(&self, part: usize) -> bool {
        part < 32 && self.zones & (1 << part) != 0 && self.durability > 0.0
    }

    /// Resolve a hit. Worn armor stops less; penetration well over the
    /// class always goes through, well under it almost never does.
    pub fn hit(&mut self, damage: f32, penetration: f32, armor_damage: f32, rng: &mut Rng) -> ArmorResult {
        let frac = (self.durability / self.max_durability.max(1e-3)).clamp(0.0, 1.0);
        let effective = self.class as f32 * 10.0 * (0.35 + 0.65 * frac);
        let x = ((penetration - effective + 12.0) / 24.0).clamp(0.0, 1.0);
        let chance = x * x * (3.0 - 2.0 * x);
        let penetrated = rng.chance(chance);
        let loss = (penetration * armor_damage * 0.25 * self.wear * if penetrated { 1.0 } else { 1.3 }).min(self.durability);
        self.durability -= loss;
        let damage = if penetrated {
            damage * (0.6 + 0.4 * (penetration / effective.max(1.0)).min(1.0))
        } else {
            damage * (0.05 + 0.15 * (1.0 - frac))
        };
        ArmorResult { penetrated, damage, durability_lost: loss }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Brush;

    fn rifle() -> Ammo {
        Ammo::new(850.0, 50.0, 40.0)
    }

    #[test]
    fn drop_over_distance() {
        let bal = Ballistics::default();
        let world = CollisionWorld::new(vec![]);
        let scene = Scene { world: &world, brush_materials: &[], hitboxes: &[] };
        let mut b = Bullet::fire(&rifle(), 1, Vec3::ZERO, Vec3::X, 0.0, &mut Rng::new(1));
        let mut rng = Rng::new(1);
        while b[0].position.x < 300.0 {
            bal.step(&mut b, 1.0 / 120.0, &scene, &mut rng);
        }
        // Under a second of flight: about 1-2 m of drop, and slower.
        assert!(b[0].position.y < -0.5 && b[0].position.y > -3.0, "{}", b[0].position.y);
        assert!(b[0].velocity.length() < 850.0);
    }

    #[test]
    fn penetrates_thin_wood_not_thick_concrete() {
        let bal = Ballistics { materials: vec![SurfaceMaterial { resistance: 150.0, ricochet: 0.0 }, SurfaceMaterial { resistance: 800.0, ricochet: 0.0 }], ..Default::default() };
        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(5.0, -2.0, -2.0), Vec3::new(5.1, 2.0, 2.0)), Brush::cuboid(Vec3::new(10.0, -2.0, -2.0), Vec3::new(10.1, 2.0, 2.0))]);
        let target = [Hitbox { id: 9, a: Vec3::new(20.0, -1.0, 0.0), b: Vec3::new(20.0, 1.0, 0.0), radius: 0.3 }];
        let mut rng = Rng::new(2);
        // Wood then wood: reaches the target.
        let scene = Scene { world: &world, brush_materials: &[0, 0], hitboxes: &target };
        let mut b = Bullet::fire(&rifle(), 1, Vec3::ZERO, Vec3::X, 0.0, &mut rng);
        let mut all = Vec::new();
        for _ in 0..20 {
            all.extend(bal.step(&mut b, 0.005, &scene, &mut rng));
        }
        assert_eq!(all.iter().filter(|i| i.kind == ImpactKind::Penetrated).count(), 2);
        let hit = all.iter().find(|i| matches!(i.kind, ImpactKind::Target(9))).expect("target hit");
        assert!(hit.damage < 50.0 && hit.damage > 20.0);
        // Concrete second: stopped there.
        let scene = Scene { world: &world, brush_materials: &[0, 1], hitboxes: &target };
        let mut b = Bullet::fire(&rifle(), 1, Vec3::ZERO, Vec3::X, 0.0, &mut rng);
        let mut all = Vec::new();
        for _ in 0..20 {
            all.extend(bal.step(&mut b, 0.005, &scene, &mut rng));
        }
        assert_eq!(all.last().unwrap().kind, ImpactKind::Stopped);
        assert!(b.is_empty());
    }

    #[test]
    fn grazing_hits_ricochet() {
        let bal = Ballistics::default();
        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(-100.0, -1.0, -100.0), Vec3::new(100.0, 0.0, 100.0))]);
        let scene = Scene { world: &world, brush_materials: &[], hitboxes: &[] };
        let mut rng = Rng::new(3);
        let mut bounces = 0;
        for _ in 0..100 {
            let mut b = Bullet::fire(&rifle(), 1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, -0.12, 0.0), 0.0, &mut rng);
            for _ in 0..10 {
                bounces += bal.step(&mut b, 0.005, &scene, &mut rng).iter().filter(|i| i.kind == ImpactKind::Ricochet).count();
            }
        }
        assert!(bounces > 25 && bounces < 75, "{bounces}");
    }

    #[test]
    fn armor_classes_and_wear() {
        let mut rng = Rng::new(4);
        let mut stops = 0;
        for _ in 0..200 {
            let mut a = Armor::new(5, 60.0, 0b10);
            if !a.hit(50.0, 25.0, 0.5, &mut rng).penetrated {
                stops += 1;
            }
        }
        assert_eq!(stops, 200);
        let mut a = Armor::new(2, 40.0, 0b10);
        assert!(a.covers(1) && !a.covers(0));
        let r = a.hit(50.0, 45.0, 0.5, &mut rng);
        assert!(r.penetrated && r.damage > 40.0);
        let mut a = Armor::new(4, 50.0, 0b10);
        let mut n = 0;
        while a.durability > 0.0 && n < 100 {
            a.hit(50.0, 35.0, 0.6, &mut rng);
            n += 1;
        }
        assert!(n < 100 && !a.covers(1));
    }

    #[test]
    fn capsule_ray() {
        let h = Hitbox { id: 1, a: Vec3::new(5.0, 0.0, 0.0), b: Vec3::new(5.0, 2.0, 0.0), radius: 0.4 };
        let (d, n) = h.ray(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 100.0).unwrap();
        assert!((d - 4.6).abs() < 1e-3 && n.x < -0.99);
        assert!(h.ray(Vec3::new(0.0, 3.0, 0.0), Vec3::X, 100.0).is_none());
        assert!(h.ray(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 3.0).is_none());
    }
}
