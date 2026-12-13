//! Health split into body parts. Losing a vital part kills; a destroyed limb
//! passes further damage on to the rest of the body (reduced). Wounds bleed,
//! limbs fracture, radiation-style channels build up a dose that hurts over
//! a threshold, and survival needs (food, water...) drain over time.
//!
//! [`Body::humanoid`] sets up head, thorax, stomach, arms and legs, and
//! [`humanoid_zone`] maps a hit point to one of them. Mutants can use
//! [`Body::single`].

use crate::hazard::{Exposure, CHANNELS};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bleed {
    None,
    Light,
    Heavy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub hp: f32,
    pub max: f32,
    /// Death at 0.
    pub vital: bool,
    pub bleed: Bleed,
    pub fractured: bool,
}

impl Part {
    pub fn new(name: impl Into<String>, max: f32, vital: bool) -> Self {
        Self { name: name.into(), hp: max, max, vital, bleed: Bleed::None, fractured: false }
    }
    pub fn destroyed(&self) -> bool {
        self.hp <= 0.0
    }
}

/// How a damage channel affects the body.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ChannelRule {
    /// Exposure is damage per second, spread over the body.
    Direct,
    /// Exposure builds a dose; above `threshold` it deals `rate` damage per
    /// second per unit over. The dose drains by `decay` per second.
    Dose { threshold: f32, rate: f32, decay: f32 },
}

/// A survival need: drains over time, hurts when empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub name: String,
    pub value: f32,
    pub max: f32,
    /// Per second.
    pub drain: f32,
    /// Damage per second when empty.
    pub damage: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DamageResult {
    pub died: bool,
    /// The hit part reached 0.
    pub destroyed: bool,
    /// Damage actually taken.
    pub dealt: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub parts: Vec<Part>,
    pub rules: [ChannelRule; CHANNELS],
    /// 0-1 protection per channel (suits, artifacts, drugs).
    pub resist: Exposure,
    /// Accumulated dose per channel (for `Dose` rules).
    pub dose: Exposure,
    pub needs: Vec<Need>,
    /// Damage carried on from a destroyed non-vital part, as a fraction.
    pub spread: f32,
    /// Light and heavy bleeding, hp per second.
    pub bleed_rates: (f32, f32),
    /// 0-1, from fresh wounds; decays over time. Drives screen effects and sway.
    pub pain: f32,
    pub dead: bool,
}

pub mod zone {
    //! Part indices of [`super::Body::humanoid`].
    pub const HEAD: usize = 0;
    pub const THORAX: usize = 1;
    pub const STOMACH: usize = 2;
    pub const LEFT_ARM: usize = 3;
    pub const RIGHT_ARM: usize = 4;
    pub const LEFT_LEG: usize = 5;
    pub const RIGHT_LEG: usize = 6;
}

impl Body {
    pub fn new(parts: Vec<Part>) -> Self {
        Self {
            parts,
            rules: [ChannelRule::Direct; CHANNELS],
            resist: Exposure::default(),
            dose: Exposure::default(),
            needs: Vec::new(),
            spread: 0.7,
            bleed_rates: (0.5, 2.0),
            pain: 0.0,
            dead: false,
        }
    }

    /// Head, thorax, stomach, two arms, two legs (see [`zone`]); 440 hp total.
    pub fn humanoid() -> Self {
        Self::new(vec![
            Part::new("head", 35.0, true),
            Part::new("thorax", 85.0, true),
            Part::new("stomach", 70.0, false),
            Part::new("left arm", 60.0, false),
            Part::new("right arm", 60.0, false),
            Part::new("left leg", 65.0, false),
            Part::new("right leg", 65.0, false),
        ])
    }

    /// One vital pool, for creatures.
    pub fn single(hp: f32) -> Self {
        Self::new(vec![Part::new("body", hp, true)])
    }

    pub fn with_rule(mut self, channel: usize, rule: ChannelRule) -> Self {
        self.rules[channel.min(CHANNELS - 1)] = rule;
        self
    }

    pub fn with_need(mut self, name: impl Into<String>, max: f32, drain: f32, damage: f32) -> Self {
        self.needs.push(Need { name: name.into(), value: max, max, drain, damage });
        self
    }

    pub fn part(&self, name: &str) -> Option<usize> {
        self.parts.iter().position(|p| p.name == name)
    }

    pub fn hp(&self) -> f32 {
        self.parts.iter().map(|p| p.hp.max(0.0)).sum()
    }

    pub fn max_hp(&self) -> f32 {
        self.parts.iter().map(|p| p.max).sum()
    }

    pub fn fraction(&self) -> f32 {
        self.hp() / self.max_hp().max(1e-3)
    }

    /// Damage one part. Damage to an already destroyed non-vital part (and
    /// what's left over when one is destroyed) is spread over the other
    /// parts at `spread` strength.
    pub fn damage(&mut self, part: usize, amount: f32) -> DamageResult {
        let mut r = DamageResult::default();
        if self.dead || amount <= 0.0 || part >= self.parts.len() {
            return r;
        }
        self.pain = (self.pain + amount / 60.0).min(1.0);
        let p = &mut self.parts[part];
        let before = p.hp.max(0.0);
        p.hp -= amount;
        r.dealt = before.min(amount);
        if p.hp <= 0.0 {
            let overflow = -p.hp;
            p.hp = 0.0;
            r.destroyed = before > 0.0;
            if p.vital {
                self.dead = true;
            } else if overflow > 0.0 {
                r.dealt += self.spread_damage(overflow * self.spread, Some(part));
            }
        }
        r.died = self.dead;
        r
    }

    /// Spread damage over all intact parts in proportion to their max hp.
    /// Returns the damage dealt.
    pub fn spread_damage(&mut self, amount: f32, skip: Option<usize>) -> f32 {
        let pool: f32 = self.parts.iter().enumerate().filter(|(i, p)| Some(*i) != skip && !p.destroyed()).map(|(_, p)| p.max).sum();
        if pool <= 0.0 || self.dead {
            return 0.0;
        }
        let mut dealt = 0.0;
        for p in self.parts.iter_mut().enumerate().filter(|(i, p)| Some(*i) != skip && !p.destroyed()).map(|(_, p)| p) {
            let d = amount * p.max / pool;
            dealt += d.min(p.hp);
            p.hp -= d;
            if p.hp <= 0.0 {
                p.hp = 0.0;
                if p.vital {
                    self.dead = true;
                }
            }
        }
        dealt
    }

    pub fn wound(&mut self, part: usize, bleed: Bleed) {
        if let Some(p) = self.parts.get_mut(part) {
            let worse = matches!((p.bleed, bleed), (Bleed::None, _) | (Bleed::Light, Bleed::Heavy));
            if worse {
                p.bleed = bleed;
            }
        }
    }

    pub fn fracture(&mut self, part: usize) {
        if let Some(p) = self.parts.get_mut(part) {
            p.fractured = true;
        }
    }

    /// Heal a part (a destroyed part needs `restore` first).
    pub fn heal(&mut self, part: usize, amount: f32) {
        if let Some(p) = self.parts.get_mut(part) {
            if !p.destroyed() {
                p.hp = (p.hp + amount).min(p.max);
            }
        }
    }

    /// Bring a destroyed part back to `hp`, with its max reduced by `scar`
    /// (a fraction), like field surgery.
    pub fn restore(&mut self, part: usize, hp: f32, scar: f32) {
        if let Some(p) = self.parts.get_mut(part) {
            if p.destroyed() {
                p.max *= 1.0 - scar.clamp(0.0, 0.9);
                p.hp = hp.min(p.max);
            }
        }
    }

    pub fn stop_bleed(&mut self, part: usize, heavy_too: bool) {
        if let Some(p) = self.parts.get_mut(part) {
            if p.bleed == Bleed::Light || heavy_too {
                p.bleed = Bleed::None;
            }
        }
    }

    pub fn splint(&mut self, part: usize) {
        if let Some(p) = self.parts.get_mut(part) {
            p.fractured = false;
        }
    }

    pub fn bleeding(&self) -> Bleed {
        self.parts.iter().map(|p| p.bleed).fold(Bleed::None, |a, b| if b == Bleed::Heavy || a == Bleed::Heavy { Bleed::Heavy } else if b == Bleed::Light { Bleed::Light } else { a })
    }

    /// Take exposure from hazards for `dt` seconds.
    pub fn expose(&mut self, exposure: &Exposure, dt: f32) {
        for c in 0..CHANNELS {
            let e = exposure.0[c] * (1.0 - self.resist.0[c].clamp(0.0, 1.0));
            if e <= 0.0 {
                continue;
            }
            match self.rules[c] {
                ChannelRule::Direct => {
                    self.pain = (self.pain + e * dt / 60.0).min(1.0);
                    self.spread_damage(e * dt, None);
                }
                ChannelRule::Dose { .. } => self.dose.0[c] += e * dt,
            }
        }
    }

    pub fn eat(&mut self, need: usize, amount: f32) {
        if let Some(n) = self.needs.get_mut(need) {
            n.value = (n.value + amount).min(n.max);
        }
    }

    /// Advance bleeding, dose, needs and pain by `dt` seconds. Returns true
    /// if the body died this tick.
    pub fn tick(&mut self, dt: f32) -> bool {
        if self.dead {
            return false;
        }
        for i in 0..self.parts.len() {
            let rate = match self.parts[i].bleed {
                Bleed::None => 0.0,
                Bleed::Light => self.bleed_rates.0,
                Bleed::Heavy => self.bleed_rates.1,
            };
            if rate > 0.0 {
                if self.parts[i].destroyed() {
                    self.spread_damage(rate * dt * self.spread, Some(i));
                } else {
                    self.damage(i, rate * dt);
                }
            }
        }
        for c in 0..CHANNELS {
            if let ChannelRule::Dose { threshold, rate, decay } = self.rules[c] {
                let over = self.dose.0[c] - threshold;
                if over > 0.0 {
                    self.spread_damage(over * rate * dt, None);
                }
                self.dose.0[c] = (self.dose.0[c] - decay * dt).max(0.0);
            }
        }
        let mut starving = 0.0;
        for n in &mut self.needs {
            n.value = (n.value - n.drain * dt).max(0.0);
            if n.value <= 0.0 {
                starving += n.damage * dt;
            }
        }
        if starving > 0.0 {
            self.spread_damage(starving, None);
        }
        self.pain = (self.pain - dt * 0.05).max(0.0);
        self.dead
    }

    /// Movement multiplier from leg injuries (humanoid layout; parts named
    /// "... leg").
    pub fn speed_factor(&self) -> f32 {
        self.parts.iter().filter(|p| p.name.ends_with("leg")).fold(1.0, |k, p| {
            if p.destroyed() {
                k * 0.6
            } else if p.fractured {
                k * 0.75
            } else {
                k
            }
        })
    }

    /// Aim sway multiplier from arm injuries and pain (1 = steady).
    pub fn sway_factor(&self) -> f32 {
        let arms = self.parts.iter().filter(|p| p.name.ends_with("arm")).fold(1.0, |k, p| {
            if p.destroyed() {
                k * 1.8
            } else if p.fractured {
                k * 1.4
            } else {
                k
            }
        });
        arms * (1.0 + self.pain * 0.5)
    }
}

/// Which humanoid part a hit lands on. `local` is the hit point relative to
/// the character's feet in its own frame (x right, y up, z forward), and
/// `height` its standing height.
pub fn humanoid_zone(local: Vec3, height: f32) -> usize {
    let y = local.y / height.max(1e-3);
    let x = local.x / height.max(1e-3);
    if y > 0.86 {
        zone::HEAD
    } else if y > 0.5 && x.abs() > 0.12 {
        if x < 0.0 {
            zone::LEFT_ARM
        } else {
            zone::RIGHT_ARM
        }
    } else if y > 0.64 {
        zone::THORAX
    } else if y > 0.5 {
        zone::STOMACH
    } else if x < 0.0 {
        zone::LEFT_LEG
    } else {
        zone::RIGHT_LEG
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zone::*;

    #[test]
    fn limb_damage_spreads_and_vitals_kill() {
        let mut b = Body::humanoid();
        let r = b.damage(LEFT_ARM, 80.0);
        assert!(r.destroyed && !r.died);
        assert_eq!(b.parts[LEFT_ARM].hp, 0.0);
        // 20 overflow * 0.7 spread over the rest.
        let lost = 440.0 - 60.0 - b.hp();
        assert!((lost - 14.0).abs() < 0.01, "{lost}");
        assert!(b.damage(HEAD, 40.0).died);
        assert!(b.dead);
    }

    #[test]
    fn bleeding_dose_and_needs() {
        let mut b = Body::humanoid().with_rule(0, ChannelRule::Dose { threshold: 10.0, rate: 0.5, decay: 0.0 }).with_need("water", 100.0, 1.0, 2.0);
        b.wound(STOMACH, Bleed::Heavy);
        b.wound(STOMACH, Bleed::Light);
        assert_eq!(b.bleeding(), Bleed::Heavy);
        b.tick(10.0);
        assert!((b.parts[STOMACH].hp - 50.0).abs() < 0.01);
        b.stop_bleed(STOMACH, true);
        let hp = b.hp();
        b.expose(&Exposure::single(0, 5.0), 1.0);
        b.tick(1.0);
        assert!((b.hp() - hp).abs() < 1e-3, "under threshold");
        b.expose(&Exposure::single(0, 15.0), 1.0);
        b.tick(1.0);
        assert!((hp - b.hp() - 5.0).abs() < 0.01);
        b.resist.0[0] = 1.0;
        b.expose(&Exposure::single(0, 100.0), 1.0);
        assert_eq!(b.dose.get(0), 20.0);
        b.dose.0[0] = 0.0;
        let hp = b.hp();
        b.tick(110.0);
        assert!(b.needs[0].value == 0.0 && b.hp() < hp);
    }

    #[test]
    fn injuries_slow_and_shake() {
        let mut b = Body::humanoid();
        b.fracture(LEFT_LEG);
        assert!((b.speed_factor() - 0.75).abs() < 1e-5);
        b.splint(LEFT_LEG);
        assert_eq!(b.speed_factor(), 1.0);
        b.damage(RIGHT_ARM, 60.0);
        assert!(b.sway_factor() > 1.7);
        b.restore(RIGHT_ARM, 20.0, 0.25);
        assert_eq!((b.parts[RIGHT_ARM].hp, b.parts[RIGHT_ARM].max), (20.0, 45.0));
    }

    #[test]
    fn zones() {
        assert_eq!(humanoid_zone(Vec3::new(0.0, 1.7, 0.0), 1.8), HEAD);
        assert_eq!(humanoid_zone(Vec3::new(0.0, 1.3, 0.1), 1.8), THORAX);
        assert_eq!(humanoid_zone(Vec3::new(0.05, 1.0, 0.1), 1.8), STOMACH);
        assert_eq!(humanoid_zone(Vec3::new(0.3, 1.2, 0.0), 1.8), RIGHT_ARM);
        assert_eq!(humanoid_zone(Vec3::new(-0.1, 0.4, 0.0), 1.8), LEFT_LEG);
    }
}
