//! Sound playback: fire-and-forget one-shots with 3D panning, distance
//! muffling and occlusion, plus looping sounds (music, ambience) whose
//! volume can be changed while they play.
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
        self.play_stereo(sound, volume, volume, Spatial::FLAT);
    }

    /// Play at a world position: attenuated by distance, panned, and
    /// muffled (high frequencies cut) the farther away it is.
    pub fn play_at(&self, sound: &Sound, position: Vec3, volume: f32) {
        self.play_at_muffled(sound, position, volume, 0.0);
    }

    /// Like [`Audio::play_at`], with extra muffling from 0 (clear) to 1
    /// (fully muffled), e.g. for sounds behind walls.
    pub fn play_at_muffled(&self, sound: &Sound, position: Vec3, volume: f32, muffle: f32) {
        let to = position - self.listener_pos;
        let dist = to.length();
        let atten = 1.0 / (1.0 + dist / self.rolloff_distance) * (1.0 - 0.45 * muffle.clamp(0.0, 1.0));
        let pan = if dist > 0.01 { to.dot(self.listener_right) / dist } else { 0.0 };
        let left = volume * atten * (1.0 - pan * 0.7).min(1.0);
        let right = volume * atten * (1.0 + pan * 0.7).min(1.0);
        let params = Spatial { pan, brightness: brightness(dist, muffle) };
        self.play_stereo(sound, left, right, params);
    }

    /// Start a looping sound (music, ambience). Its volume is set directly
    /// (the master volume is not applied: pass `volume * master_volume`).
    /// Returns `None` when audio is unavailable.
    #[allow(unused_variables)]
    pub fn play_loop(&self, sound: &Sound, volume: f32) -> Option<Loop> {
        #[cfg(feature = "audio")]
        if let Some((_, handle)) = &self.output {
            use rodio::Source;
            let sink = rodio::Sink::try_new(handle).ok()?;
            sink.set_volume(volume);
            let src = rodio::buffer::SamplesBuffer::new(1, sound.sample_rate, sound.samples.to_vec());
            sink.append(src.repeat_infinite());
            return Some(Loop { sink });
        }
        None
    }

    #[allow(unused_variables)]
    fn play_stereo(&self, sound: &Sound, left: f32, right: f32, spatial: Spatial) {
        #[cfg(feature = "audio")]
        if let Some((_, handle)) = &self.output {
            let (l, r) = (left * self.master_volume, right * self.master_volume);
            if l.max(r) < 0.002 {
                return;
            }
            let data = render_stereo(sound, l, r, spatial);
            let _ = handle.play_raw(rodio::buffer::SamplesBuffer::new(2, sound.sample_rate, data));
        }
    }
}

/// A playing looping sound. Dropping it stops the sound.
pub struct Loop {
    #[cfg(feature = "audio")]
    sink: rodio::Sink,
}

impl Loop {
    #[allow(unused_variables)]
    pub fn set_volume(&self, volume: f32) {
        #[cfg(feature = "audio")]
        self.sink.set_volume(volume.max(0.0));
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
struct Spatial {
    /// -1 (left) .. 1 (right).
    pan: f32,
    /// One-pole low-pass coefficient: 1 = no filtering, smaller = duller.
    brightness: f32,
}

impl Spatial {
    const FLAT: Spatial = Spatial { pan: 0.0, brightness: 1.0 };
}

/// Low-pass amount for a sound at `dist` meters with extra `muffle`.
fn brightness(dist: f32, muffle: f32) -> f32 {
    let by_distance = 1.0 - (dist / 70.0).min(0.75);
    (by_distance * (1.0 - 0.8 * muffle.clamp(0.0, 1.0))).clamp(0.08, 1.0)
}

/// Interleaved stereo samples with gains, low-pass and a small inter-ear
/// delay (up to 0.6 ms on the far ear) so direction is easier to hear.
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
fn render_stereo(sound: &Sound, left: f32, right: f32, spatial: Spatial) -> Vec<f32> {
    let delay = (spatial.pan.abs() * 0.0006 * sound.sample_rate as f32) as usize;
    let (delay_l, delay_r) = if spatial.pan > 0.0 { (delay, 0) } else { (0, delay) };
    let n = sound.samples.len() + delay;
    let mut filtered = Vec::with_capacity(sound.samples.len());
    let mut lp = 0.0f32;
    for &s in sound.samples.iter() {
        lp += spatial.brightness * (s - lp);
        filtered.push(lp);
    }
    let at = |i: usize, d: usize| if i >= d { filtered.get(i - d).copied().unwrap_or(0.0) } else { 0.0 };
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        data.push(at(i, delay_l) * left);
        data.push(at(i, delay_r) * right);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_sounds_are_duller_and_delayed_on_the_far_ear() {
        assert_eq!(brightness(0.0, 0.0), 1.0);
        assert!(brightness(40.0, 0.0) < 0.6);
        assert!(brightness(5.0, 1.0) < brightness(5.0, 0.0));
        // A click hard right reaches the left ear later.
        let click = Sound::from_samples(44100, vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let data = render_stereo(&click, 1.0, 1.0, Spatial { pan: 1.0, brightness: 1.0 });
        let first_l = data.iter().step_by(2).position(|s| *s > 0.0).unwrap();
        let first_r = data.iter().skip(1).step_by(2).position(|s| *s > 0.0).unwrap();
        assert_eq!(first_r, 0);
        assert!(first_l >= 20, "{first_l}");
        let flat = render_stereo(&click, 1.0, 1.0, Spatial::FLAT);
        assert_eq!(flat.len(), 12);
    }
}
