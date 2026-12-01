//! Fire-and-forget sound playback with simple 3D panning.
//!
//! Enabled with the default `audio` feature (needs ALSA on Linux). Without
//! the feature, or without an output device, every call is a silent no-op.

use glam::Vec3;
use std::sync::Arc;

/// Mono PCM samples in -1..1.
#[derive(Debug, Clone)]
pub struct Sound {
    samples: Arc<[f32]>,
    sample_rate: u32,
}

impl Sound {
    pub fn from_samples(sample_rate: u32, samples: Vec<f32>) -> Self {
        Self { samples: samples.into(), sample_rate }
    }
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate as f32
    }
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
}

pub struct Audio {
    #[cfg(feature = "audio")]
    output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    pub master_volume: f32,
    listener_pos: Vec3,
    listener_right: Vec3,
    /// Distance at which a 3D sound is at half volume.
    pub rolloff_distance: f32,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    pub fn new() -> Self {
        #[cfg(feature = "audio")]
        let output = match rodio::OutputStream::try_default() {
            Ok(o) => Some(o),
            Err(e) => {
                log::warn!("audio disabled: {e}");
                None
            }
        };
        Self {
            #[cfg(feature = "audio")]
            output,
            master_volume: 0.7,
            listener_pos: Vec3::ZERO,
            listener_right: Vec3::X,
            rolloff_distance: 10.0,
        }
    }

    /// A silent instance (for servers and tests).
    pub fn disabled() -> Self {
        Self {
            #[cfg(feature = "audio")]
            output: None,
            master_volume: 0.0,
            listener_pos: Vec3::ZERO,
            listener_right: Vec3::X,
            rolloff_distance: 10.0,
        }
    }

    pub fn is_enabled(&self) -> bool {
        #[cfg(feature = "audio")]
        return self.output.is_some();
        #[cfg(not(feature = "audio"))]
        false
    }

    pub fn set_listener(&mut self, position: Vec3, right: Vec3) {
        self.listener_pos = position;
        self.listener_right = right.normalize_or(Vec3::X);
    }

    /// Play without positioning.
    pub fn play(&self, sound: &Sound, volume: f32) {
        self.play_stereo(sound, volume, volume);
    }

    /// Play at a world position: attenuated by distance and panned.
    pub fn play_at(&self, sound: &Sound, position: Vec3, volume: f32) {
        let to = position - self.listener_pos;
        let dist = to.length();
        let atten = 1.0 / (1.0 + dist / self.rolloff_distance);
        let pan = if dist > 0.01 { to.dot(self.listener_right) / dist } else { 0.0 };
        let left = volume * atten * (1.0 - pan * 0.7).min(1.0);
        let right = volume * atten * (1.0 + pan * 0.7).min(1.0);
        self.play_stereo(sound, left, right);
    }

    #[allow(unused_variables)]
    fn play_stereo(&self, sound: &Sound, left: f32, right: f32) {
        #[cfg(feature = "audio")]
        if let Some((_, handle)) = &self.output {
            let (l, r) = (left * self.master_volume, right * self.master_volume);
            if l.max(r) < 0.002 {
                return;
            }
            let mut data = Vec::with_capacity(sound.samples.len() * 2);
            for s in sound.samples.iter() {
                data.push(s * l);
                data.push(s * r);
            }
            let _ = handle.play_raw(rodio::buffer::SamplesBuffer::new(2, sound.sample_rate, data));
        }
    }
}
