//! Simple rigid-body physics.
//!
//! * Fixed timestep with an accumulator, so results don't depend on frame rate.
//! * Sphere and axis-aligned box colliders (box colliders ignore rotation).
//! * Sort-and-sweep broadphase, sequential-impulse solver with restitution
//!   and Coulomb friction, plus positional correction against sinking.
//!
//! Collider sizes are multiplied by the entity's [`Transform`] scale, so a unit
//! [`Collider::cube`] on a cube mesh scaled to `(20, 1, 20)` makes a 20×1×20
//! floor. Entities with a collider but no [`RigidBody`] are static.

use crate::transform::Transform;
use glam::Vec3;
use hecs::{Entity, World};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyType {
    /// Moved by forces and collisions.
    Dynamic,
    /// Never moves.
    Static,
    /// Moved by its velocity only; pushes dynamic bodies but ignores them.
    Kinematic,
}

#[derive(Debug, Clone, Copy)]
pub struct RigidBody {
    pub body_type: BodyType,
    pub velocity: Vec3,
    pub mass: f32,
    /// Bounciness, 0..1.
    pub restitution: f32,
    pub friction: f32,
    pub gravity_scale: f32,
    /// Velocity damping per second.
    pub linear_damping: f32,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self::dynamic(1.0)
    }
}

impl RigidBody {
    pub fn dynamic(mass: f32) -> Self {
        Self {
            body_type: BodyType::Dynamic,
            velocity: Vec3::ZERO,
            mass: mass.max(1e-4),
            restitution: 0.3,
            friction: 0.5,
            gravity_scale: 1.0,
            linear_damping: 0.05,
        }
    }
    pub fn fixed() -> Self {
        Self { body_type: BodyType::Static, ..Self::dynamic(1.0) }
    }
    pub fn kinematic() -> Self {
        Self { body_type: BodyType::Kinematic, ..Self::dynamic(1.0) }
    }
    pub fn with_velocity(mut self, v: Vec3) -> Self {
        self.velocity = v;
        self
    }
    pub fn with_restitution(mut self, r: f32) -> Self {
        self.restitution = r;
        self
    }
    pub fn with_friction(mut self, f: f32) -> Self {
        self.friction = f;
        self
    }
    fn inverse_mass(&self) -> f32 {
        match self.body_type {
            BodyType::Dynamic => 1.0 / self.mass,
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Collider {
    Sphere { radius: f32 },
    /// Axis-aligned box (rotation is ignored).
    Box { half_extents: Vec3 },
}

impl Collider {
    /// Sphere matching [`crate::mesh::Mesh::sphere`] (radius 0.5).
    pub fn sphere() -> Self {
        Collider::Sphere { radius: 0.5 }
    }
    /// Box matching [`crate::mesh::Mesh::cube`] (half extents 0.5).
    pub fn cube() -> Self {
        Collider::Box { half_extents: Vec3::splat(0.5) }
    }
}

#[derive(Debug, Clone, Copy)]
enum Shape {
    Sphere(f32),
    Box(Vec3),
}

impl Shape {
    fn from_collider(c: &Collider, scale: Vec3) -> Self {
        let scale = scale.abs();
        match *c {
            Collider::Sphere { radius } => Shape::Sphere(radius * scale.max_element()),
            Collider::Box { half_extents } => Shape::Box(half_extents * scale),
        }
    }
    fn half_size(&self) -> Vec3 {
        match *self {
            Shape::Sphere(r) => Vec3::splat(r),
            Shape::Box(h) => h,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Body {
    entity: Entity,
    position: Vec3,
    velocity: Vec3,
    inv_mass: f32,
    restitution: f32,
    friction: f32,
    moves: bool,
    shape: Shape,
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    a: usize,
    b: usize,
    /// Points from A to B.
    normal: Vec3,
    depth: f32,
}

/// Result of [`Physics::raycast`].
#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    pub entity: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// The physics world settings and solver state.
#[derive(Debug, Clone)]
pub struct Physics {
    pub gravity: Vec3,
    pub fixed_dt: f32,
    pub max_substeps: u32,
    pub solver_iterations: u32,
    pub enabled: bool,
    accumulator: f32,
    contacts: Vec<(Entity, Entity)>,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            fixed_dt: 1.0 / 120.0,
            max_substeps: 8,
            solver_iterations: 8,
            enabled: true,
            accumulator: 0.0,
            contacts: Vec::new(),
        }
    }
}

impl Physics {
    /// Advance the simulation by `dt` seconds of real time, running as many
    /// fixed steps as needed.
    pub fn update(&mut self, world: &mut World, dt: f32) {
        if !self.enabled {
            return;
        }
        self.accumulator += dt;
        let mut steps = 0;
        self.contacts.clear();
        while self.accumulator >= self.fixed_dt && steps < self.max_substeps {
            self.step(world, self.fixed_dt);
            self.accumulator -= self.fixed_dt;
            steps += 1;
        }
        if steps == self.max_substeps {
            self.accumulator = 0.0; // drop time we can't catch up on
        }
    }

    /// Pairs of entities that touched during the last [`Physics::update`].
    pub fn contacts(&self) -> &[(Entity, Entity)] {
        &self.contacts
    }

    /// Run exactly one simulation step of `dt` seconds.
    pub fn step(&mut self, world: &mut World, dt: f32) {
        let mut bodies = Vec::new();
        for (entity, (t, c, rb)) in world.query::<(&Transform, &Collider, Option<&RigidBody>)>().iter() {
            let (velocity, inv_mass, restitution, friction, moves, gravity, damping) = match rb {
                Some(rb) => (
                    rb.velocity,
                    rb.inverse_mass(),
                    rb.restitution,
                    rb.friction,
                    rb.body_type != BodyType::Static,
                    if rb.body_type == BodyType::Dynamic { rb.gravity_scale } else { 0.0 },
                    rb.linear_damping,
                ),
                None => (Vec3::ZERO, 0.0, 0.3, 0.5, false, 0.0, 0.0),
            };
            let mut velocity = velocity + self.gravity * gravity * dt;
            velocity /= 1.0 + damping * dt;
            bodies.push(Body {
                entity,
                position: t.translation,
                velocity,
                inv_mass,
                restitution,
                friction,
                moves,
                shape: Shape::from_collider(c, t.scale),
            });
        }

        let contacts = find_contacts(&bodies);
        for c in &contacts {
            let pair = (bodies[c.a].entity, bodies[c.b].entity);
            if !self.contacts.contains(&pair) {
                self.contacts.push(pair);
            }
        }

        // Velocity solve: sequential impulses.
        for iteration in 0..self.solver_iterations {
            for c in &contacts {
                let (a, b) = (bodies[c.a], bodies[c.b]);
                let inv_sum = a.inv_mass + b.inv_mass;
                if inv_sum == 0.0 {
                    continue;
                }
                let rel = b.velocity - a.velocity;
                let vn = rel.dot(c.normal);
                if vn >= 0.0 {
                    continue;
                }
                // Only bounce on the first pass and for meaningful impacts,
                // otherwise resting bodies jitter.
                let e = if iteration == 0 && -vn > 1.0 { a.restitution.max(b.restitution) } else { 0.0 };
                let j = -(1.0 + e) * vn / inv_sum;
                let mut va = a.velocity - c.normal * j * a.inv_mass;
                let mut vb = b.velocity + c.normal * j * b.inv_mass;

                let rel = vb - va;
                let tangent = rel - c.normal * rel.dot(c.normal);
                if tangent.length_squared() > 1e-10 {
                    let t = tangent.normalize();
                    let mu = (a.friction * b.friction).sqrt();
                    let jt = (-rel.dot(t) / inv_sum).clamp(-j * mu, j * mu);
                    va -= t * jt * a.inv_mass;
                    vb += t * jt * b.inv_mass;
                }
                bodies[c.a].velocity = va;
                bodies[c.b].velocity = vb;
            }
        }

        // Positional correction so stacked bodies don't sink.
        const SLOP: f32 = 0.005;
        const PERCENT: f32 = 0.6;
        for c in &contacts {
            let inv_sum = bodies[c.a].inv_mass + bodies[c.b].inv_mass;
            if inv_sum == 0.0 {
                continue;
            }
            let correction = c.normal * ((c.depth - SLOP).max(0.0) / inv_sum * PERCENT);
            let (ia, ib) = (bodies[c.a].inv_mass, bodies[c.b].inv_mass);
            bodies[c.a].position -= correction * ia;
            bodies[c.b].position += correction * ib;
        }

        for b in &mut bodies {
            if b.moves {
                b.position += b.velocity * dt;
            }
        }

        for b in &bodies {
            if !b.moves {
                continue;
            }
            if let Ok((t, rb)) = world.query_one_mut::<(&mut Transform, &mut RigidBody)>(b.entity) {
                t.translation = b.position;
                rb.velocity = b.velocity;
            }
        }
    }

    /// Cast a ray against all colliders and return the closest hit.
    pub fn raycast(&self, world: &World, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        let dir = direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let mut best: Option<RayHit> = None;
        for (entity, (t, c)) in world.query::<(&Transform, &Collider)>().iter() {
            let hit = match Shape::from_collider(c, t.scale) {
                Shape::Sphere(r) => ray_sphere(origin, dir, t.translation, r),
                Shape::Box(h) => ray_aabb(origin, dir, t.translation - h, t.translation + h),
            };
            if let Some((distance, normal)) = hit {
                if distance <= max_distance && best.is_none_or(|b| distance < b.distance) {
                    best = Some(RayHit { entity, point: origin + dir * distance, normal, distance });
                }
            }
        }
        best
    }
}

fn find_contacts(bodies: &[Body]) -> Vec<Contact> {
    // Sort-and-sweep along X.
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    let min_x = |i: usize| bodies[i].position.x - bodies[i].shape.half_size().x;
    order.sort_by(|&a, &b| min_x(a).total_cmp(&min_x(b)));

    let mut contacts = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let a = &bodies[i];
        let max_x = a.position.x + a.shape.half_size().x;
        for &j in &order[k + 1..] {
            if min_x(j) > max_x {
                break;
            }
            let b = &bodies[j];
            if a.inv_mass == 0.0 && b.inv_mass == 0.0 {
                continue;
            }
            let ha = a.shape.half_size();
            let hb = b.shape.half_size();
            let d = (b.position - a.position).abs();
            if d.y > ha.y + hb.y || d.z > ha.z + hb.z {
                continue;
            }
            if let Some((normal, depth)) = collide(a, b) {
                contacts.push(Contact { a: i, b: j, normal, depth });
            }
        }
    }
    contacts
}

/// Returns (normal from a to b, penetration depth).
fn collide(a: &Body, b: &Body) -> Option<(Vec3, f32)> {
    match (a.shape, b.shape) {
        (Shape::Sphere(ra), Shape::Sphere(rb)) => {
            let d = b.position - a.position;
            let dist = d.length();
            let depth = ra + rb - dist;
            (depth > 0.0).then(|| (if dist > 1e-6 { d / dist } else { Vec3::Y }, depth))
        }
        (Shape::Sphere(r), Shape::Box(h)) => sphere_box(a.position, r, b.position, h).map(|(n, d)| (-n, d)),
        (Shape::Box(h), Shape::Sphere(r)) => sphere_box(b.position, r, a.position, h),
        (Shape::Box(ha), Shape::Box(hb)) => {
            let d = b.position - a.position;
            let overlap = ha + hb - d.abs();
            if overlap.min_element() <= 0.0 {
                return None;
            }
            let axis = if overlap.x < overlap.y && overlap.x < overlap.z {
                Vec3::X
            } else if overlap.y < overlap.z {
                Vec3::Y
            } else {
                Vec3::Z
            };
            let depth = overlap.dot(axis);
            let sign = if d.dot(axis) < 0.0 { -1.0 } else { 1.0 };
            Some((axis * sign, depth))
        }
    }
}

/// Contact between a sphere and an AABB. Normal points from the box to the sphere.
fn sphere_box(center: Vec3, radius: f32, box_center: Vec3, half: Vec3) -> Option<(Vec3, f32)> {
    let local = center - box_center;
    let closest = local.clamp(-half, half);
    let d = local - closest;
    let dist2 = d.length_squared();
    if dist2 > 1e-12 {
        let dist = dist2.sqrt();
        let depth = radius - dist;
        return (depth > 0.0).then(|| (d / dist, depth));
    }
    // Center inside the box: push out through the nearest face.
    let to_face = half - local.abs();
    let (axis, dist) = if to_face.x < to_face.y && to_face.x < to_face.z {
        (Vec3::X, to_face.x)
    } else if to_face.y < to_face.z {
        (Vec3::Y, to_face.y)
    } else {
        (Vec3::Z, to_face.z)
    };
    let sign = if local.dot(axis) < 0.0 { -1.0 } else { 1.0 };
    Some((axis * sign, radius + dist))
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<(f32, Vec3)> {
    let oc = origin - center;
    let b = oc.dot(dir);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let t = if -b - sq >= 0.0 { -b - sq } else { -b + sq };
    (t >= 0.0).then(|| (t, (origin + dir * t - center).normalize_or(Vec3::Y)))
}

fn ray_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<(f32, Vec3)> {
    let inv = dir.recip();
    let t1 = (min - origin) * inv;
    let t2 = (max - origin) * inv;
    let tmin = t1.min(t2);
    let tmax = t1.max(t2);
    let enter = tmin.max_element();
    let exit = tmax.min_element();
    if exit < enter.max(0.0) {
        return None;
    }
    let normal = if enter == tmin.x {
        Vec3::new(-dir.x.signum(), 0.0, 0.0)
    } else if enter == tmin.y {
        Vec3::new(0.0, -dir.y.signum(), 0.0)
    } else {
        Vec3::new(0.0, 0.0, -dir.z.signum())
    };
    Some((enter.max(0.0), normal))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(world: &mut World) -> Entity {
        world.spawn((
            Transform::from_xyz(0.0, -0.5, 0.0).with_scale(Vec3::new(20.0, 1.0, 20.0)),
            Collider::cube(),
        ))
    }

    fn simulate(world: &mut World, seconds: f32) {
        let mut physics = Physics::default();
        for _ in 0..(seconds * 60.0) as usize {
            physics.update(world, 1.0 / 60.0);
        }
    }

    #[test]
    fn sphere_falls_and_rests_on_floor() {
        let mut world = World::new();
        floor(&mut world);
        let ball = world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Collider::sphere(), RigidBody::dynamic(1.0)));
        simulate(&mut world, 4.0);
        let t = *world.get::<&Transform>(ball).unwrap();
        let rb = *world.get::<&RigidBody>(ball).unwrap();
        assert!((t.translation.y - 0.5).abs() < 0.03, "y = {}", t.translation.y);
        assert!(rb.velocity.length() < 0.1, "v = {}", rb.velocity);
    }

    #[test]
    fn boxes_stack_without_sinking() {
        let mut world = World::new();
        floor(&mut world);
        let boxes: Vec<_> = (0..4)
            .map(|i| {
                world.spawn((Transform::from_xyz(0.0, 0.5 + i as f32 * 1.05, 0.0), Collider::cube(), RigidBody::dynamic(1.0)))
            })
            .collect();
        simulate(&mut world, 3.0);
        for (i, e) in boxes.iter().enumerate() {
            let y = world.get::<&Transform>(*e).unwrap().translation.y;
            assert!((y - (0.5 + i as f32)).abs() < 0.06, "box {i} at y = {y}");
        }
    }

    #[test]
    fn spheres_collide_and_separate() {
        let mut world = World::new();
        let a = world.spawn((
            Transform::from_xyz(-2.0, 0.0, 0.0),
            Collider::sphere(),
            RigidBody { gravity_scale: 0.0, linear_damping: 0.0, restitution: 1.0, ..RigidBody::dynamic(1.0) }
                .with_velocity(Vec3::X * 4.0),
        ));
        let b = world.spawn((
            Transform::from_xyz(2.0, 0.0, 0.0),
            Collider::sphere(),
            RigidBody { gravity_scale: 0.0, linear_damping: 0.0, restitution: 1.0, ..RigidBody::dynamic(1.0) },
        ));
        simulate(&mut world, 2.0);
        let va = world.get::<&RigidBody>(a).unwrap().velocity;
        let vb = world.get::<&RigidBody>(b).unwrap().velocity;
        // Equal masses, elastic: velocities swap.
        assert!(va.x.abs() < 0.2, "va = {va}");
        assert!((vb.x - 4.0).abs() < 0.3, "vb = {vb}");
    }

    #[test]
    fn raycast_finds_closest_collider() {
        let mut world = World::new();
        let near = world.spawn((Transform::from_xyz(0.0, 0.0, -3.0), Collider::sphere()));
        world.spawn((Transform::from_xyz(0.0, 0.0, -8.0), Collider::cube()));
        let physics = Physics::default();
        let hit = physics.raycast(&world, Vec3::ZERO, Vec3::NEG_Z, 100.0).unwrap();
        assert_eq!(hit.entity, near);
        assert!((hit.distance - 2.5).abs() < 1e-4);
        assert!((hit.normal - Vec3::Z).length() < 1e-4);
        assert!(physics.raycast(&world, Vec3::ZERO, Vec3::X, 100.0).is_none());
    }

    #[test]
    fn ray_hits_box_face() {
        let (t, n) = ray_aabb(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, Vec3::splat(-1.0), Vec3::splat(1.0)).unwrap();
        assert!((t - 4.0).abs() < 1e-5);
        assert_eq!(n, Vec3::Y);
    }
}
