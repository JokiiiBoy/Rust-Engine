use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use std::f32::consts::PI;
use std::path::Path;

/// A single mesh vertex.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Linear RGBA, multiplied with the material's base color.
    pub color: [f32; 4],
}

impl Vertex {
    /// A white vertex.
    pub fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self { position: position.into(), normal: normal.into(), uv: uv.into(), color: [1.0; 4] }
    }

    pub fn with_color(mut self, color: Vec4) -> Self {
        self.color = color.into();
        self
    }
}

/// sRGB (0..1) to a linear RGBA vertex color.
pub fn srgb(r: f32, g: f32, b: f32) -> Vec4 {
    fn lin(c: f32) -> f32 {
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }
    Vec4::new(lin(r), lin(g), lin(b), 1.0)
}

/// A vertex color that also picks a surface detail pattern, for materials
/// using [`crate::components::Detail::PerVertex`] (stored in the alpha).
pub fn with_detail(color: Vec4, detail: crate::components::Detail) -> Vec4 {
    Vec4::new(color.x, color.y, color.z, detail as u32 as f32 / 10.0)
}

/// CPU-side triangle mesh (counter-clockwise front faces).
///
/// Built-in primitives are unit sized: the cube spans -0.5..0.5, the sphere
/// has radius 0.5, so they match [`crate::physics::Collider::cube`] and
/// [`crate::physics::Collider::sphere`] defaults.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Terrain: a `size_x` by `size_z` grid centered on the origin with
    /// `cells` quads along its longer side, raised to `height(x, z)`. UVs are
    /// world meters; normals follow the slopes.
    pub fn heightfield(size_x: f32, size_z: f32, cells: u32, height: impl Fn(f32, f32) -> f32) -> Self {
        let step = size_x.max(size_z) / cells.max(1) as f32;
        let nx = (size_x / step).ceil().max(1.0) as u32;
        let nz = (size_z / step).ceil().max(1.0) as u32;
        let (dx, dz) = (size_x / nx as f32, size_z / nz as f32);
        let mut m = Mesh::default();
        let e = step * 0.5;
        for j in 0..=nz {
            for i in 0..=nx {
                let x = -size_x * 0.5 + i as f32 * dx;
                let z = -size_z * 0.5 + j as f32 * dz;
                let y = height(x, z);
                let n = Vec3::new(height(x - e, z) - height(x + e, z), 2.0 * e, height(x, z - e) - height(x, z + e)).normalize();
                m.vertices.push(Vertex::new(Vec3::new(x, y, z), n, Vec2::new(x, z)));
            }
        }
        let row = nx + 1;
        for j in 0..nz {
            for i in 0..nx {
                let a = j * row + i;
                let (b, c, d) = (a + 1, a + row, a + row + 1);
                m.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        m
    }

    /// One square tile of a heightfield in world coordinates: `size` meters
    /// wide from (`x0`, `z0`), `cells` quads a side, with a skirt hanging
    /// `skirt` meters down around its edge. Tiles of different resolutions
    /// can sit side by side (for level of detail): the skirts fill the
    /// cracks where their edges don't quite meet. Normals come from the
    /// height function, so a coarse tile still shades like the fine one.
    pub fn heightfield_tile(x0: f32, z0: f32, size: f32, cells: u32, skirt: f32, height: impl Fn(f32, f32) -> f32) -> Self {
        let n = cells.max(1);
        let step = size / n as f32;
        let e = step.min(0.5) * 0.5;
        let normal = |x: f32, z: f32| Vec3::new(height(x - e, z) - height(x + e, z), 2.0 * e, height(x, z - e) - height(x, z + e)).normalize();
        let mut m = Mesh::default();
        for j in 0..=n {
            for i in 0..=n {
                let (x, z) = (x0 + i as f32 * step, z0 + j as f32 * step);
                m.vertices.push(Vertex::new(Vec3::new(x, height(x, z), z), normal(x, z), Vec2::new(x, z)));
            }
        }
        let row = n + 1;
        for j in 0..n {
            for i in 0..n {
                let a = j * row + i;
                let (b, c, d) = (a + 1, a + row, a + row + 1);
                m.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        if skirt > 0.0 {
            // Walk the border; each edge vertex gets a copy hanging below it.
            let mut ring: Vec<u32> = (0..n).collect();
            ring.extend((0..n).map(|j| j * row + n));
            ring.extend((0..n).map(|i| n * row + n - i));
            ring.extend((0..n).map(|j| (n - j) * row));
            let base = m.vertices.len() as u32;
            for &k in &ring {
                let mut v = m.vertices[k as usize];
                v.position[1] -= skirt;
                m.vertices.push(v);
            }
            let count = ring.len() as u32;
            for r in 0..count {
                let (a, b) = (ring[r as usize], ring[((r + 1) % count) as usize]);
                let (c, d) = (base + r, base + (r + 1) % count);
                // Both windings: a crack can be seen from either side.
                m.indices.extend_from_slice(&[a, c, b, b, c, d, a, b, c, b, d, c]);
            }
        }
        m
    }

    /// Unit cube centered at the origin.
    pub fn cube() -> Self {
        // (normal, u, v) with u × v = normal so each quad winds CCW.
        let faces = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];
        let mut mesh = Mesh::default();
        for (n, u, v) in faces {
            mesh.push_quad(n * 0.5, n, u * 0.5, v * 0.5);
        }
        mesh
    }

    /// Flat square on the XZ plane facing +Y.
    pub fn plane(size: f32) -> Self {
        let mut mesh = Mesh::default();
        let h = size * 0.5;
        mesh.push_quad(Vec3::ZERO, Vec3::Y, Vec3::X * h, Vec3::NEG_Z * h);
        mesh
    }

    /// UV sphere of radius 0.5.
    pub fn sphere(segments: u32, rings: u32) -> Self {
        let segments = segments.max(3);
        let rings = rings.max(2);
        let mut mesh = Mesh::default();
        for i in 0..=rings {
            let phi = PI * i as f32 / rings as f32;
            for j in 0..=segments {
                let theta = 2.0 * PI * j as f32 / segments as f32;
                let n = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
                let uv = Vec2::new(j as f32 / segments as f32, i as f32 / rings as f32);
                mesh.vertices.push(Vertex::new(n * 0.5, n, uv));
            }
        }
        let stride = segments + 1;
        for i in 0..rings {
            for j in 0..segments {
                let a = i * stride + j;
                let b = a + stride;
                // Skip the zero-area triangles that touch the poles.
                if i != 0 {
                    mesh.indices.extend_from_slice(&[a, a + 1, b]);
                }
                if i != rings - 1 {
                    mesh.indices.extend_from_slice(&[a + 1, b + 1, b]);
                }
            }
        }
        mesh
    }

    /// Cylinder of radius 0.5 and height 1 along Y, with caps.
    pub fn cylinder(segments: u32) -> Self {
        let segments = segments.max(3);
        let mut mesh = Mesh::default();
        // side
        for j in 0..=segments {
            let t = 2.0 * PI * j as f32 / segments as f32;
            let n = Vec3::new(t.cos(), 0.0, t.sin());
            let u = j as f32 / segments as f32;
            mesh.vertices.push(Vertex::new(n * 0.5 + Vec3::Y * 0.5, n, Vec2::new(u, 0.0)));
            mesh.vertices.push(Vertex::new(n * 0.5 - Vec3::Y * 0.5, n, Vec2::new(u, 1.0)));
        }
        for j in 0..segments {
            let top = j * 2;
            let bottom = top + 1;
            mesh.indices.extend_from_slice(&[top, top + 2, bottom, top + 2, bottom + 2, bottom]);
        }
        // caps
        for (y, n) in [(0.5, Vec3::Y), (-0.5, Vec3::NEG_Y)] {
            let center = mesh.vertices.len() as u32;
            mesh.vertices.push(Vertex::new(Vec3::Y * y, n, Vec2::splat(0.5)));
            for j in 0..=segments {
                let t = 2.0 * PI * j as f32 / segments as f32;
                let p = Vec3::new(t.cos() * 0.5, y, t.sin() * 0.5);
                mesh.vertices.push(Vertex::new(p, n, Vec2::new(t.cos() * 0.5 + 0.5, t.sin() * 0.5 + 0.5)));
            }
            for j in 0..segments {
                let (a, b) = (center + 1 + j, center + 2 + j);
                if y > 0.0 {
                    mesh.indices.extend_from_slice(&[center, b, a]);
                } else {
                    mesh.indices.extend_from_slice(&[center, a, b]);
                }
            }
        }
        mesh
    }

    /// Tapered cylinder (cone when one radius is 0) of height 1 along Y,
    /// centered at the origin, with smooth sides and flat caps.
    pub fn frustum(segments: u32, bottom_radius: f32, top_radius: f32) -> Self {
        let segments = segments.max(3);
        let mut mesh = Mesh::default();
        let slope = bottom_radius - top_radius;
        for j in 0..=segments {
            let t = 2.0 * PI * j as f32 / segments as f32;
            let (c, s) = (t.cos(), t.sin());
            let n = Vec3::new(c, slope, s).normalize();
            let u = j as f32 / segments as f32;
            mesh.vertices.push(Vertex::new(Vec3::new(c * top_radius, 0.5, s * top_radius), n, Vec2::new(u, 0.0)));
            mesh.vertices.push(Vertex::new(Vec3::new(c * bottom_radius, -0.5, s * bottom_radius), n, Vec2::new(u, 1.0)));
        }
        for j in 0..segments {
            let top = j * 2;
            let bottom = top + 1;
            mesh.indices.extend_from_slice(&[top, top + 2, bottom, top + 2, bottom + 2, bottom]);
        }
        for (y, r, n) in [(0.5, top_radius, Vec3::Y), (-0.5, bottom_radius, Vec3::NEG_Y)] {
            if r <= 0.0 {
                continue;
            }
            let ring: Vec<Vec3> = (0..segments)
                .map(|j| {
                    let t = 2.0 * PI * j as f32 / segments as f32;
                    Vec3::new(t.cos() * r, y, t.sin() * r)
                })
                .collect();
            if n.y > 0.0 {
                mesh.push_polygon(&ring.iter().rev().copied().collect::<Vec<_>>());
            } else {
                mesh.push_polygon(&ring);
            }
        }
        mesh
    }

    /// Box of `size` centered at the origin with chamfered edges and corners
    /// (`bevel` is the chamfer width). Looks much less blocky than a cube.
    pub fn beveled_box(size: Vec3, bevel: f32) -> Self {
        let h = size * 0.5;
        let b = bevel.clamp(0.0, h.min_element() * 0.95);
        let mut planes = Vec::new();
        let mut add = |n: Vec3| {
            let n = n.normalize();
            // Support distance of the box shrunk by the bevel along this normal.
            let d = n.abs().dot(h) - b * (n.abs().element_sum() - 1.0) / n.abs().element_sum().sqrt() * 0.9;
            planes.push(crate::collision::Plane::new(n, d));
        };
        for x in [-1.0f32, 0.0, 1.0] {
            for y in [-1.0f32, 0.0, 1.0] {
                for z in [-1.0f32, 0.0, 1.0] {
                    if x != 0.0 || y != 0.0 || z != 0.0 {
                        add(Vec3::new(x, y, z));
                    }
                }
            }
        }
        match crate::collision::Brush::from_planes(planes) {
            Some(brush) => brush.mesh(),
            None => Mesh::cube(),
        }
        .scaled_uv()
    }

    fn scaled_uv(mut self) -> Self {
        for v in &mut self.vertices {
            v.uv = [v.uv[0] * 4.0, v.uv[1] * 4.0];
        }
        self
    }

    /// Load every model in a Wavefront OBJ file and merge them into one mesh.
    /// Missing normals are generated.
    pub fn load_obj(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let (models, _) = tobj::load_obj(
            path.as_ref(),
            &tobj::LoadOptions { triangulate: true, single_index: true, ..Default::default() },
        )?;
        let mut mesh = Mesh::default();
        let mut needs_normals = false;
        for model in models {
            let m = model.mesh;
            let base = mesh.vertices.len() as u32;
            let count = m.positions.len() / 3;
            needs_normals |= m.normals.len() != m.positions.len();
            for i in 0..count {
                let p = Vec3::from_slice(&m.positions[i * 3..i * 3 + 3]);
                let n = if m.normals.len() == m.positions.len() {
                    Vec3::from_slice(&m.normals[i * 3..i * 3 + 3])
                } else {
                    Vec3::ZERO
                };
                let uv = if m.texcoords.len() >= (i + 1) * 2 {
                    Vec2::new(m.texcoords[i * 2], 1.0 - m.texcoords[i * 2 + 1])
                } else {
                    Vec2::ZERO
                };
                mesh.vertices.push(Vertex::new(p, n, uv));
            }
            mesh.indices.extend(m.indices.iter().map(|i| i + base));
        }
        if needs_normals {
            mesh.compute_normals();
        }
        Ok(mesh)
    }

    /// Parse Wavefront OBJ text (e.g. downloaded or embedded) into one mesh
    /// with vertex colors. Colors come from `v x y z r g b` vertices (a common
    /// extension) or, per face, from the `Kd` of the active `usemtl` material
    /// in `mtl` (the .mtl file's text). Polygons are fan-triangulated;
    /// missing normals are generated. White when no color is given.
    pub fn parse_obj(obj: &str, mtl: Option<&str>) -> anyhow::Result<Self> {
        let mut materials = std::collections::HashMap::new();
        if let Some(mtl) = mtl {
            let mut current = String::new();
            for line in mtl.lines() {
                let mut it = line.split_whitespace();
                match it.next() {
                    Some("newmtl") => current = it.collect::<Vec<_>>().join(" "),
                    Some("Kd") => {
                        let c: Vec<f32> = it.filter_map(|v| v.parse().ok()).collect();
                        if c.len() >= 3 {
                            materials.insert(current.clone(), Vec4::new(c[0], c[1], c[2], 1.0));
                        }
                    }
                    _ => {}
                }
            }
        }
        let (mut pos, mut vcol, mut uvs, mut normals) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut color = Vec4::ONE;
        let mut mesh = Mesh::default();
        let mut has_normals = true;
        let index = |s: &str, len: usize| -> anyhow::Result<Option<usize>> {
            if s.is_empty() {
                return Ok(None);
            }
            let i: i64 = s.parse()?;
            let i = if i < 0 { len as i64 + i } else { i - 1 };
            anyhow::ensure!(i >= 0 && (i as usize) < len, "OBJ index {s} out of range");
            Ok(Some(i as usize))
        };
        for (n, line) in obj.lines().enumerate() {
            let mut it = line.split_whitespace();
            let floats = |it: std::str::SplitWhitespace| it.filter_map(|v| v.parse::<f32>().ok()).collect::<Vec<f32>>();
            match it.next() {
                Some("v") => {
                    let f = floats(it);
                    anyhow::ensure!(f.len() >= 3, "line {}: bad vertex", n + 1);
                    pos.push(Vec3::new(f[0], f[1], f[2]));
                    vcol.push((f.len() >= 6).then(|| Vec4::new(f[3], f[4], f[5], 1.0)));
                }
                Some("vt") => {
                    let f = floats(it);
                    uvs.push(Vec2::new(f.first().copied().unwrap_or(0.0), 1.0 - f.get(1).copied().unwrap_or(0.0)));
                }
                Some("vn") => {
                    let f = floats(it);
                    anyhow::ensure!(f.len() >= 3, "line {}: bad normal", n + 1);
                    normals.push(Vec3::new(f[0], f[1], f[2]));
                }
                Some("usemtl") => color = materials.get(&it.collect::<Vec<_>>().join(" ")).copied().unwrap_or(Vec4::ONE),
                Some("f") => {
                    let mut corners = Vec::new();
                    for c in it {
                        let mut parts = c.split('/');
                        let p = index(parts.next().unwrap_or(""), pos.len())?.ok_or_else(|| anyhow::anyhow!("line {}: face without vertex", n + 1))?;
                        let t = index(parts.next().unwrap_or(""), uvs.len())?;
                        let nn = index(parts.next().unwrap_or(""), normals.len())?;
                        has_normals &= nn.is_some();
                        let v = Vertex::new(pos[p], nn.map_or(Vec3::ZERO, |i| normals[i]), t.map_or(Vec2::ZERO, |i| uvs[i]));
                        corners.push(v.with_color(vcol[p].unwrap_or(color)));
                    }
                    anyhow::ensure!(corners.len() >= 3, "line {}: face needs 3 corners", n + 1);
                    let base = mesh.vertices.len() as u32;
                    mesh.vertices.extend(corners.iter().copied());
                    for k in 1..corners.len() as u32 - 1 {
                        mesh.indices.extend([base, base + k, base + k + 1]);
                    }
                }
                _ => {}
            }
        }
        anyhow::ensure!(!mesh.indices.is_empty(), "OBJ has no faces");
        if !has_normals {
            mesh.compute_normals();
        }
        Ok(mesh)
    }

    /// Box between -size/2 and size/2 whose top face is `top` (x, z) wide
    /// instead of `size` (x, z): a frustum/wedge. Useful for blades, stocks,
    /// boots and other tapered parts. `top_offset` shifts the top face.
    pub fn tapered_box(size: Vec3, top: Vec2, top_offset: Vec2) -> Self {
        let (h, b) = (size * 0.5, Vec2::new(size.x, size.z) * 0.5);
        let t = top * 0.5;
        let lo = |x: f32, z: f32| Vec3::new(x, -h.y, z);
        let hi = |x: f32, z: f32| Vec3::new(x + top_offset.x, h.y, z + top_offset.y);
        let (l0, l1, l2, l3) = (lo(-b.x, -b.y), lo(b.x, -b.y), lo(b.x, b.y), lo(-b.x, b.y));
        let (u0, u1, u2, u3) = (hi(-t.x, -t.y), hi(t.x, -t.y), hi(t.x, t.y), hi(-t.x, t.y));
        let mut m = Mesh::default();
        m.push_polygon(&[l0, l1, l2, l3]); // bottom (faces -Y)
        m.push_polygon(&[u3, u2, u1, u0]); // top
        m.push_polygon(&[l3, l2, u2, u3]); // +Z
        m.push_polygon(&[l1, l0, u0, u1]); // -Z
        m.push_polygon(&[l2, l1, u1, u2]); // +X
        m.push_polygon(&[l0, l3, u3, u0]); // -X
        m
    }

    /// Add a flat-shaded convex polygon. Vertices must wind counter-clockwise
    /// seen from the side the face should be visible from.
    pub fn push_polygon(&mut self, points: &[Vec3]) {
        if points.len() < 3 {
            return;
        }
        let mut n = Vec3::ZERO;
        for i in 1..points.len() - 1 {
            n += (points[i] - points[0]).cross(points[i + 1] - points[0]);
        }
        let n = n.normalize_or(Vec3::Y);
        let base = self.vertices.len() as u32;
        for p in points {
            self.vertices.push(Vertex::new(*p, n, Vec2::ZERO));
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend_from_slice(&[base, base + i, base + i + 1]);
        }
    }

    /// Append `other`, transformed by `transform` and tinted by `color`
    /// (multiplied with its vertex colors). Build detailed multi-colored
    /// models out of primitives this way: one mesh, one draw call.
    pub fn append(&mut self, other: &Mesh, transform: Mat4, color: Vec4) {
        let normal_matrix = Mat3::from_mat4(transform).inverse().transpose();
        let base = self.vertices.len() as u32;
        let flip = transform.determinant() < 0.0;
        for v in &other.vertices {
            let mut out = *v;
            out.position = transform.transform_point3(Vec3::from(v.position)).into();
            out.normal = (normal_matrix * Vec3::from(v.normal)).normalize_or(Vec3::Y).into();
            out.color = (Vec4::from(v.color) * color).into();
            self.vertices.push(out);
        }
        for tri in other.indices.chunks_exact(3) {
            if flip {
                self.indices.extend_from_slice(&[base + tri[0], base + tri[2], base + tri[1]]);
            } else {
                self.indices.extend(tri.iter().map(|i| base + i));
            }
        }
    }

    /// Shorthand: append a box of `size` centered at `center`, rotated by `rotation`.
    pub fn add_box(&mut self, center: Vec3, size: Vec3, rotation: glam::Quat, color: Vec4) {
        self.append(&Mesh::cube(), Mat4::from_scale_rotation_translation(size, rotation, center), color);
    }

    /// Append a box with rounded edges and corners (see [`Mesh::rounded_box`]).
    pub fn add_rounded_box(&mut self, center: Vec3, size: Vec3, radius: f32, rotation: glam::Quat, color: Vec4) {
        self.append(&Mesh::rounded_box(size, radius, 3), Mat4::from_rotation_translation(rotation, center), color);
    }

    /// Box of `size` centered at the origin whose edges and corners are
    /// rounded with `radius`, with smooth normals. `steps` arc segments per
    /// 45 degrees (3 looks smooth). A radius of half the smallest side gives
    /// a capsule- or pill-like shape.
    pub fn rounded_box(size: Vec3, radius: f32, steps: u32) -> Self {
        let h = size * 0.5;
        let r = radius.clamp(0.0, h.min_element());
        let inner = h - Vec3::splat(r);
        let steps = steps.max(1);
        // Coordinates along one axis: an arc from -h to -inner, the flat
        // middle, then an arc from inner to h. Offsets r*tan(angle) give
        // evenly spaced angles, and two neighbouring faces meet exactly on
        // the 45-degree diagonal.
        let coords = |i: f32, axis_r: f32| -> Vec<f32> {
            let mut c = Vec::new();
            for k in (1..=steps).rev() {
                let a = std::f32::consts::FRAC_PI_4 * k as f32 / steps as f32;
                c.push(-i - axis_r * a.tan());
            }
            c.push(-i);
            if i > 1e-5 {
                c.push(i);
            }
            for k in 1..=steps {
                let a = std::f32::consts::FRAC_PI_4 * k as f32 / steps as f32;
                c.push(i + axis_r * a.tan());
            }
            c
        };
        let faces = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];
        let mut mesh = Mesh::default();
        for (n, u, v) in faces {
            let (iu, iv) = (inner.dot(u.abs()), inner.dot(v.abs()));
            let (cu, cv) = (coords(iu, r), coords(iv, r));
            let (hu, hv) = (h.dot(u.abs()) + 1e-6, h.dot(v.abs()) + 1e-6);
            let base = mesh.vertices.len() as u32;
            for &b in &cv {
                for &a in &cu {
                    // Point on the virtual face plane at distance inner + r.
                    let p = n * (inner.dot(n.abs()) + r) + u * a + v * b;
                    let q = p.clamp(-inner, inner);
                    let dir = (p - q).normalize_or(n);
                    let pos = q + dir * r;
                    let uv = Vec2::new(0.5 + 0.5 * (pos.dot(u) / hu), 0.5 - 0.5 * (pos.dot(v) / hv));
                    mesh.vertices.push(Vertex::new(pos, dir, uv));
                }
            }
            let w = cu.len() as u32;
            for j in 0..cv.len() as u32 - 1 {
                for i in 0..w - 1 {
                    let a = base + j * w + i;
                    let (b, c, d) = (a + 1, a + w + 1, a + w);
                    mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
                }
            }
        }
        mesh
    }

    /// Set every vertex color.
    pub fn colored(mut self, color: Vec4) -> Self {
        for v in &mut self.vertices {
            v.color = color.into();
        }
        self
    }

    /// Axis-aligned bounds (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.vertices.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), v| {
            let p = Vec3::from(v.position);
            (lo.min(p), hi.max(p))
        })
    }

    /// Recompute smooth, area-weighted vertex normals.
    pub fn compute_normals(&mut self) {
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        for tri in self.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let pa = Vec3::from(self.vertices[a].position);
            let pb = Vec3::from(self.vertices[b].position);
            let pc = Vec3::from(self.vertices[c].position);
            let n = (pb - pa).cross(pc - pa);
            normals[a] += n;
            normals[b] += n;
            normals[c] += n;
        }
        for (v, n) in self.vertices.iter_mut().zip(normals) {
            v.normal = n.normalize_or(Vec3::Y).into();
        }
    }

    fn push_quad(&mut self, center: Vec3, normal: Vec3, u: Vec3, v: Vec3) {
        let base = self.vertices.len() as u32;
        let corners = [(-u - v, [0.0, 1.0]), (u - v, [1.0, 1.0]), (u + v, [1.0, 0.0]), (-u + v, [0.0, 0.0])];
        for (offset, uv) in corners {
            self.vertices.push(Vertex::new(center + offset, normal, Vec2::from(uv)));
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_box_fits_its_size_and_is_closed() {
        let size = Vec3::new(0.4, 1.0, 0.2);
        let m = Mesh::rounded_box(size, 0.08, 3);
        let (lo, hi) = m.bounds();
        assert!((hi - size * 0.5).abs().max_element() < 1e-4, "{hi}");
        assert!((lo + size * 0.5).abs().max_element() < 1e-4, "{lo}");
        for v in &m.vertices {
            let n = Vec3::from(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-4);
            // Normals point outwards.
            assert!(n.dot(Vec3::from(v.position)) > 0.0);
        }
        // Every triangle faces outwards.
        for t in m.indices.chunks_exact(3) {
            let p: Vec<Vec3> = t.iter().map(|&i| Vec3::from(m.vertices[i as usize].position)).collect();
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            if face.length() > 1e-9 {
                assert!(face.dot(p[0] + p[1] + p[2]) > 0.0);
            }
        }
        // A pill: radius as large as it can be.
        let pill = Mesh::rounded_box(Vec3::new(0.2, 0.6, 0.2), 1.0, 3);
        assert!(!pill.indices.is_empty());
    }

    /// Every triangle's geometric normal must agree with its vertex normals,
    /// i.e. winding is CCW seen from outside.
    fn assert_outward_winding(mesh: &Mesh) {
        for tri in mesh.indices.chunks_exact(3) {
            let v: Vec<_> = tri.iter().map(|&i| mesh.vertices[i as usize]).collect();
            let p: Vec<Vec3> = v.iter().map(|v| Vec3::from(v.position)).collect();
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            if face.length() < 1e-9 {
                continue; // degenerate pole triangle
            }
            let avg = v.iter().map(|v| Vec3::from(v.normal)).sum::<Vec3>();
            assert!(face.dot(avg) > 0.0, "inward-facing triangle {tri:?}");
        }
    }

    #[test]
    fn append_transforms_and_tints() {
        let mut m = Mesh::default();
        m.append(&Mesh::cube(), Mat4::from_translation(Vec3::X * 2.0), Vec4::new(1.0, 0.0, 0.0, 1.0));
        m.add_box(Vec3::ZERO, Vec3::splat(2.0), glam::Quat::IDENTITY, Vec4::ONE);
        assert_eq!(m.vertices.len(), 48);
        let (lo, hi) = m.bounds();
        assert_eq!((lo, hi), (Vec3::splat(-1.0), Vec3::new(2.5, 1.0, 1.0)));
        assert_eq!(m.vertices[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert_outward_winding(&m);
        // Mirrored transforms keep outward winding.
        let mut mirrored = Mesh::default();
        mirrored.append(&Mesh::cube(), Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)), Vec4::ONE);
        assert_outward_winding(&mirrored);
    }

    #[test]
    fn frustum_and_beveled_box_are_closed_and_outward() {
        let f = Mesh::frustum(12, 0.5, 0.25);
        assert_outward_winding(&f);
        let (lo, hi) = f.bounds();
        assert!((hi.y - 0.5).abs() < 1e-5 && (lo.x + 0.5).abs() < 1e-3);
        let b = Mesh::beveled_box(Vec3::new(1.0, 0.5, 2.0), 0.1);
        assert_outward_winding(&b);
        let (lo, hi) = b.bounds();
        assert!((hi - Vec3::new(0.5, 0.25, 1.0)).abs().max_element() < 1e-3, "{lo} {hi}");
        assert!(b.indices.len() / 3 > 12, "bevels add faces");
    }

    #[test]
    fn tapered_box_winds_outward() {
        let m = Mesh::tapered_box(Vec3::new(1.0, 2.0, 1.0), Vec2::new(0.2, 0.4), Vec2::new(0.1, 0.0));
        assert_eq!(m.indices.len(), 36);
        assert_outward_winding(&m);
    }

    #[test]
    fn primitives_wind_outward() {
        assert_outward_winding(&Mesh::cube());
        assert_outward_winding(&Mesh::plane(2.0));
        assert_outward_winding(&Mesh::sphere(16, 8));
        assert_outward_winding(&Mesh::cylinder(12));
    }

    #[test]
    fn cube_is_unit_sized() {
        let cube = Mesh::cube();
        assert_eq!(cube.vertices.len(), 24);
        assert_eq!(cube.indices.len(), 36);
        for v in &cube.vertices {
            assert!(v.position.iter().all(|c| c.abs() == 0.5));
        }
    }

    #[test]
    fn parse_obj_with_colors() {
        let obj = "v 0 0 0 1 0 0\nv 1 0 0 1 0 0\nv 1 1 0 1 0 0\nv 0 1 0\nusemtl blue\nf 1 2 3 4\n";
        let m = Mesh::parse_obj(obj, Some("newmtl blue\nKd 0 0 1\n")).unwrap();
        assert_eq!(m.indices.len(), 6, "quad -> two triangles");
        assert_eq!(m.vertices[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(m.vertices[3].color, [0.0, 0.0, 1.0, 1.0], "material color for uncolored vertex");
        assert!(Mesh::parse_obj("v 0 0 0\nf 1 2 3\n", None).is_err());
    }
}

#[cfg(test)]
mod heightfield_tests {
    use super::*;

    #[test]
    fn heightfield_follows_the_function_and_faces_up() {
        let m = Mesh::heightfield(10.0, 4.0, 20, |x, _| x * 0.1);
        assert_eq!(m.vertices.len(), 21 * 9);
        for v in &m.vertices {
            assert!((v.position[1] - v.position[0] * 0.1).abs() < 1e-5);
            assert!(v.normal[1] > 0.99 && v.normal[0] < 0.0);
        }
        for t in m.indices.chunks_exact(3) {
            let p = |i: u32| Vec3::from(m.vertices[i as usize].position);
            assert!((p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).y > 0.0);
        }
    }
}
