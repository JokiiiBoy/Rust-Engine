//! Quake-style convex brush collision.
//!
//! Level geometry is made of convex [`Brush`]es (boxes, ramps, wedges, any
//! convex solid described by planes). [`CollisionWorld::trace_box`] sweeps an
//! axis-aligned box through the world and reports the first hit: this is the
//! primitive that FPS character controllers (sliding along walls, stepping up
//! stairs, surfing ramps) are built on.

use crate::mesh::{Mesh, Vertex};
use glam::{Vec2, Vec3};

/// Distance kept between a traced box and the surface it hits.
pub const DIST_EPSILON: f32 = 0.001;

/// A plane `normal · p = dist`. Points with `normal · p <= dist` are inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
}

impl Plane {
    pub fn new(normal: Vec3, dist: f32) -> Self {
        Self { normal, dist }
    }
    pub fn from_point_normal(point: Vec3, normal: Vec3) -> Self {
        let n = normal.normalize();
        Self { normal: n, dist: n.dot(point) }
    }
    pub fn distance(&self, p: Vec3) -> f32 {
        self.normal.dot(p) - self.dist
    }
}

/// Which way a [`Brush::ramp`] rises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    PosX,
    NegX,
    PosZ,
    NegZ,
}

/// A convex solid bounded by planes.
#[derive(Debug, Clone)]
pub struct Brush {
    /// Face planes first, then axial bevel planes used only for collision.
    pub planes: Vec<Plane>,
    /// Number of planes that are real faces (the rest are bevels).
    pub face_count: usize,
    pub min: Vec3,
    pub max: Vec3,
}

impl Brush {
    /// Build a brush from outward-facing planes. Returns `None` if the planes
    /// don't enclose a finite volume.
    pub fn from_planes(planes: Vec<Plane>) -> Option<Self> {
        let verts = polyhedron_vertices(&planes);
        if verts.len() < 4 {
            return None;
        }
        let min = verts.iter().copied().fold(Vec3::splat(f32::MAX), Vec3::min);
        let max = verts.iter().copied().fold(Vec3::splat(f32::MIN), Vec3::max);
        let face_count = planes.len();
        let mut planes = planes;
        // Axial bevels make box traces exact against the brush's bounds.
        for (axis, d) in [
            (Vec3::X, max.x),
            (Vec3::NEG_X, -min.x),
            (Vec3::Y, max.y),
            (Vec3::NEG_Y, -min.y),
            (Vec3::Z, max.z),
            (Vec3::NEG_Z, -min.z),
        ] {
            if !planes.iter().any(|p| p.normal.dot(axis) > 0.9999) {
                planes.push(Plane::new(axis, d));
            }
        }
        Some(Self { planes, face_count, min, max })
    }

    /// Axis-aligned box between two corners.
    pub fn cuboid(a: Vec3, b: Vec3) -> Self {
        let (min, max) = (a.min(b), a.max(b));
        Self::from_planes(vec![
            Plane::new(Vec3::X, max.x),
            Plane::new(Vec3::NEG_X, -min.x),
            Plane::new(Vec3::Y, max.y),
            Plane::new(Vec3::NEG_Y, -min.y),
            Plane::new(Vec3::Z, max.z),
            Plane::new(Vec3::NEG_Z, -min.z),
        ])
        .expect("degenerate box")
    }

    /// Wedge filling the box `a..b`, sloping from the bottom on one side up to
    /// the top on the side `rises_toward` points at.
    pub fn ramp(a: Vec3, b: Vec3, rises_toward: Axis) -> Self {
        let (min, max) = (a.min(b), a.max(b));
        let h = max.y - min.y;
        let (slope, back) = match rises_toward {
            Axis::PosX => (Vec3::new(-h, max.x - min.x, 0.0), Plane::new(Vec3::X, max.x)),
            Axis::NegX => (Vec3::new(h, max.x - min.x, 0.0), Plane::new(Vec3::NEG_X, -min.x)),
            Axis::PosZ => (Vec3::new(0.0, max.z - min.z, -h), Plane::new(Vec3::Z, max.z)),
            Axis::NegZ => (Vec3::new(0.0, max.z - min.z, h), Plane::new(Vec3::NEG_Z, -min.z)),
        };
        // The slope passes through the low edge at the bottom.
        let low_point = match rises_toward {
            Axis::PosX => Vec3::new(min.x, min.y, min.z),
            Axis::NegX => Vec3::new(max.x, min.y, min.z),
            Axis::PosZ => Vec3::new(min.x, min.y, min.z),
            Axis::NegZ => Vec3::new(min.x, min.y, max.z),
        };
        let mut planes = vec![Plane::new(Vec3::NEG_Y, -min.y), back, Plane::from_point_normal(low_point, slope)];
        match rises_toward {
            Axis::PosX | Axis::NegX => {
                planes.push(Plane::new(Vec3::Z, max.z));
                planes.push(Plane::new(Vec3::NEG_Z, -min.z));
            }
            Axis::PosZ | Axis::NegZ => {
                planes.push(Plane::new(Vec3::X, max.x));
                planes.push(Plane::new(Vec3::NEG_X, -min.x));
            }
        }
        Self::from_planes(planes).expect("degenerate ramp")
    }

    /// Triangular prism filling the box `a..b` whose ridge runs along X
    /// (`along_x`) or Z at the top-center: a classic surf ramp. Make it taller
    /// than half its width for slopes steeper than 45°.
    pub fn ridge(a: Vec3, b: Vec3, along_x: bool) -> Self {
        let (min, max) = (a.min(b), a.max(b));
        let h = max.y - min.y;
        let mut planes = vec![Plane::new(Vec3::NEG_Y, -min.y)];
        if along_x {
            let half = (max.z - min.z) * 0.5;
            planes.push(Plane::from_point_normal(Vec3::new(min.x, min.y, max.z), Vec3::new(0.0, half, h)));
            planes.push(Plane::from_point_normal(Vec3::new(min.x, min.y, min.z), Vec3::new(0.0, half, -h)));
            planes.push(Plane::new(Vec3::X, max.x));
            planes.push(Plane::new(Vec3::NEG_X, -min.x));
        } else {
            let half = (max.x - min.x) * 0.5;
            planes.push(Plane::from_point_normal(Vec3::new(max.x, min.y, min.z), Vec3::new(h, half, 0.0)));
            planes.push(Plane::from_point_normal(Vec3::new(min.x, min.y, min.z), Vec3::new(-h, half, 0.0)));
            planes.push(Plane::new(Vec3::Z, max.z));
            planes.push(Plane::new(Vec3::NEG_Z, -min.z));
        }
        Self::from_planes(planes).expect("degenerate ridge")
    }

    /// Cut the four vertical edges of a box-shaped brush with 45° bevel
    /// planes, for collision only (it still renders square). A box sliding
    /// round a corner glides along the bevel instead of catching on the
    /// edge, which makes characters round corners smoothly. `cut` is how far
    /// the bevel sits in from the corner, measured along the diagonal; it is
    /// capped at a third of the brush's thinner side.
    pub fn with_corner_bevels(mut self, cut: f32) -> Self {
        let size = self.max - self.min;
        let cut = cut.min(size.x.min(size.z) / 3.0);
        if cut <= 0.0 {
            return self;
        }
        for (sx, sz) in [(1.0f32, 1.0f32), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let normal = Vec3::new(sx, 0.0, sz).normalize();
            let corner = Vec3::new(if sx > 0.0 { self.max.x } else { self.min.x }, 0.0, if sz > 0.0 { self.max.z } else { self.min.z });
            self.planes.push(Plane::new(normal, normal.dot(corner) - cut));
        }
        self
    }

    pub fn contains(&self, p: Vec3) -> bool {
        self.planes.iter().all(|pl| pl.distance(p) <= 0.0)
    }

    pub fn vertices(&self) -> Vec<Vec3> {
        polyhedron_vertices(&self.planes[..self.face_count])
    }

    /// Triangulated render mesh in world space with flat normals.
    pub fn mesh(&self) -> Mesh {
        let verts = self.vertices();
        let mut mesh = Mesh::default();
        for plane in &self.planes[..self.face_count] {
            let mut face: Vec<Vec3> = verts.iter().copied().filter(|v| plane.distance(*v).abs() < 1e-3).collect();
            if face.len() < 3 {
                continue;
            }
            let n = plane.normal;
            let c = face.iter().copied().sum::<Vec3>() / face.len() as f32;
            let u = n.any_orthonormal_vector();
            let v = n.cross(u);
            face.sort_by(|a, b| {
                let aa = (*a - c).dot(v).atan2((*a - c).dot(u));
                let bb = (*b - c).dot(v).atan2((*b - c).dot(u));
                aa.total_cmp(&bb)
            });
            let base = mesh.vertices.len() as u32;
            // Planar UVs from the dominant axis.
            let an = n.abs();
            for p in &face {
                let uv = if an.x >= an.y && an.x >= an.z {
                    Vec2::new(p.z, p.y)
                } else if an.y >= an.z {
                    Vec2::new(p.x, p.z)
                } else {
                    Vec2::new(p.x, p.y)
                };
                mesh.vertices.push(Vertex::new(*p, n, uv));
            }
            for i in 1..face.len() as u32 - 1 {
                mesh.indices.extend_from_slice(&[base, base + i, base + i + 1]);
            }
        }
        mesh
    }
}

fn polyhedron_vertices(planes: &[Plane]) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    let n = planes.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let (a, b, c) = (planes[i], planes[j], planes[k]);
                let det = a.normal.dot(b.normal.cross(c.normal));
                if det.abs() < 1e-6 {
                    continue;
                }
                let p = (b.normal.cross(c.normal) * a.dist
                    + c.normal.cross(a.normal) * b.dist
                    + a.normal.cross(b.normal) * c.dist)
                    / det;
                if planes.iter().all(|pl| pl.distance(p) <= 1e-3) && !out.iter().any(|q| q.distance_squared(p) < 1e-6) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Result of a sweep through the world.
#[derive(Debug, Clone, Copy)]
pub struct Trace {
    /// 0..1 portion of the move completed before hitting something.
    pub fraction: f32,
    pub end: Vec3,
    /// Surface normal of what was hit (zero if nothing was hit).
    pub normal: Vec3,
    /// The box started inside a brush.
    pub start_solid: bool,
    /// The box never left solid.
    pub all_solid: bool,
    /// Index of the brush that was hit.
    pub brush: Option<usize>,
}

impl Trace {
    pub fn hit(&self) -> bool {
        self.fraction < 1.0 || self.start_solid
    }
}

/// One brush pierced by a ray: where the ray enters and leaves it.
#[derive(Debug, Clone, Copy)]
pub struct RaySegment {
    pub brush: usize,
    /// Distance along the ray where it enters the brush.
    pub enter: f32,
    /// Distance along the ray where it exits the brush.
    pub exit: f32,
    /// Surface normal at the entry point.
    pub enter_normal: Vec3,
    /// Outward surface normal at the exit point.
    pub exit_normal: Vec3,
}

impl RaySegment {
    pub fn thickness(&self) -> f32 {
        self.exit - self.enter
    }
}

/// A set of static brushes that can be traced against.
#[derive(Debug, Clone, Default)]
pub struct CollisionWorld {
    pub brushes: Vec<Brush>,
}

impl CollisionWorld {
    pub fn new(brushes: Vec<Brush>) -> Self {
        Self { brushes }
    }

    /// Sweep a box with the given half extents from `start` to `end`
    /// (both box centers).
    pub fn trace_box(&self, start: Vec3, end: Vec3, half: Vec3) -> Trace {
        let mut trace =
            Trace { fraction: 1.0, end, normal: Vec3::ZERO, start_solid: false, all_solid: false, brush: None };
        let sweep_min = start.min(end) - half - Vec3::splat(DIST_EPSILON * 2.0);
        let sweep_max = start.max(end) + half + Vec3::splat(DIST_EPSILON * 2.0);
        for (index, brush) in self.brushes.iter().enumerate() {
            if brush.min.cmpgt(sweep_max).any() || brush.max.cmplt(sweep_min).any() {
                continue;
            }
            clip_to_brush(&mut trace, index, brush, start, end, half);
            if trace.all_solid {
                break;
            }
        }
        if trace.start_solid {
            trace.fraction = 0.0;
        }
        trace.end = start + (end - start) * trace.fraction;
        trace
    }

    /// Infinitely thin ray from `start` to `end`.
    pub fn trace_ray(&self, start: Vec3, end: Vec3) -> Trace {
        self.trace_box(start, end, Vec3::ZERO)
    }

    /// Every brush a ray passes through within `max_distance`, sorted by entry
    /// distance. Useful for bullet penetration ("wallbangs").
    pub fn ray_segments(&self, origin: Vec3, dir: Vec3, max_distance: f32) -> Vec<RaySegment> {
        let dir = dir.normalize_or_zero();
        let end = origin + dir * max_distance;
        let (lo, hi) = (origin.min(end), origin.max(end));
        let mut out = Vec::new();
        for (index, brush) in self.brushes.iter().enumerate() {
            if brush.min.cmpgt(hi).any() || brush.max.cmplt(lo).any() {
                continue;
            }
            let (mut enter, mut exit) = (0.0f32, max_distance);
            let (mut n_in, mut n_out) = (Vec3::ZERO, Vec3::ZERO);
            let mut inside = true;
            for plane in &brush.planes[..brush.face_count] {
                let denom = plane.normal.dot(dir);
                let dist = plane.distance(origin);
                if denom.abs() < 1e-8 {
                    if dist > 0.0 {
                        inside = false;
                        break;
                    }
                    continue;
                }
                let t = -dist / denom;
                if denom < 0.0 {
                    if t > enter {
                        enter = t;
                        n_in = plane.normal;
                    }
                } else if t < exit {
                    exit = t;
                    n_out = plane.normal;
                }
                if enter > exit {
                    inside = false;
                    break;
                }
            }
            if inside && enter <= exit {
                out.push(RaySegment { brush: index, enter, exit, enter_normal: n_in, exit_normal: n_out });
            }
        }
        out.sort_by(|a, b| a.enter.total_cmp(&b.enter));
        out
    }

    /// Does a box at `center` overlap any brush?
    pub fn box_overlaps(&self, center: Vec3, half: Vec3) -> bool {
        self.trace_box(center, center, half).start_solid
    }
}

fn clip_to_brush(trace: &mut Trace, index: usize, brush: &Brush, start: Vec3, end: Vec3, half: Vec3) {
    let mut enter = -1.0f32;
    let mut leave = 1.0f32;
    let mut clip_normal = Vec3::ZERO;
    let mut starts_out = false;
    let mut ends_out = false;

    for plane in &brush.planes {
        // Minkowski-expand the plane by the box.
        let dist = plane.dist + plane.normal.abs().dot(half);
        let d1 = plane.normal.dot(start) - dist;
        let d2 = plane.normal.dot(end) - dist;
        if d1 > 0.0 {
            starts_out = true;
        }
        if d2 > 0.0 {
            ends_out = true;
        }
        // Entirely in front of this plane: no collision with this brush.
        if d1 > 0.0 && (d2 >= DIST_EPSILON || d2 >= d1) {
            return;
        }
        if d1 <= 0.0 && d2 <= 0.0 {
            continue;
        }
        if d1 > d2 {
            let f = ((d1 - DIST_EPSILON) / (d1 - d2)).max(0.0);
            if f > enter {
                enter = f;
                clip_normal = plane.normal;
            }
        } else {
            let f = ((d1 + DIST_EPSILON) / (d1 - d2)).min(1.0);
            if f < leave {
                leave = f;
            }
        }
    }

    if !starts_out {
        trace.start_solid = true;
        trace.brush = Some(index);
        if !ends_out {
            trace.all_solid = true;
        }
        return;
    }
    if enter < leave && enter > -1.0 && enter < trace.fraction {
        trace.fraction = enter.max(0.0);
        trace.normal = clip_normal;
        trace.brush = Some(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beveled_corners_deflect_instead_of_stopping() {
        // Moving straight at a wall's end, just inside its edge: a square
        // corner stops the box dead; a beveled one pushes it round.
        let square = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(-0.2, 0.0, -3.0), Vec3::new(0.2, 2.0, 0.0))]);
        let beveled = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(-0.2, 0.0, -3.0), Vec3::new(0.2, 2.0, 0.0)).with_corner_bevels(0.12)]);
        let half = Vec3::new(0.3, 0.8, 0.3);
        let (start, end) = (Vec3::new(0.45, 1.0, 1.0), Vec3::new(0.45, 1.0, -1.0));
        let a = square.trace_box(start, end, half);
        let b = beveled.trace_box(start, end, half);
        assert_eq!(a.normal, Vec3::Z, "the square end face blocks head-on");
        assert!(b.normal.x > 0.5 && b.normal.z > 0.5, "the bevel turns the box aside: {:?}", b.normal);
        // Rendering still uses the six real faces.
        assert_eq!(Brush::cuboid(Vec3::ZERO, Vec3::ONE).with_corner_bevels(0.1).vertices().len(), 8);
    }

    #[test]
    fn ray_hits_box_top() {
        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 0.0, 1.0))]);
        let t = world.trace_ray(Vec3::new(0.0, 5.0, 0.0), Vec3::new(0.0, -5.0, 0.0));
        assert!((t.end.y - 0.0).abs() < 0.01, "{t:?}");
        assert_eq!(t.normal, Vec3::Y);
        assert!(!world.trace_ray(Vec3::new(3.0, 5.0, 0.0), Vec3::new(3.0, -5.0, 0.0)).hit());
    }

    #[test]
    fn box_sweep_stops_short_of_wall() {
        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::new(2.0, 0.0, -5.0), Vec3::new(3.0, 5.0, 5.0))]);
        let t = world.trace_box(Vec3::new(0.0, 1.0, 0.0), Vec3::new(5.0, 1.0, 0.0), Vec3::splat(0.5));
        assert!((t.end.x - 1.5).abs() < 0.01, "{t:?}");
        assert_eq!(t.normal, Vec3::NEG_X);
    }

    #[test]
    fn ray_segments_report_thickness() {
        let world = CollisionWorld::new(vec![
            Brush::cuboid(Vec3::new(2.0, -1.0, -1.0), Vec3::new(2.3, 1.0, 1.0)),
            Brush::cuboid(Vec3::new(5.0, -1.0, -1.0), Vec3::new(6.0, 1.0, 1.0)),
            Brush::cuboid(Vec3::new(5.0, 5.0, -1.0), Vec3::new(6.0, 6.0, 1.0)),
        ]);
        let segs = world.ray_segments(Vec3::ZERO, Vec3::X, 100.0);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].enter - 2.0).abs() < 1e-5 && (segs[0].thickness() - 0.3).abs() < 1e-5);
        assert_eq!(segs[0].enter_normal, Vec3::NEG_X);
        assert_eq!(segs[1].exit_normal, Vec3::X);
        assert!((segs[1].enter - 5.0).abs() < 1e-5);
        assert_eq!(world.ray_segments(Vec3::ZERO, Vec3::X, 3.0).len(), 1);
    }

    #[test]
    fn start_solid_is_reported() {
        let world = CollisionWorld::new(vec![Brush::cuboid(Vec3::ZERO, Vec3::ONE)]);
        assert!(world.box_overlaps(Vec3::splat(0.5), Vec3::splat(0.1)));
        assert!(!world.box_overlaps(Vec3::splat(3.0), Vec3::splat(0.1)));
    }

    #[test]
    fn ramp_slope_normal_and_mesh() {
        let ramp = Brush::ramp(Vec3::ZERO, Vec3::new(4.0, 2.0, 2.0), Axis::PosX);
        assert_eq!(ramp.vertices().len(), 6);
        let world = CollisionWorld::new(vec![ramp.clone()]);
        let t = world.trace_ray(Vec3::new(2.0, 5.0, 1.0), Vec3::new(2.0, -1.0, 1.0));
        assert!((t.end.y - 1.0).abs() < 0.01, "{t:?}");
        assert!(t.normal.y > 0.8 && t.normal.x < 0.0);
        let mesh = ramp.mesh();
        assert_eq!(mesh.indices.len(), 8 * 3); // 3 quads + 2 triangles
        // Outward winding.
        for tri in mesh.indices.chunks(3) {
            let p: Vec<Vec3> = tri.iter().map(|&i| Vec3::from(mesh.vertices[i as usize].position)).collect();
            let n = Vec3::from(mesh.vertices[tri[0] as usize].normal);
            assert!((p[1] - p[0]).cross(p[2] - p[0]).dot(n) > 0.0);
        }
    }

    #[test]
    fn ridge_is_steep_prism() {
        let r = Brush::ridge(Vec3::new(0.0, 0.0, -5.0), Vec3::new(20.0, 6.0, 5.0), true);
        assert_eq!(r.vertices().len(), 6);
        let world = CollisionWorld::new(vec![r]);
        let t = world.trace_ray(Vec3::new(10.0, 3.0, 10.0), Vec3::new(10.0, 3.0, 0.0));
        assert!(t.hit() && t.normal.y > 0.0 && t.normal.y < 0.7, "{t:?}");
    }
}
