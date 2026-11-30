use std::time::{Duration, Instant};

/// Frame timing information, updated once per frame by the engine.
#[derive(Debug, Clone)]
pub struct Time {
    start: Instant,
    last: Instant,
    delta: f32,
    elapsed: f32,
    frame: u64,
    fps: f32,
    fps_timer: f32,
    fps_frames: u32,
    /// Largest delta reported, so a hitch (window drag, breakpoint) does not
    /// explode the simulation.
    pub max_delta: f32,
}

impl Default for Time {
    fn default() -> Self {
        Self::new()
    }
}

impl Time {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            delta: 0.0,
            elapsed: 0.0,
            frame: 0,
            fps: 0.0,
            fps_timer: 0.0,
            fps_frames: 0,
            max_delta: 0.25,
        }
    }

    /// Advance using the wall clock.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.advance(dt);
    }

    /// Advance by an explicit amount (useful for deterministic tests/tools).
    pub fn advance(&mut self, dt: Duration) {
        self.delta = dt.as_secs_f32().min(self.max_delta);
        self.elapsed = (self.last - self.start).as_secs_f32().max(self.elapsed + self.delta);
        self.frame += 1;
        self.fps_timer += self.delta;
        self.fps_frames += 1;
        if self.fps_timer >= 0.5 {
            self.fps = self.fps_frames as f32 / self.fps_timer;
            self.fps_timer = 0.0;
            self.fps_frames = 0;
        }
    }

    /// Seconds since the previous frame (clamped to `max_delta`).
    pub fn delta(&self) -> f32 {
        self.delta
    }
    /// Seconds since engine start.
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }
    /// Number of frames ticked so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }
    /// Smoothed frames per second.
    pub fn fps(&self) -> f32 {
        self.fps
    }
}
