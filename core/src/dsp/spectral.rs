use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use serde::{Deserialize, Serialize};
use std::{f32::consts::PI, sync::Arc};

const FRAME: usize = 512;
const HOP: usize = FRAME / 2;
const BINS: usize = HOP + 1;
const LEARN_HOPS: usize = 2 * 16_000 / HOP;
const NOISE_POWER_FACTOR: f32 = 2.5; // Allow about 4 dB of variation above the learned mean.

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Profile {
    power: Vec<f32>,
}

impl Profile {
    pub fn valid(&self) -> bool {
        // Unnormalized FFT power scales with frame length squared.
        self.power.len() == BINS
            && self.power.iter().all(|&p| p >= 0.0)
            && (1e-7..=(FRAME * FRAME) as f32).contains(&self.power.iter().sum::<f32>())
    }
}

struct Stft {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    window: [f32; FRAME],
    input: [f32; FRAME],
    bins: [Complex32; FRAME],
    pos: usize,
}

impl Default for Stft {
    fn default() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(FRAME);
        let inverse = planner.plan_fft_inverse(FRAME);
        let len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex32::default(); len],
            // The squared sine windows sum to one at 50% overlap.
            window: std::array::from_fn(|i| (PI * (i as f32 + 0.5) / FRAME as f32).sin()),
            input: [0.0; FRAME],
            bins: [Complex32::default(); FRAME],
            pos: 0,
        }
    }
}

impl Stft {
    fn push(&mut self, sample: f32) -> bool {
        self.input[HOP + self.pos] = sample;
        self.pos += 1;
        if self.pos < HOP {
            return false;
        }
        self.pos = 0;
        for i in 0..FRAME {
            self.bins[i] = Complex32::from(self.input[i] * self.window[i]);
        }
        self.input.copy_within(HOP.., 0);
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        true
    }
}

pub(super) struct Learner {
    stft: Stft,
    hops: usize,
    power: Vec<f32>,
}

impl Default for Learner {
    fn default() -> Self {
        Self {
            stft: Stft::default(),
            hops: 0,
            power: vec![0.0; BINS],
        }
    }
}

impl Learner {
    pub(super) fn push(&mut self, raw: f32) -> bool {
        if self.stft.push(raw) {
            self.hops += 1;
            // Skip the initial half-padded frame when measuring the noise floor.
            if self.hops > 1 {
                for (p, bin) in self.power.iter_mut().zip(&self.stft.bins) {
                    *p += bin.norm_sqr();
                }
            }
        }
        self.hops >= LEARN_HOPS
    }

    pub(super) fn finish(mut self) -> Option<Profile> {
        if self.hops < LEARN_HOPS {
            return None;
        }
        for p in &mut self.power {
            *p /= (self.hops - 1) as f32;
        }
        let profile = Profile { power: self.power };
        profile.valid().then_some(profile)
    }
}

pub(super) struct Denoiser {
    stft: Stft,
    output: [f32; FRAME],
    mask: [f32; BINS],
}

impl Default for Denoiser {
    fn default() -> Self {
        Self {
            stft: Stft::default(),
            output: [0.0; FRAME],
            mask: [1.0; BINS],
        }
    }
}

impl Denoiser {
    pub(super) fn reset(&mut self) {
        self.stft.input.fill(0.0);
        self.stft.pos = 0;
        self.output.fill(0.0);
        self.mask.fill(1.0);
    }

    pub(super) fn process(&mut self, gated: f32, gain_linear: f32, profile: &Profile) -> f32 {
        let stft = &mut self.stft;
        let out = self.output[stft.pos];
        if stft.push(gated) {
            let noise_scale = NOISE_POWER_FACTOR * gain_linear * gain_linear;
            for (k, (&noise, mask)) in profile.power.iter().zip(&mut self.mask).enumerate() {
                // Open quickly for speech, close more slowly to reduce musical noise.
                let power = stft.bins[k].norm_sqr().max(1e-20);
                let target = (1.0 - noise * noise_scale / power).max(0.1);
                *mask += (target - *mask) * if target > *mask { 0.8 } else { 0.35 };
                stft.bins[k] *= *mask;
                if k > 0 && k < HOP {
                    stft.bins[FRAME - k] = stft.bins[k].conj();
                }
            }
            stft.inverse
                .process_with_scratch(&mut stft.bins, &mut stft.scratch);
            self.output.copy_within(HOP.., 0);
            self.output[HOP..].fill(0.0);
            for i in 0..FRAME {
                self.output[i] += stft.bins[i].re * stft.window[i] / FRAME as f32;
            }
        }
        out
    }
}
