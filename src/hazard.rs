//! Zone hazards: anomaly fields, radiation, traps that fire when something
//! walks in, drifting anomalies, a detector that beeps faster as you get
//! closer, and zone-wide storms (surges) that you survive by taking cover.
//!
//! Damage is split into channels (radiation, burn, shock, chemical... the
//! game decides what each index means). A [`HazardField`] gives the
//! [`Exposure`] per second at any point; feed it to
//! [`crate::health::Body::expose`].

use crate::collision::CollisionWorld;
use crate::rng::Rng;
use glam::Vec3;
use serde::{Deserialize, Serialize};

pub const CHANNELS: usize = 8;

/// Amount per damage channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Exposure(pub [f32; CHANNELS]);

impl Exposure {
    pub fn single(channel: usize, amount: f32) -> Self {
        let mut e = Self::default();
        e.0[channel.min(CHANNELS - 1)] = amount;
        e
    }
    pub fn get(&self, channel: usize) -> f32 {
        self.0.get(channel).copied().unwrap_or(0.0)
    }
    pub fn add(&mut self, other: &Exposure) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a += b;
        }
    }
    pub fn scaled(mut self, k: f32) -> Self {
        for a in &mut self.0 {
            *a *= k;
        }
        self
    }
    pub fn total(&self) -> f32 {
        self.0.iter().sum()
    }
    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|a| *a <= 0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Area {
    Sphere { radius: f32 },
    Box { half: Vec3 },
    /// Upright cylinder standing on its position.
    Cylinder { radius: f32, height: f32 },
}

impl Area {
    /// Signed distance from a point (relative to the area's position) to the
    /// area's surface: negative inside.
    pub fn distance(&self, p: Vec3) -> f32 {
        match *self {
            Area::Sphere { radius } => p.length() - radius,
            Area::Box { half } => {
                let q = p.abs() - half;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
            }
            Area::Cylinder { radius, height } => {
                let r = glam::Vec2::new(p.x, p.z).length() - radius;
                let y = (p.y - height * 0.5).abs() - height * 0.5;
                glam::Vec2::new(r.max(0.0), y.max(0.0)).length() + r.max(y).min(0.0)
            }
        }
    }
    /// The distance from the surface to the deepest point.
    pub fn depth(&self) -> f32 {
        match *self {
            Area::Sphere { radius } => radius,
            Area::Box { half } => half.min_element(),
            Area::Cylinder { radius, height } => radius.min(height * 0.5),
        }
    }
    fn random_point(&self, rng: &mut Rng) -> Vec3 {
        match *self {
            Area::Sphere { radius } => rng.unit_vec3() * radius * rng.f32().cbrt(),
            Area::Box { half } => Vec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * half,
            Area::Cylinder { radius, height } => {
                let d = rng.in_circle() * radius;
                Vec3::new(d.x, rng.range(0.0, height), d.y)
            }
        }
    }
}

/// How strength fades from the core to the edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Falloff {
    Constant,
    Linear,
    /// Smooth, strongest at the core: most damage deep inside.
    Smooth,
}

/// A trap anomaly: when something enters `trigger_radius` it charges for
/// `charge` seconds, then discharges, hitting everything inside
/// `blast_radius`, then rests for `cooldown`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trap {
    pub trigger_radius: f32,
    pub charge: f32,
    pub cooldown: f32,
    pub blast_radius: f32,
    /// Damage at the center (falls off linearly to the blast edge).
    pub damage: f32,
    pub channel: usize,
    /// Impulse at the center: positive throws outward, negative pulls in.
    pub impulse: f32,
    pub state: TrapState,
    pub timer: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrapState {
    Idle,
    Charging,
    Cooldown,
}

impl Trap {
    pub fn new(trigger_radius: f32, blast_radius: f32, damage: f32, channel: usize) -> Self {
        Self { trigger_radius, charge: 0.6, cooldown: 4.0, blast_radius, damage, channel, impulse: 0.0, state: TrapState::Idle, timer: 0.0 }
    }
    pub fn timing(mut self, charge: f32, cooldown: f32) -> Self {
        self.charge = charge;
        self.cooldown = cooldown;
        self
    }
    pub fn impulse(mut self, impulse: f32) -> Self {
        self.impulse = impulse;
        self
    }
}

/// An anomaly that wanders around a home point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Drift {
    pub home: Vec3,
    pub radius: f32,
    /// Radians per second around the loop.
    pub speed: f32,
    pub phase: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hazard {
    /// The game's anomaly type (for visuals, sounds, artifacts).
    pub tag: u32,
    pub position: Vec3,
    pub area: Area,
    pub channel: usize,
    /// Exposure per second at the core.
    pub strength: f32,
    pub falloff: Falloff,
    /// Steady acceleration (m/s²) toward the center inside the area;
    /// negative pushes out.
    pub pull: f32,
    pub trap: Option<Trap>,
    pub drift: Option<Drift>,
    pub active: bool,
}

impl Hazard {
    pub fn new(tag: u32, position: Vec3, area: Area, channel: usize, strength: f32) -> Self {
        Self { tag, position, area, channel, strength, falloff: Falloff::Smooth, pull: 0.0, trap: None, drift: None, active: true }
    }
    pub fn falloff(mut self, f: Falloff) -> Self {
        self.falloff = f;
        self
    }
    pub fn pull(mut self, accel: f32) -> Self {
        self.pull = accel;
        self
    }
    pub fn trap(mut self, trap: Trap) -> Self {
        self.trap = Some(trap);
        self
    }
    pub fn drifting(mut self, radius: f32, speed: f32, phase: f32) -> Self {
        self.drift = Some(Drift { home: self.position, radius, speed, phase });
        self
    }

    /// 0 outside, rising to 1 at the core.
    pub fn intensity(&self, p: Vec3) -> f32 {
        if !self.active {
            return 0.0;
        }
        let d = self.area.distance(p - self.position);
        if d >= 0.0 {
            return 0.0;
        }
        let t = (-d / self.area.depth().max(1e-3)).min(1.0);
        match self.falloff {
            Falloff::Constant => 1.0,
            Falloff::Linear => t,
            Falloff::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }

    /// A random point inside, e.g. where an artifact can spawn.
    pub fn random_point(&self, rng: &mut Rng) -> Vec3 {
        self.position + self.area.random_point(rng)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HazardEvent {
    /// A trap started charging (play the warning sound now).
    Charging { hazard: usize, position: Vec3 },
    /// A trap fired. `hits` are (body id, damage, impulse).
    Discharge { hazard: usize, position: Vec3, channel: usize, hits: Vec<(u64, f32, Vec3)> },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HazardField {
    pub hazards: Vec<Hazard>,
    pub time: f32,
}

impl HazardField {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, h: Hazard) -> usize {
        self.hazards.push(h);
        self.hazards.len() - 1
    }

    /// Exposure per second at a point.
    pub fn sample(&self, p: Vec3) -> Exposure {
        let mut e = Exposure::default();
        for h in &self.hazards {
            let k = h.intensity(p);
            if k > 0.0 && h.strength > 0.0 {
                e.0[h.channel.min(CHANNELS - 1)] += h.strength * k;
            }
        }
        e
    }

    /// Acceleration on a body at `p` from pulling and pushing anomalies.
    pub fn force(&self, p: Vec3) -> Vec3 {
        let mut f = Vec3::ZERO;
        for h in &self.hazards {
            if h.pull != 0.0 && h.active && h.area.distance(p - h.position) < 0.0 {
                f += (h.position - p).normalize_or_zero() * h.pull;
            }
        }
        f
    }

    /// Advance drifting anomalies and traps. `bodies` are (id, position) of
    /// everything that can set off or be hit by a trap.
    pub fn update(&mut self, dt: f32, bodies: &[(u64, Vec3)]) -> Vec<HazardEvent> {
        self.time += dt;
        let mut events = Vec::new();
        for (i, h) in self.hazards.iter_mut().enumerate() {
            if let Some(d) = h.drift {
                let a = d.phase + self.time * d.speed;
                // A lazy figure-of-eight around home.
                h.position = d.home + Vec3::new(a.cos(), 0.0, (a * 2.0).sin() * 0.5) * d.radius;
            }
            if !h.active {
                continue;
            }
            let Some(trap) = h.trap.as_mut() else { continue };
            match trap.state {
                TrapState::Idle => {
                    if bodies.iter().any(|(_, p)| p.distance(h.position) < trap.trigger_radius) {
                        trap.state = TrapState::Charging;
                        trap.timer = trap.charge;
                        events.push(HazardEvent::Charging { hazard: i, position: h.position });
                    }
                }
                TrapState::Charging => {
                    trap.timer -= dt;
                    if trap.timer <= 0.0 {
                        let hits = bodies
                            .iter()
                            .filter_map(|(id, p)| {
                                let d = p.distance(h.position);
                                if d >= trap.blast_radius {
                                    return None;
                                }
                                let k = 1.0 - d / trap.blast_radius;
                                let dir = (*p - h.position).normalize_or(Vec3::Y);
                                Some((*id, trap.damage * k, dir * trap.impulse * k))
                            })
                            .collect();
                        events.push(HazardEvent::Discharge { hazard: i, position: h.position, channel: trap.channel, hits });
                        trap.state = TrapState::Cooldown;
                        trap.timer = trap.cooldown;
                    }
                }
                TrapState::Cooldown => {
                    trap.timer -= dt;
                    if trap.timer <= 0.0 {
                        trap.state = TrapState::Idle;
                    }
                }
            }
        }
        events
    }

    /// Hazards whose area comes within `radius` of a point.
    pub fn near(&self, p: Vec3, radius: f32) -> impl Iterator<Item = usize> + '_ {
        self.hazards.iter().enumerate().filter(move |(_, h)| h.area.distance(p - h.position) < radius).map(|(i, _)| i)
    }
}

/// What a detector shows: the nearest signal and how close it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Index of the nearest hazard or point, if any is in range.
    pub nearest: Option<usize>,
    /// Distance to it (to the hazard's edge; 0 when inside).
    pub distance: f32,
    /// Horizontal direction toward it.
    pub direction: Vec3,
    /// 0 at the edge of range, 1 on top of it.
    pub level: f32,
    /// Seconds between beeps (infinite when nothing is in range).
    pub beep_interval: f32,
}

/// A handheld detector for anomalies, radiation or hidden points
/// (artifacts, stashes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Detector {
    pub range: f32,
    /// Bit mask of hazard channels it picks up.
    pub channels: u32,
    /// Beep interval at the edge of range and on top of the signal.
    pub slow_beep: f32,
    pub fast_beep: f32,
}

impl Detector {
    pub fn new(range: f32) -> Self {
        Self { range, channels: u32::MAX, slow_beep: 1.2, fast_beep: 0.07 }
    }
    pub fn channels(mut self, mask: u32) -> Self {
        self.channels = mask;
        self
    }

    fn reading(&self, best: Option<(usize, f32, Vec3)>) -> Reading {
        match best {
            Some((i, d, dir)) if d < self.range => {
                let level = 1.0 - d / self.range;
                let beep = self.slow_beep * (self.fast_beep / self.slow_beep).powf(level);
                Reading { nearest: Some(i), distance: d, direction: dir, level, beep_interval: beep }
            }
            _ => Reading { nearest: None, distance: f32::INFINITY, direction: Vec3::ZERO, level: 0.0, beep_interval: f32::INFINITY },
        }
    }

    pub fn read_hazards(&self, field: &HazardField, p: Vec3) -> Reading {
        let best = field
            .hazards
            .iter()
            .enumerate()
            .filter(|(_, h)| h.active && self.channels & (1 << h.channel.min(31)) != 0)
            .map(|(i, h)| (i, h.area.distance(p - h.position).max(0.0), h.position))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        self.reading(best.map(|(i, d, at)| (i, d, flat_dir(at - p))))
    }

    pub fn read_points(&self, points: &[Vec3], p: Vec3) -> Reading {
        let best = points.iter().enumerate().map(|(i, q)| (i, q.distance(p))).min_by(|a, b| a.1.total_cmp(&b.1));
        self.reading(best.map(|(i, d)| (i, d, flat_dir(points[i] - p))))
    }
}

fn flat_dir(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z).normalize_or_zero()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurgePhase {
    Calm,
    /// Warning sirens: get to cover.
    Warning,
    /// Deadly outside cover.
    Active,
}

/// A zone-wide storm on a random timer. Everyone not under cover takes
/// `strength` per second on `channel` while it's active.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Surge {
    /// Calm time between surges (random in range).
    pub interval: (f32, f32),
    pub warning: f32,
    pub duration: f32,
    pub channel: usize,
    pub strength: f32,
    pub phase: SurgePhase,
    /// Seconds left in the current phase.
    pub timer: f32,
    pub rng: Rng,
}

impl Surge {
    pub fn new(seed: u64, interval: (f32, f32), warning: f32, duration: f32, channel: usize, strength: f32) -> Self {
        let mut rng = Rng::new(seed);
        let timer = rng.range(interval.0, interval.1);
        Self { interval, warning, duration, channel, strength, phase: SurgePhase::Calm, timer, rng }
    }

    /// Advance; returns the new phase when it changes.
    pub fn update(&mut self, dt: f32) -> Option<SurgePhase> {
        self.timer -= dt;
        if self.timer > 0.0 {
            return None;
        }
        let (next, t) = match self.phase {
            SurgePhase::Calm => (SurgePhase::Warning, self.warning),
            SurgePhase::Warning => (SurgePhase::Active, self.duration),
            SurgePhase::Active => (SurgePhase::Calm, self.rng.range(self.interval.0, self.interval.1)),
        };
        self.phase = next;
        self.timer += t;
        Some(next)
    }

    /// Start the warning now (scripted events, admin command).
    pub fn trigger(&mut self) {
        self.phase = SurgePhase::Warning;
        self.timer = self.warning;
    }

    /// 0-1 for sky, sound and screen effects: ramps up through the warning,
    /// full while active.
    pub fn intensity(&self) -> f32 {
        match self.phase {
            SurgePhase::Calm => 0.0,
            SurgePhase::Warning => (1.0 - self.timer / self.warning.max(1e-3)).clamp(0.0, 1.0) * 0.5,
            SurgePhase::Active => 1.0,
        }
    }

    /// Exposure per second for someone in or out of cover.
    pub fn exposure(&self, sheltered: bool) -> Exposure {
        if self.phase == SurgePhase::Active && !sheltered {
            Exposure::single(self.channel, self.strength)
        } else {
            Exposure::default()
        }
    }
}

/// Under cover from the sky: something solid straight above and above at
/// least three of four 45° slants (an open-sided shed doesn't count).
pub fn sheltered(world: &CollisionWorld, p: Vec3) -> bool {
    if !world.trace_ray(p, p + Vec3::Y * 60.0).hit() {
        return false;
    }
    let slants = [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z];
    slants.iter().filter(|d| world.trace_ray(p, p + (Vec3::Y + **d) * 40.0).hit()).count() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Brush;

    #[test]
    fn field_sampling_and_pull() {
        let mut f = HazardField::new();
        f.add(Hazard::new(0, Vec3::ZERO, Area::Sphere { radius: 4.0 }, 0, 10.0).pull(5.0));
        f.add(Hazard::new(1, Vec3::new(20.0, 0.0, 0.0), Area::Box { half: Vec3::splat(5.0) }, 2, 1.0).falloff(Falloff::Constant));
        assert!((f.sample(Vec3::ZERO).get(0) - 10.0).abs() < 1e-4);
        assert!(f.sample(Vec3::new(3.0, 0.0, 0.0)).get(0) < 2.0);
        assert_eq!(f.sample(Vec3::new(5.0, 0.0, 0.0)).total(), 0.0);
        assert_eq!(f.sample(Vec3::new(24.0, 4.0, -4.0)).get(2), 1.0);
        assert!(f.force(Vec3::new(2.0, 0.0, 0.0)).x < 0.0);
    }

    #[test]
    fn trap_charges_then_fires_then_rests() {
        let mut f = HazardField::new();
        f.add(Hazard::new(0, Vec3::ZERO, Area::Sphere { radius: 3.0 }, 1, 0.0).trap(Trap::new(2.0, 4.0, 50.0, 1).timing(0.5, 2.0).impulse(10.0)));
        let far = [(1u64, Vec3::new(10.0, 0.0, 0.0))];
        assert!(f.update(0.1, &far).is_empty());
        let near = [(1u64, Vec3::new(1.0, 0.0, 0.0)), (2, Vec3::new(3.0, 0.0, 0.0))];
        assert!(matches!(f.update(0.1, &near)[0], HazardEvent::Charging { .. }));
        assert!(f.update(0.3, &near).is_empty());
        let ev = f.update(0.3, &near);
        let HazardEvent::Discharge { hits, .. } = &ev[0] else { panic!() };
        assert_eq!(hits.len(), 2);
        assert!(hits[0].1 > hits[1].1 && hits[0].2.x > 0.0);
        assert!(f.update(1.0, &near).is_empty());
    }

    #[test]
    fn detector_beeps_faster_when_closer() {
        let mut f = HazardField::new();
        f.add(Hazard::new(0, Vec3::ZERO, Area::Sphere { radius: 2.0 }, 0, 1.0));
        let d = Detector::new(20.0);
        let a = d.read_hazards(&f, Vec3::new(15.0, 0.0, 0.0));
        let b = d.read_hazards(&f, Vec3::new(4.0, 0.0, 0.0));
        assert!(b.beep_interval < a.beep_interval && b.level > a.level);
        assert!((a.direction - -Vec3::X).length() < 1e-4);
        assert!(d.read_hazards(&f, Vec3::new(40.0, 0.0, 0.0)).nearest.is_none());
        assert!(Detector::new(5.0).channels(0b10).read_hazards(&f, Vec3::X).nearest.is_none());
    }

    #[test]
    fn surge_cycle_and_shelter() {
        let mut s = Surge::new(1, (10.0, 10.0), 3.0, 5.0, 0, 20.0);
        assert_eq!(s.update(10.5), Some(SurgePhase::Warning));
        assert_eq!(s.update(3.0), Some(SurgePhase::Active));
        assert_eq!(s.exposure(false).get(0), 20.0);
        assert!(s.exposure(true).is_zero());
        assert_eq!(s.update(5.0), Some(SurgePhase::Calm));

        let roof = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(-50.0, 3.0, -50.0), Vec3::new(50.0, 3.5, 50.0))]);
        assert!(sheltered(&roof, Vec3::ZERO));
        assert!(!sheltered(&CollisionWorld::new(vec![]), Vec3::ZERO));
    }
}
