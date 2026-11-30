use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use std::f32::consts::PI;
use std::path::Path;

/// A single mesh vertex.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

impl Vertex {
    pub fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self { position: position.into(), normal: normal.into(), uv: uv.into() }
    }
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
}
