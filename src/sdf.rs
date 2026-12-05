//! Signed-distance sculpting: build organic models from simple shapes that
//! melt into each other (smooth unions), carve with others (smooth
//! subtraction), paint colors onto the surface, roughen surfaces with noise,
//! then turn the result into a smooth triangle mesh.
//!
//! ```
//! use rust_engine::sdf::{Sculpt, Shape};
//! use rust_engine::glam::{Vec3, Vec4};
//! let mut s = Sculpt::new();
//! let skin = Vec4::new(0.8, 0.6, 0.5, 1.0);
//! s.add(Shape::ellipsoid(Vec3::new(0.09, 0.11, 0.1)), skin).at(Vec3::new(0.0, 0.2, 0.0));
//! s.add(Shape::capsule(Vec3::ZERO, Vec3::new(0.0, 0.1, 0.0), 0.05, 0.045), skin).blend(0.03);
//! s.subtract(Shape::sphere(0.02)).at(Vec3::new(0.03, 0.22, -0.09)).blend(0.01);
//! let mesh = s.mesh(0.01);
//! assert!(mesh.indices.len() > 300);
//! ```
//!
//! Meshing uses surface nets on a grid of `cell`-sized voxels: empty space is
//! skipped block by block and the work is spread over all CPU cores. Shapes
//! too small for the grid can go into [`Sculpt::detail`] as ordinary
//! triangles.

use crate::mesh::{Mesh, Vertex};
use glam::{Quat, Vec2, Vec3, Vec4};
use std::collections::HashMap;

/// A primitive shape, in its own local space (before position, rotation and
/// scale are applied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Sphere { radius: f32 },
    Ellipsoid { radii: Vec3 },
    /// A tapered capsule from `a` (radius `ra`) to `b` (radius `rb`).
    Capsule { a: Vec3, b: Vec3, ra: f32, rb: f32 },
    /// A box with half extents `half`, edges rounded by `radius`.
    Box { half: Vec3, radius: f32 },
    /// An upright (Y) cylinder or cone frustum, edges rounded by `rounding`.
    Cylinder { half_height: f32, bottom: f32, top: f32, rounding: f32 },
    /// A ring around the Y axis.
    Torus { major: f32, minor: f32 },
}

impl Shape {
    pub fn sphere(radius: f32) -> Self {
        Shape::Sphere { radius }
    }
    pub fn ellipsoid(radii: Vec3) -> Self {
        Shape::Ellipsoid { radii }
    }
    pub fn capsule(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Self {
        Shape::Capsule { a, b, ra, rb }
    }
    /// A box of full size `size` with rounded edges.
    pub fn rounded_box(size: Vec3, radius: f32) -> Self {
        Shape::Box { half: size * 0.5, radius: radius.min(size.min_element() * 0.5) }
    }
    /// A frustum `height` tall centered on the origin.
    pub fn cylinder(height: f32, bottom: f32, top: f32, rounding: f32) -> Self {
        Shape::Cylinder { half_height: height * 0.5, bottom, top, rounding: rounding.min(height * 0.5).min(bottom.max(top)) }
    }
    pub fn torus(major: f32, minor: f32) -> Self {
        Shape::Torus { major, minor }
    }

    /// Signed distance from `p` (local space).
    pub fn distance(&self, p: Vec3) -> f32 {
        match *self {
            Shape::Sphere { radius } => p.length() - radius,
            Shape::Ellipsoid { radii } => {
                let k0 = (p / radii).length();
                let k1 = (p / (radii * radii)).length();
                if k1 < 1e-9 {
                    -radii.min_element()
                } else {
                    k0 * (k0 - 1.0) / k1
                }
            }
            Shape::Capsule { a, b, ra, rb } => round_cone(p, a, b, ra, rb),
            Shape::Box { half, radius } => {
                let q = p.abs() - (half - Vec3::splat(radius));
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - radius
            }
            Shape::Cylinder { half_height, bottom, top, rounding } => {
                let r = rounding;
                capped_cone(p, (half_height - r).max(1e-4), (bottom - r).max(1e-4), (top - r).max(1e-4)) - r
            }
            Shape::Torus { major, minor } => Vec2::new(Vec2::new(p.x, p.z).length() - major, p.y).length() - minor,
        }
    }

    /// Local-space bounding box.
    fn bounds(&self) -> (Vec3, Vec3) {
        match *self {
            Shape::Sphere { radius } => (Vec3::splat(-radius), Vec3::splat(radius)),
            Shape::Ellipsoid { radii } => (-radii, radii),
            Shape::Capsule { a, b, ra, rb } => (
                (a - Vec3::splat(ra)).min(b - Vec3::splat(rb)),
                (a + Vec3::splat(ra)).max(b + Vec3::splat(rb)),
            ),
            Shape::Box { half, .. } => (-half, half),
            Shape::Cylinder { half_height, bottom, top, .. } => {
                let r = bottom.max(top);
                (Vec3::new(-r, -half_height, -r), Vec3::new(r, half_height, r))
            }
            Shape::Torus { major, minor } => {
                let r = major + minor;
                (Vec3::new(-r, -minor, -r), Vec3::new(r, minor, r))
            }
        }
    }
}

fn round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f32, r2: f32) -> f32 {
    let ba = b - a;
    let l2 = ba.dot(ba);
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    if l2 < 1e-10 || a2 <= 1e-10 {
        // Degenerate: one end swallows the other.
        return if r1 >= r2 { (p - a).length() - r1 } else { (p - b).length() - r2 };
    }
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let xv = pa * l2 - ba * y;
    let x2 = xv.dot(xv);
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

fn capped_cone(p: Vec3, h: f32, r1: f32, r2: f32) -> f32 {
    let q = Vec2::new(Vec2::new(p.x, p.z).length(), p.y);
    let k1 = Vec2::new(r2, h);
    let k2 = Vec2::new(r2 - r1, 2.0 * h);
    let ca = Vec2::new(q.x - q.x.min(if q.y < 0.0 { r1 } else { r2 }), q.y.abs() - h);
    let cb = q - k1 + k2 * ((k1 - q).dot(k2) / k2.dot(k2)).clamp(0.0, 1.0);
    let s = if cb.x < 0.0 && ca.y < 0.0 { -1.0 } else { 1.0 };
    s * ca.dot(ca).min(cb.dot(cb)).sqrt()
}

/// How a shape combines with everything added before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Add material (smooth union).
    Add,
    /// Carve material away (smooth subtraction).
    Subtract,
    /// Keep only the part inside the shape.
    Intersect,
    /// Change the color inside the shape without changing the surface.
    Paint,
}

/// One shape in a [`Sculpt`], with its placement and options.
#[derive(Debug, Clone, Copy)]
pub struct Primitive {
    pub shape: Shape,
    pub op: Op,
    /// Color it adds or paints; `None` keeps the existing color (carving).
    pub color: Option<Vec4>,
    pub position: Vec3,
    pub rotation: Quat,
    /// Non-uniform scale in local space.
    pub scale: Vec3,
    /// Smoothing radius where it meets earlier shapes (0 = hard edge). For
    /// paint, the width of the soft color edge.
    pub blend: f32,
    /// Bumps added to the surface: height in meters and size (bumps per
    /// meter).
    pub noise: (f32, f32),
}

impl Primitive {
    #[inline]
    fn local_distance(&self, p: Vec3) -> f32 {
        let local = self.rotation.inverse() * (p - self.position) / self.scale;
        let mut d = self.shape.distance(local) * self.scale.min_element();
        if self.noise.0 > 0.0 {
            d -= self.noise.0 * fbm(p * self.noise.1);
        }
        d
    }

    fn world_bounds(&self) -> (Vec3, Vec3) {
        let (lo, hi) = self.shape.bounds();
        let (lo, hi) = (lo * self.scale, hi * self.scale);
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for i in 0..8 {
            let c = Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            );
            let w = self.rotation * c + self.position;
            min = min.min(w);
            max = max.max(w);
        }
        let pad = Vec3::splat(self.blend + self.noise.0);
        (min - pad, max + pad)
    }
}

/// Chained settings for the shape just added.
pub struct PrimitiveRef<'a>(&'a mut Primitive);

impl PrimitiveRef<'_> {
    pub fn at(self, position: Vec3) -> Self {
        self.0.position = position;
        self
    }
    pub fn rotated(self, rotation: Quat) -> Self {
        self.0.rotation = rotation;
        self
    }
    pub fn scaled(self, scale: Vec3) -> Self {
        self.0.scale = scale.max(Vec3::splat(1e-4));
        self
    }
    pub fn blend(self, radius: f32) -> Self {
        self.0.blend = radius.max(0.0);
        self
    }
    pub fn noise(self, height: f32, frequency: f32) -> Self {
        self.0.noise = (height.max(0.0), frequency);
        self
    }
    /// Color of the cut surface (carving only).
    pub fn color(self, color: Vec4) -> Self {
        self.0.color = Some(color);
        self
    }
}

/// A model made of shapes; see the [module docs](self).
#[derive(Debug, Clone, Default)]
pub struct Sculpt {
    pub shapes: Vec<Primitive>,
    /// Ordinary triangles merged into the mesh (details too small for the
    /// voxel grid: eyes, rivets, threads).
    pub detail: Mesh,
    /// Blend radius given to shapes added from now on.
    pub default_blend: f32,
}

/// One block's sampled grid: block index, the shapes touching it, and the distances.
type BlockSamples = (usize, Vec<u32>, Vec<f32>);

impl Sculpt {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, shape: Shape, op: Op, color: Option<Vec4>) -> PrimitiveRef<'_> {
        self.shapes.push(Primitive {
            shape,
            op,
            color,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            blend: if op == Op::Paint { 0.0 } else { self.default_blend },
            noise: (0.0, 1.0),
        });
        PrimitiveRef(self.shapes.last_mut().unwrap())
    }

    /// Add material in `color`.
    pub fn add(&mut self, shape: Shape, color: Vec4) -> PrimitiveRef<'_> {
        self.push(shape, Op::Add, Some(color))
    }
    /// Carve material away.
    pub fn subtract(&mut self, shape: Shape) -> PrimitiveRef<'_> {
        self.push(shape, Op::Subtract, None)
    }
    /// Keep only what lies inside `shape`.
    pub fn intersect(&mut self, shape: Shape) -> PrimitiveRef<'_> {
        self.push(shape, Op::Intersect, None)
    }
    /// Paint `color` onto the surface inside `shape`.
    pub fn paint(&mut self, shape: Shape, color: Vec4) -> PrimitiveRef<'_> {
        self.push(shape, Op::Paint, Some(color))
    }

    /// Append another sculpt's shapes and details.
    pub fn merge(&mut self, other: &Sculpt) {
        self.shapes.extend_from_slice(&other.shapes);
        self.detail.append(&other.detail, glam::Mat4::IDENTITY, Vec4::ONE);
    }

    /// Signed distance at `p` (negative inside).
    pub fn distance(&self, p: Vec3) -> f32 {
        let all: Vec<u32> = (0..self.shapes.len() as u32).collect();
        self.eval(p, &all, false).0
    }

    /// Distance and (when `with_color`) color at `p`, using only the shapes
    /// listed in `subset`.
    fn eval(&self, p: Vec3, subset: &[u32], with_color: bool) -> (f32, Vec4) {
        let mut d = f32::MAX;
        let mut color = Vec4::ONE;
        let mut first = true;
        for &i in subset {
            let s = &self.shapes[i as usize];
            let di = s.local_distance(p);
            match s.op {
                Op::Add => {
                    if first {
                        d = di;
                        color = s.color.unwrap_or(Vec4::ONE);
                        first = false;
                        continue;
                    }
                    let k = s.blend;
                    if k > 0.0 {
                        let h = (0.5 + 0.5 * (di - d) / k).clamp(0.0, 1.0);
                        // h = 1 keeps the old surface, 0 takes the new one.
                        d = di + (d - di) * h - k * h * (1.0 - h);
                        if with_color {
                            color = s.color.unwrap_or(color).lerp(color, h);
                        }
                    } else if di < d {
                        d = di;
                        color = s.color.unwrap_or(color);
                    }
                }
                Op::Subtract | Op::Intersect => {
                    if first {
                        continue;
                    }
                    let b = if s.op == Op::Subtract { -di } else { di };
                    let k = s.blend;
                    if k > 0.0 {
                        let h = (0.5 - 0.5 * (b - d) / k).clamp(0.0, 1.0);
                        // h = 1 keeps the old surface, 0 takes the cut.
                        d = b + (d - b) * h + k * h * (1.0 - h);
                        if with_color {
                            if let Some(c) = s.color {
                                color = c.lerp(color, h);
                            }
                        }
                    } else if b > d {
                        d = b;
                        if let Some(c) = s.color {
                            color = c;
                        }
                    }
                }
                Op::Paint => {
                    if with_color {
                        let w = s.blend.max(1e-5);
                        let t = (0.5 - di / (2.0 * w)).clamp(0.0, 1.0);
                        color = color.lerp(s.color.unwrap_or(color), t);
                    }
                }
            }
        }
        (d, color)
    }

    /// Mesh the sculpt with voxels of size `cell` (meters). Smaller cells
    /// give finer detail and more triangles.
    pub fn mesh(&self, cell: f32) -> Mesh {
        let mut out = self.mesh_surface(cell.max(1e-4));
        out.append(&self.detail, glam::Mat4::IDENTITY, Vec4::ONE);
        out
    }

    fn mesh_surface(&self, cell: f32) -> Mesh {
        let bounds: Vec<(Vec3, Vec3)> = self.shapes.iter().map(|s| s.world_bounds()).collect();
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (s, b) in self.shapes.iter().zip(&bounds) {
            if s.op == Op::Add {
                lo = lo.min(b.0);
                hi = hi.max(b.1);
            }
        }
        if lo.x > hi.x {
            return Mesh::default();
        }
        lo -= Vec3::splat(cell * 2.0);
        hi += Vec3::splat(cell * 2.0);
        let n = ((hi - lo) / cell).ceil().as_uvec3() + glam::UVec3::ONE;
        let (nx, ny, nz) = (n.x as usize, n.y as usize, n.z as usize);
        let corner = |i: usize, j: usize, k: usize| lo + Vec3::new(i as f32, j as f32, k as f32) * cell;

        // Blocks of corners: each knows which shapes can matter inside it.
        const B: usize = 8;
        let (bx, by, bz) = (nx.div_ceil(B), ny.div_ceil(B), nz.div_ceil(B));
        let margin = cell * 2.5;
        let max_noise = self.shapes.iter().map(|s| s.noise.0).fold(0.0, f32::max);
        let block_shapes = |b: usize| -> Vec<u32> {
            let (i, j, k) = (b % bx, (b / bx) % by, b / (bx * by));
            let bmin = corner(i * B, j * B, k * B) - Vec3::splat(margin);
            let bmax = corner((i + 1) * B, (j + 1) * B, (k + 1) * B) + Vec3::splat(margin);
            let mut list = Vec::new();
            let mut any_add = false;
            for (idx, (s, b)) in self.shapes.iter().zip(&bounds).enumerate() {
                let overlaps = b.0.cmple(bmax).all() && b.1.cmpge(bmin).all();
                if overlaps || s.op == Op::Intersect {
                    any_add |= overlaps && s.op == Op::Add;
                    list.push(idx as u32);
                }
            }
            if !any_add {
                list.clear();
            }
            list
        };
        let nblocks = bx * by * bz;
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
        let far = cell * 4.0;

        // Distances at every grid corner.
        let mut field = vec![far; nx * ny * nz];
        let mut lists: Vec<Vec<u32>> = vec![Vec::new(); nblocks];
        {
            let results: Vec<Vec<BlockSamples>> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..threads)
                    .map(|t| {
                        let block_shapes = &block_shapes;
                        scope.spawn(move || {
                            let mut out = Vec::new();
                            for b in (t..nblocks).step_by(threads) {
                                let list = block_shapes(b);
                                if list.is_empty() {
                                    out.push((b, list, Vec::new()));
                                    continue;
                                }
                                let (i, j, k) = (b % bx, (b / bx) % by, b / (bx * by));
                                let (i0, j0, k0) = (i * B, j * B, k * B);
                                let (i1, j1, k1) = ((i0 + B).min(nx), (j0 + B).min(ny), (k0 + B).min(nz));
                                // Whole block far from any surface: one sign.
                                let center = (corner(i0, j0, k0) + corner(i1, j1, k1)) * 0.5;
                                let half_diag = (corner(i1, j1, k1) - corner(i0, j0, k0)).length() * 0.5;
                                let dc = self.eval(center, &list, false).0;
                                if dc.abs() > half_diag * 1.3 + max_noise + cell {
                                    let v = if dc > 0.0 { far } else { -far };
                                    out.push((b, list, vec![v]));
                                    continue;
                                }
                                let mut vals = Vec::with_capacity((i1 - i0) * (j1 - j0) * (k1 - k0));
                                for kk in k0..k1 {
                                    for jj in j0..j1 {
                                        for ii in i0..i1 {
                                            vals.push(self.eval(corner(ii, jj, kk), &list, false).0);
                                        }
                                    }
                                }
                                out.push((b, list, vals));
                            }
                            out
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for (b, list, vals) in results.into_iter().flatten() {
                let (i, j, k) = (b % bx, (b / bx) % by, b / (bx * by));
                let (i0, j0, k0) = (i * B, j * B, k * B);
                let (i1, j1, k1) = ((i0 + B).min(nx), (j0 + B).min(ny), (k0 + B).min(nz));
                if !vals.is_empty() {
                    let mut it = 0;
                    for kk in k0..k1 {
                        for jj in j0..j1 {
                            for ii in i0..i1 {
                                field[ii + nx * (jj + ny * kk)] = if vals.len() == 1 { vals[0] } else { vals[it] };
                                it += 1;
                            }
                        }
                    }
                }
                lists[b] = list;
            }
        }
        let f = |i: usize, j: usize, k: usize| field[i + nx * (j + ny * k)];

        // One vertex per cell that the surface passes through.
        let mut cell_vertex: HashMap<usize, u32> = HashMap::new();
        let mut positions: Vec<(Vec3, usize)> = Vec::new();
        const EDGES: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
        for k in 0..nz - 1 {
            for j in 0..ny - 1 {
                for i in 0..nx - 1 {
                    let mut v = [0.0f32; 8];
                    let mut inside = 0;
                    for (c, val) in v.iter_mut().enumerate() {
                        *val = f(i + (c & 1), j + ((c >> 1) & 1), k + ((c >> 2) & 1));
                        if *val < 0.0 {
                            inside += 1;
                        }
                    }
                    if inside == 0 || inside == 8 {
                        continue;
                    }
                    let mut sum = Vec3::ZERO;
                    let mut count = 0.0;
                    for (a, b) in EDGES {
                        if (v[a] < 0.0) != (v[b] < 0.0) {
                            let t = v[a] / (v[a] - v[b]);
                            let pa = Vec3::new((a & 1) as f32, ((a >> 1) & 1) as f32, ((a >> 2) & 1) as f32);
                            let pb = Vec3::new((b & 1) as f32, ((b >> 1) & 1) as f32, ((b >> 2) & 1) as f32);
                            sum += pa + (pb - pa) * t;
                            count += 1.0;
                        }
                    }
                    let p = corner(i, j, k) + sum / count * cell;
                    let block = (i / B) + bx * ((j / B) + by * (k / B));
                    cell_vertex.insert(i + nx * (j + ny * k), positions.len() as u32);
                    positions.push((p, block));
                }
            }
        }

        // Snap each vertex onto the surface, then take its normal and color.
        let eps = cell * 0.35;
        let mut vertices = vec![Vertex::new(Vec3::ZERO, Vec3::Y, Vec2::ZERO); positions.len()];
        std::thread::scope(|scope| {
            let chunk = positions.len().div_ceil(threads).max(1);
            for (slot, src) in vertices.chunks_mut(chunk).zip(positions.chunks(chunk)) {
                let lists = &lists;
                scope.spawn(move || {
                    for (out, &(p, block)) in slot.iter_mut().zip(src) {
                        let list = &lists[block];
                        let grad = |p: Vec3| {
                            let dx = Vec3::X * eps;
                            let dy = Vec3::Y * eps;
                            let dz = Vec3::Z * eps;
                            Vec3::new(
                                self.eval(p + dx, list, false).0 - self.eval(p - dx, list, false).0,
                                self.eval(p + dy, list, false).0 - self.eval(p - dy, list, false).0,
                                self.eval(p + dz, list, false).0 - self.eval(p - dz, list, false).0,
                            )
                            .normalize_or_zero()
                        };
                        let g = grad(p);
                        let d = self.eval(p, list, false).0;
                        let mut q = p - g * d;
                        // Stay inside the cell neighbourhood (keeps creases tidy).
                        if q.distance(p) > cell {
                            q = p;
                        }
                        let n = grad(q);
                        let (_, color) = self.eval(q, list, true);
                        *out = Vertex::new(q, if n == Vec3::ZERO { Vec3::Y } else { n }, Vec2::ZERO).with_color(color);
                    }
                });
            }
        });

        // A quad around every grid edge the surface crosses.
        let mut indices = Vec::new();
        let id = |i: usize, j: usize, k: usize| cell_vertex.get(&(i + nx * (j + ny * k))).copied();
        let mut quad = |q: [Option<u32>; 4], outward: Vec3| {
            let [Some(a), Some(b), Some(c), Some(d)] = q else { return };
            let p = |x: u32| Vec3::from(vertices[x as usize].position);
            // Split along the shorter diagonal.
            let (t1, t2) = if p(a).distance(p(c)) < p(b).distance(p(d)) { ([a, b, c], [a, c, d]) } else { ([a, b, d], [b, c, d]) };
            for t in [t1, t2] {
                let nrm = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                if nrm.dot(outward) >= 0.0 {
                    indices.extend_from_slice(&t);
                } else {
                    indices.extend_from_slice(&[t[0], t[2], t[1]]);
                }
            }
        };
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let v0 = f(i, j, k);
                    let s0 = v0 < 0.0;
                    // Outward points from the inside corner to the outside one.
                    if i + 1 < nx && j > 0 && k > 0 && s0 != (f(i + 1, j, k) < 0.0) {
                        let out = if s0 { Vec3::X } else { -Vec3::X };
                        quad([id(i, j - 1, k - 1), id(i, j, k - 1), id(i, j, k), id(i, j - 1, k)], out);
                    }
                    if j + 1 < ny && i > 0 && k > 0 && s0 != (f(i, j + 1, k) < 0.0) {
                        let out = if s0 { Vec3::Y } else { -Vec3::Y };
                        quad([id(i - 1, j, k - 1), id(i, j, k - 1), id(i, j, k), id(i - 1, j, k)], out);
                    }
                    if k + 1 < nz && i > 0 && j > 0 && s0 != (f(i, j, k + 1) < 0.0) {
                        let out = if s0 { Vec3::Z } else { -Vec3::Z };
                        quad([id(i - 1, j - 1, k), id(i, j - 1, k), id(i, j, k), id(i - 1, j, k)], out);
                    }
                }
            }
        }
        Mesh { vertices, indices }
    }
}

fn hash3(i: i32, j: i32, k: i32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x8da6b343) ^ (j as u32).wrapping_mul(0xd8163841) ^ (k as u32).wrapping_mul(0xcb1ab31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= h >> 15;
    (h & 0xffffff) as f32 / 0xffffff as f32
}

/// Smooth 3D value noise in -1..1.
pub fn noise3(p: Vec3) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let c = |a: i32, b: i32, c: i32| hash3(x + a, y + b, z + c);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let v = lerp(
        lerp(lerp(c(0, 0, 0), c(1, 0, 0), u.x), lerp(c(0, 1, 0), c(1, 1, 0), u.x), u.y),
        lerp(lerp(c(0, 0, 1), c(1, 0, 1), u.x), lerp(c(0, 1, 1), c(1, 1, 1), u.x), u.y),
        u.z,
    );
    v * 2.0 - 1.0
}

/// Three octaves of [`noise3`], roughly -1..1.
pub fn fbm(p: Vec3) -> f32 {
    noise3(p) * 0.57 + noise3(p * 2.03 + Vec3::splat(17.1)) * 0.29 + noise3(p * 4.01 + Vec3::splat(31.7)) * 0.14
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(m: &Mesh) -> bool {
        // Every edge used by exactly two triangles, in opposite directions.
        let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
        for t in m.indices.chunks_exact(3) {
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry(e).or_default() += 1;
                *edges.entry((e.1, e.0)).or_default() -= 1;
            }
        }
        edges.values().all(|&v| v == 0)
    }

    #[test]
    fn sphere_mesh_is_round_closed_and_faces_out() {
        let mut s = Sculpt::new();
        s.add(Shape::sphere(0.5), Vec4::ONE);
        let m = s.mesh(0.05);
        assert!(m.indices.len() > 1000);
        assert!(closed(&m));
        for v in &m.vertices {
            let p = Vec3::from(v.position);
            assert!((p.length() - 0.5).abs() < 0.01, "{p}");
            assert!(Vec3::from(v.normal).dot(p.normalize()) > 0.95);
        }
        for t in m.indices.chunks_exact(3) {
            let p = |i: u32| Vec3::from(m.vertices[i as usize].position);
            let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
            assert!(n.dot(p(t[0])) > 0.0, "inward triangle");
        }
    }

    #[test]
    fn smooth_union_fills_the_gap_and_blends_colors() {
        let red = Vec4::new(1.0, 0.0, 0.0, 1.0);
        let blue = Vec4::new(0.0, 0.0, 1.0, 1.0);
        let mut s = Sculpt::new();
        s.add(Shape::sphere(0.3), red).at(Vec3::new(-0.3, 0.0, 0.0));
        s.add(Shape::sphere(0.3), blue).at(Vec3::new(0.3, 0.0, 0.0)).blend(0.2);
        // The waist between the spheres is filled in.
        assert!(s.distance(Vec3::new(0.0, 0.15, 0.0)) < 0.0);
        let m = s.mesh(0.03);
        let mid = m.vertices.iter().filter(|v| Vec3::from(v.position).x.abs() < 0.02).collect::<Vec<_>>();
        assert!(!mid.is_empty());
        for v in mid {
            assert!(v.color[0] > 0.2 && v.color[2] > 0.2, "{:?}", v.color);
        }
    }

    #[test]
    fn subtract_carves_and_paint_only_colors() {
        let mut s = Sculpt::new();
        s.add(Shape::rounded_box(Vec3::splat(1.0), 0.1), Vec4::ONE);
        s.subtract(Shape::sphere(0.3)).at(Vec3::new(0.0, 0.5, 0.0)).color(Vec4::new(0.0, 0.0, 0.0, 1.0));
        s.paint(Shape::sphere(0.3), Vec4::new(1.0, 0.0, 0.0, 1.0)).at(Vec3::new(0.5, 0.0, 0.0));
        assert!(s.distance(Vec3::new(0.0, 0.4, 0.0)) > 0.0, "carved");
        assert!((s.distance(Vec3::new(0.5, 0.0, 0.0))).abs() < 1e-4, "painting leaves the surface alone");
        let m = s.mesh(0.04);
        assert!(closed(&m));
        let near = |c: Vec3| m.vertices.iter().min_by(|a, b| Vec3::from(a.position).distance(c).total_cmp(&Vec3::from(b.position).distance(c))).unwrap().color;
        assert!(near(Vec3::new(0.0, 0.2, 0.0))[0] < 0.1, "cut surface takes the carving color");
        let red = near(Vec3::new(0.5, 0.0, 0.0));
        assert!(red[0] > 0.9 && red[1] < 0.1);
    }

    #[test]
    fn shapes_match_their_sizes() {
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        assert!((Shape::ellipsoid(p(1.0, 2.0, 3.0)).distance(p(0.0, 2.5, 0.0)) - 0.5).abs() < 0.05);
        assert!((Shape::capsule(p(0.0, 0.0, 0.0), p(0.0, 1.0, 0.0), 0.2, 0.1).distance(p(0.5, 0.0, 0.0)) - 0.3).abs() < 0.02);
        assert!((Shape::rounded_box(p(2.0, 2.0, 2.0), 0.2).distance(p(1.5, 0.0, 0.0)) - 0.5).abs() < 1e-4);
        assert!((Shape::cylinder(2.0, 0.5, 0.5, 0.0).distance(p(0.0, 1.5, 0.0)) - 0.5).abs() < 1e-3);
        assert!((Shape::torus(1.0, 0.2).distance(p(1.0, 0.0, 0.0)) + 0.2).abs() < 1e-4);
    }

    #[test]
    fn noise_roughens_the_surface() {
        let mut s = Sculpt::new();
        s.add(Shape::sphere(0.5), Vec4::ONE).noise(0.05, 8.0);
        let m = s.mesh(0.025);
        let radii: Vec<f32> = m.vertices.iter().map(|v| Vec3::from(v.position).length()).collect();
        let spread = radii.iter().cloned().fold(0.0, f32::max) - radii.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread > 0.03, "{spread}");
    }

    #[test]
    fn far_apart_shapes_mesh_quickly() {
        // Empty space between shapes is skipped block by block.
        let mut s = Sculpt::new();
        for k in 0..20 {
            s.add(Shape::sphere(0.1), Vec4::ONE).at(Vec3::new(k as f32 * 1.5, 0.0, 0.0));
        }
        let t = std::time::Instant::now();
        let m = s.mesh(0.01);
        assert!(m.indices.len() > 20 * 1000);
        assert!(t.elapsed().as_secs_f32() < 20.0);
    }
}
