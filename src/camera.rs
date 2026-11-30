use crate::input::{Input, KeyCode, MouseButton};
use glam::{Mat4, Vec3};

/// A perspective camera described by position, yaw and pitch.
///
/// `yaw = 0, pitch = 0` looks down -Z; positive yaw turns right, positive
/// pitch looks up.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 2.0, 8.0),
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 60f32.to_radians(),
            near: 0.1,
            far: 500.0,
        }
    }
}

impl Camera {
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cp * sy, sp, -cp * cy)
    }

    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize_or(Vec3::X)
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward())
    }

    /// Point the camera at `target`.
    pub fn look_at(&mut self, target: Vec3) {
        let d = (target - self.position).normalize_or(Vec3::NEG_Z);
        self.pitch = d.y.clamp(-1.0, 1.0).asin();
        self.yaw = d.x.atan2(-d.z);
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_to_rh(self.position, self.forward(), Vec3::Y)
    }

    pub fn projection(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov_y, aspect.max(1e-4), self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// World-space ray through a pixel. `screen` is in pixels, origin top-left.
    pub fn screen_ray(&self, screen: glam::Vec2, size: glam::Vec2) -> (Vec3, Vec3) {
        let ndc = glam::Vec2::new(screen.x / size.x * 2.0 - 1.0, 1.0 - screen.y / size.y * 2.0);
        let inv = self.view_proj(size.x / size.y).inverse();
        let near = inv.project_point3(ndc.extend(0.0));
        let far = inv.project_point3(ndc.extend(1.0));
        (near, (far - near).normalize())
    }
}

/// WASD + mouse free-look controller.
///
/// * Hold right mouse button (or set `always_look`) to look around.
/// * W/A/S/D move, Space/E up, Q/Ctrl down, Shift sprints.
/// * Scroll wheel changes speed.
#[derive(Debug, Clone, Copy)]
pub struct FlyCamera {
    pub speed: f32,
    pub sprint_multiplier: f32,
    pub sensitivity: f32,
    pub always_look: bool,
}

impl Default for FlyCamera {
    fn default() -> Self {
        Self { speed: 6.0, sprint_multiplier: 3.0, sensitivity: 0.0025, always_look: false }
    }
}

impl FlyCamera {
    /// Returns true while the controller wants the cursor grabbed.
    pub fn update(&mut self, camera: &mut Camera, input: &Input, dt: f32) -> bool {
        let looking = self.always_look || input.mouse_down(MouseButton::Right);
        if looking {
            let d = input.mouse_delta();
            camera.yaw += d.x * self.sensitivity;
            camera.pitch = (camera.pitch - d.y * self.sensitivity).clamp(-1.55, 1.55);
        }
        if input.scroll() != 0.0 {
            self.speed = (self.speed * 1.15f32.powf(input.scroll())).clamp(0.5, 200.0);
        }

        let forward = camera.forward();
        let flat_forward = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
        let right = camera.right();
        let mut wish = flat_forward * input.axis(KeyCode::KeyS, KeyCode::KeyW)
            + right * input.axis(KeyCode::KeyA, KeyCode::KeyD);
        if input.key_down(KeyCode::Space) || input.key_down(KeyCode::KeyE) {
            wish.y += 1.0;
        }
        if input.key_down(KeyCode::KeyQ) || input.key_down(KeyCode::ControlLeft) {
            wish.y -= 1.0;
        }
        let mut speed = self.speed;
        if input.key_down(KeyCode::ShiftLeft) {
            speed *= self.sprint_multiplier;
        }
        camera.position += wish.normalize_or_zero() * speed * dt;
        looking
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_round_trips_through_forward() {
        let mut cam = Camera { position: Vec3::new(1.0, 2.0, 3.0), ..Default::default() };
        let target = Vec3::new(-4.0, 0.5, -2.0);
        cam.look_at(target);
        let expected = (target - cam.position).normalize();
        assert!((cam.forward() - expected).length() < 1e-5);
    }

    #[test]
    fn default_looks_down_negative_z() {
        let cam = Camera::default();
        assert!((cam.forward() - Vec3::NEG_Z).length() < 1e-6);
        assert!((cam.right() - Vec3::X).length() < 1e-6);
    }

    #[test]
    fn screen_center_ray_matches_forward() {
        let mut cam = Camera::default();
        cam.look_at(Vec3::new(2.0, 0.0, 0.0));
        let (_, dir) = cam.screen_ray(glam::Vec2::new(400.0, 300.0), glam::Vec2::new(800.0, 600.0));
        assert!((dir - cam.forward()).length() < 1e-4);
    }
}
