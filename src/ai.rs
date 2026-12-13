//! AI perception and behavior for mutants and hostile NPCs.
//!
//! [`Senses`] turn what's in view (cone, distance, light, line of sight) and
//! what's heard (gunshots, footsteps) into a [`Memory`] with gradual
//! awareness, so a crouched player at dusk gets noticed slower than one
//! sprinting in daylight. A [`Brain`] runs a small state machine on top
//! (idle, wander, investigate, chase, attack, flee, return home) and gives an
//! [`Intent`] the game carries out with [`crate::nav`] and its own animation
//! and attack code.

use crate::rng::Rng;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Something that can be seen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stimulus {
    pub id: u64,
    pub position: Vec3,
    /// 0-1: how easy to spot (light level, crouching, camouflage, moving).
    pub visibility: f32,
}

/// A sound: heard by anyone within `radius` (scaled by their hearing).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    pub source: u64,
    pub position: Vec3,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Senses {
    /// Sight range in meters (at full visibility).
    pub sight: f32,
    /// Full field of view, radians.
    pub fov: f32,
    /// Within this distance things are noticed all around (smell, feel).
    pub close: f32,
    /// Hearing multiplier on noise radii.
    pub hearing: f32,
    /// Awareness per second when seen clearly up close (1 = alerted).
    pub alert_rate: f32,
    /// Seconds without sight before a target is lost.
    pub forget: f32,
}

impl Default for Senses {
    fn default() -> Self {
        Self { sight: 60.0, fov: 120f32.to_radians(), close: 3.0, hearing: 1.0, alert_rate: 2.5, forget: 12.0 }
    }
}

impl Senses {
    /// How clearly a target is seen right now (0 = not at all): falls off
    /// with distance and toward the edge of view. `los` says whether the
    /// line between two points is clear.
    pub fn sight_of(&self, eye: Vec3, forward: Vec3, s: &Stimulus, los: &impl Fn(Vec3, Vec3) -> bool) -> f32 {
        let to = s.position - eye;
        let d = to.length();
        if d < self.close {
            return 1.0;
        }
        let range = self.sight * s.visibility.clamp(0.0, 1.0);
        if d > range || d < 1e-4 {
            return 0.0;
        }
        let cos = (to / d).dot(forward.normalize_or_zero());
        let edge = (self.fov * 0.5).cos();
        if cos < edge {
            return 0.0;
        }
        if !los(eye, s.position) {
            return 0.0;
        }
        let center = ((cos - edge) / (1.0 - edge).max(1e-4)).clamp(0.0, 1.0);
        (1.0 - d / range).powf(0.7) * (0.4 + 0.6 * center)
    }
}

/// What an AI knows about its current target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub target: Option<u64>,
    pub last_known: Vec3,
    /// 0-1; at 1 the target is acquired.
    pub awareness: f32,
    pub since_seen: f32,
    pub visible: bool,
    /// Something heard or glimpsed worth checking.
    pub suspicious: Option<Vec3>,
}

impl Default for Memory {
    fn default() -> Self {
        Self { target: None, last_known: Vec3::ZERO, awareness: 0.0, since_seen: f32::INFINITY, visible: false, suspicious: None }
    }
}

impl Memory {
    pub fn alerted(&self) -> bool {
        self.target.is_some() && self.awareness >= 1.0
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Update from what's seen and heard this tick.
    #[allow(clippy::too_many_arguments)]
    pub fn perceive(&mut self, senses: &Senses, eye: Vec3, forward: Vec3, seen: &[Stimulus], heard: &[Noise], los: &impl Fn(Vec3, Vec3) -> bool, dt: f32) {
        // The clearest sighting wins; the current target gets a bonus so
        // the AI doesn't flip between targets.
        let best = seen
            .iter()
            .map(|s| (s, senses.sight_of(eye, forward, s, los) * if Some(s.id) == self.target { 1.5 } else { 1.0 }))
            .filter(|(_, k)| *k > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        self.visible = false;
        if let Some((s, k)) = best {
            if self.target != Some(s.id) && self.awareness < 0.5 {
                self.target = Some(s.id);
            }
            if self.target == Some(s.id) {
                self.visible = true;
                self.since_seen = 0.0;
                self.last_known = s.position;
                self.awareness = (self.awareness + senses.alert_rate * k * dt).min(1.0);
                if self.awareness < 1.0 {
                    self.suspicious = Some(s.position);
                }
            }
        }
        if !self.visible {
            self.since_seen += dt;
            if self.awareness < 1.0 {
                self.awareness = (self.awareness - dt * 0.15).max(0.0);
            }
            if self.since_seen > senses.forget || (self.awareness <= 0.0 && self.target.is_some() && self.since_seen > 1.0) {
                self.target = None;
                self.awareness = 0.0;
            }
        }
        for n in heard {
            let d = n.position.distance(eye);
            let r = n.radius * senses.hearing;
            if d < r {
                let k = 1.0 - d / r;
                if self.alerted() && Some(n.source) == self.target {
                    self.last_known = n.position;
                    self.since_seen = self.since_seen.min(senses.forget * 0.5);
                } else if !self.alerted() {
                    self.suspicious = Some(n.position);
                    // Loud and close (a gunshot next to it): straight to alert.
                    if k > 0.6 {
                        self.target = Some(n.source);
                        self.last_known = n.position;
                        self.awareness = 1.0;
                        self.since_seen = 0.0;
                    } else {
                        self.awareness = (self.awareness + k * 0.3).min(0.95);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrainState {
    Idle,
    Wander,
    Investigate,
    Chase,
    Attack,
    Flee,
    Return,
}

/// How a creature behaves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Temperament {
    /// 0 = always flees threats, 1 = always fights.
    pub aggression: f32,
    /// Health fraction below which it runs.
    pub flee_below: f32,
    pub attack_range: f32,
    /// Ranged attackers keep this distance (0 = close to melee).
    pub keep_distance: f32,
    /// Gives up the chase this far from home.
    pub leash: f32,
    pub wander_radius: f32,
    /// Idle pause between wanders (seconds, random in range).
    pub idle: (f32, f32),
    pub walk_speed: f32,
    pub run_speed: f32,
}

impl Default for Temperament {
    fn default() -> Self {
        Self { aggression: 1.0, flee_below: 0.2, attack_range: 1.8, keep_distance: 0.0, leash: 80.0, wander_radius: 15.0, idle: (2.0, 6.0), walk_speed: 1.5, run_speed: 6.0 }
    }
}

/// What the brain wants this tick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    /// Where to go (path-find there when `new_goal` is set).
    pub move_to: Option<Vec3>,
    pub new_goal: bool,
    pub speed: f32,
    pub look_at: Option<Vec3>,
    /// Attack this target now (the game checks cooldowns and plays it).
    pub attack: Option<u64>,
    pub state: BrainState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brain {
    pub state: BrainState,
    pub home: Vec3,
    pub temperament: Temperament,
    pub senses: Senses,
    pub memory: Memory,
    /// Group id: [`Brain::alert`] spreads within a pack.
    pub pack: Option<u32>,
    pub goal: Option<Vec3>,
    pub timer: f32,
    pub rng: Rng,
}

impl Brain {
    pub fn new(home: Vec3, temperament: Temperament, seed: u64) -> Self {
        Self { state: BrainState::Idle, home, temperament, senses: Senses::default(), memory: Memory::default(), pack: None, goal: None, timer: 0.0, rng: Rng::new(seed) }
    }

    /// Told about a target by a packmate (or hit by it).
    pub fn alert(&mut self, target: u64, at: Vec3) {
        self.memory.target = Some(target);
        self.memory.last_known = at;
        self.memory.awareness = 1.0;
        self.memory.since_seen = 0.0;
    }

    fn set_goal(&mut self, g: Vec3) -> bool {
        let changed = self.goal.is_none_or(|o| o.distance(g) > 1.5);
        self.goal = Some(g);
        changed
    }

    /// Decide what to do. Call after [`Memory::perceive`] (on `self.memory`).
    pub fn think(&mut self, dt: f32, pos: Vec3, health: f32) -> Intent {
        let t = self.temperament;
        let m = self.memory;
        self.timer -= dt;
        let threat = if m.alerted() { Some(m.last_known) } else { None };
        let prev = self.state;

        self.state = match (self.state, threat) {
            (BrainState::Flee, _) if self.timer > 0.0 => BrainState::Flee,
            (_, Some(_)) if health < t.flee_below || t.aggression <= 0.0 => {
                self.timer = 6.0;
                BrainState::Flee
            }
            (_, Some(at)) if pos.distance(self.home) > t.leash && at.distance(self.home) > t.leash => {
                self.memory.forget();
                BrainState::Return
            }
            (_, Some(at)) => {
                let d = pos.distance(at);
                let reach = t.attack_range.max(t.keep_distance);
                if m.visible && d <= reach {
                    BrainState::Attack
                } else if !m.visible && m.since_seen > 2.0 && d < 2.0 {
                    // Got to the last known spot and nobody's there.
                    self.memory.forget();
                    self.memory.suspicious = Some(at);
                    self.timer = 4.0;
                    BrainState::Investigate
                } else {
                    BrainState::Chase
                }
            }
            (BrainState::Flee, None) => BrainState::Return,
            (BrainState::Investigate, None) if self.timer <= 0.0 && m.suspicious.is_none() => BrainState::Return,
            (_, None) if m.suspicious.is_some() => {
                if prev != BrainState::Investigate {
                    self.timer = 4.0;
                }
                BrainState::Investigate
            }
            (BrainState::Return, None) if pos.distance(self.home) > 2.0 => BrainState::Return,
            (BrainState::Wander, None) if self.goal.is_some_and(|g| g.distance(pos) > 1.0) && self.timer > -20.0 => BrainState::Wander,
            (BrainState::Idle, None) if self.timer > 0.0 => BrainState::Idle,
            (BrainState::Idle, None) => {
                self.timer = 0.0;
                BrainState::Wander
            }
            (_, None) => {
                self.timer = self.rng.range(t.idle.0, t.idle.1);
                self.goal = None;
                BrainState::Idle
            }
        };
        let entered = self.state != prev;

        let mut i = Intent { move_to: None, new_goal: false, speed: 0.0, look_at: None, attack: None, state: self.state };
        match self.state {
            BrainState::Idle => {}
            BrainState::Wander => {
                if entered || self.goal.is_none() {
                    let o = self.rng.in_circle() * t.wander_radius;
                    self.set_goal(self.home + Vec3::new(o.x, 0.0, o.y));
                    i.new_goal = true;
                }
                i.move_to = self.goal;
                i.speed = t.walk_speed;
            }
            BrainState::Investigate => {
                if let Some(at) = self.memory.suspicious {
                    i.new_goal = self.set_goal(at);
                    if pos.distance(at) < 2.0 {
                        // Look around for a moment.
                        self.memory.suspicious = None;
                    }
                }
                i.move_to = self.goal;
                i.look_at = self.goal;
                i.speed = t.walk_speed * 1.3;
            }
            BrainState::Chase => {
                i.new_goal = self.set_goal(m.last_known);
                i.move_to = self.goal;
                i.look_at = Some(m.last_known);
                i.speed = t.run_speed;
            }
            BrainState::Attack => {
                i.look_at = Some(m.last_known);
                i.attack = m.target;
                if t.keep_distance > 0.0 && pos.distance(m.last_known) < t.keep_distance * 0.6 {
                    // Too close for a ranged fighter: back off.
                    let away = (pos - m.last_known).normalize_or(Vec3::X);
                    i.new_goal = self.set_goal(pos + away * t.keep_distance * 0.5);
                    i.move_to = self.goal;
                    i.speed = t.walk_speed;
                }
            }
            BrainState::Flee => {
                if let Some(at) = threat.or(Some(m.last_known)) {
                    let away = Vec3::new(pos.x - at.x, 0.0, pos.z - at.z).normalize_or(Vec3::X);
                    i.new_goal = self.set_goal(pos + away * 20.0);
                }
                i.move_to = self.goal;
                i.speed = t.run_speed;
            }
            BrainState::Return => {
                i.new_goal = self.set_goal(self.home);
                i.move_to = self.goal;
                i.speed = t.walk_speed * 1.5;
            }
        }
        i.new_goal |= entered && i.move_to.is_some();
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear(_: Vec3, _: Vec3) -> bool {
        true
    }
    fn wall(_: Vec3, _: Vec3) -> bool {
        false
    }

    #[test]
    fn sight_cone_distance_and_walls() {
        let s = Senses::default();
        let t = |x: f32, z: f32, v: f32| Stimulus { id: 1, position: Vec3::new(x, 0.0, z), visibility: v };
        assert!(s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, 10.0, 1.0), &clear) > s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, 40.0, 1.0), &clear));
        assert_eq!(s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, -10.0, 1.0), &clear), 0.0);
        assert_eq!(s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, 10.0, 1.0), &wall), 0.0);
        assert_eq!(s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, 40.0, 0.5), &clear), 0.0, "in the dark");
        assert_eq!(s.sight_of(Vec3::ZERO, Vec3::Z, &t(0.0, -2.0, 0.1), &wall), 1.0, "right behind it");
    }

    #[test]
    fn awareness_builds_and_noise_alerts() {
        let s = Senses::default();
        let mut m = Memory::default();
        let seen = [Stimulus { id: 7, position: Vec3::new(0.0, 0.0, 30.0), visibility: 1.0 }];
        m.perceive(&s, Vec3::ZERO, Vec3::Z, &seen, &[], &clear, 0.1);
        assert!(!m.alerted() && m.awareness > 0.0 && m.suspicious.is_some());
        for _ in 0..40 {
            m.perceive(&s, Vec3::ZERO, Vec3::Z, &seen, &[], &clear, 0.1);
        }
        assert!(m.alerted() && m.target == Some(7));
        for _ in 0..200 {
            m.perceive(&s, Vec3::ZERO, Vec3::Z, &[], &[], &clear, 0.1);
        }
        assert!(m.target.is_none());
        let shot = [Noise { source: 3, position: Vec3::new(10.0, 0.0, 0.0), radius: 120.0 }];
        m.perceive(&s, Vec3::ZERO, Vec3::Z, &[], &shot, &clear, 0.1);
        assert!(m.alerted() && m.target == Some(3));
    }

    #[test]
    fn brain_chases_attacks_flees_and_leashes() {
        let mut b = Brain::new(Vec3::ZERO, Temperament::default(), 1);
        let mut pos = Vec3::ZERO;
        // Wanders when nothing's around.
        let mut wandered = false;
        for _ in 0..200 {
            let i = b.think(0.1, pos, 1.0);
            if let Some(g) = i.move_to {
                wandered = true;
                pos += (g - pos).normalize_or_zero() * 0.15;
            }
        }
        assert!(wandered);
        b.alert(9, Vec3::new(20.0, 0.0, 0.0));
        b.memory.visible = true;
        let i = b.think(0.1, pos, 1.0);
        assert_eq!(i.state, BrainState::Chase);
        assert!(i.new_goal && i.speed > 5.0);
        let i = b.think(0.1, Vec3::new(19.0, 0.0, 0.0), 1.0);
        assert_eq!((i.state, i.attack), (BrainState::Attack, Some(9)));
        let i = b.think(0.1, Vec3::new(19.0, 0.0, 0.0), 0.1);
        assert_eq!(i.state, BrainState::Flee);
        assert!(i.move_to.unwrap().x < 19.0);

        let mut b = Brain::new(Vec3::ZERO, Temperament { leash: 30.0, ..Default::default() }, 2);
        b.alert(9, Vec3::new(50.0, 0.0, 0.0));
        assert_eq!(b.think(0.1, Vec3::new(40.0, 0.0, 0.0), 1.0).state, BrainState::Return);
        assert!(b.memory.target.is_none());

        // Passive creatures run.
        let mut b = Brain::new(Vec3::ZERO, Temperament { aggression: 0.0, ..Default::default() }, 3);
        b.alert(9, Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(b.think(0.1, Vec3::ZERO, 1.0).state, BrainState::Flee);
    }
}
