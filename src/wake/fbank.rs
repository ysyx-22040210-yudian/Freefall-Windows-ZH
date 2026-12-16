//! Kaldi-compatible 80-dimensional log-mel filterbank extractor for 16 kHz mono audio.
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

use rustfft::{Fft, FftPlanner, num_complex::Complex};

pub const SAMPLE_RATE: u32 = 16_000;
const FRAME_LEN: usize = 400; // 25 ms at 16 kHz
const FRAME_SHIFT: usize = 160; // 10 ms at 16 kHz
const FFT_SIZE: usize = 512;
pub const NUM_MEL_BINS: usize = 80;
const PREEMPH: f32 = 0.97;
const LOW_FREQ: f32 = 20.0;
const HIGH_FREQ: f32 = 7_600.0;

fn mel_scale(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

pub struct KaldiFbank {
    window: [f32; FRAME_LEN],
    mel_bins: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn Fft<f32>>,
    buf: Vec<f32>,
    pub frames: VecDeque<[f32; NUM_MEL_BINS]>,
}

impl Default for KaldiFbank {
    fn default() -> Self {
        Self::new()
    }
}

impl KaldiFbank {
    pub fn new() -> Self {
        // Povey window: Hann^0.85, matching Kaldi / kaldi-native-fbank.
        let mut window = [0.0f32; FRAME_LEN];
        let step = 2.0 * PI / (FRAME_LEN - 1) as f32;
        for (i, slot) in window.iter_mut().enumerate() {
            *slot = (0.5 - 0.5 * (step * i as f32).cos()).powf(0.85);
        }

        let mel_low = mel_scale(LOW_FREQ);
        let mel_high = mel_scale(HIGH_FREQ);
        let mel_delta = (mel_high - mel_low) / (NUM_MEL_BINS + 1) as f32;
        let fft_bin_width = SAMPLE_RATE as f32 / FFT_SIZE as f32;

        let mut mel_bins = Vec::with_capacity(NUM_MEL_BINS);
        for bin in 0..NUM_MEL_BINS {
            let left_mel = mel_low + bin as f32 * mel_delta;
            let center_mel = mel_low + (bin + 1) as f32 * mel_delta;
            let right_mel = mel_low + (bin + 2) as f32 * mel_delta;
            let mut first = None;
            let mut weights = Vec::new();
            for k in 0..(FFT_SIZE / 2) {
                let mel = mel_scale(fft_bin_width * k as f32);
                let up = (mel - left_mel) / (center_mel - left_mel);
                let down = (right_mel - mel) / (right_mel - center_mel);
                let w = up.min(down);
                if w > 0.0 {
                    if first.is_none() {
                        first = Some(k);
                    }
                    weights.push(w);
                } else if first.is_some() {
                    break;
                }
            }
            mel_bins.push((first.unwrap_or(0), weights));
        }

        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);

        Self {
            window,
            mel_bins,
            fft,
            buf: Vec::new(),
            frames: VecDeque::new(),
        }
    }

    pub fn push_samples(&mut self, samples: &[f32]) {
        self.buf.extend_from_slice(samples);
        let mut fft_buf = [Complex::new(0.0f32, 0.0f32); FFT_SIZE];
        let mut windowed = [0.0f32; FRAME_LEN];
        let mut power = [0.0f32; FFT_SIZE / 2 + 1];

        while self.buf.len() >= FRAME_LEN {
            let frame = &self.buf[..FRAME_LEN];
            let mean = frame.iter().sum::<f32>() / FRAME_LEN as f32;
            for (dst, &src) in windowed.iter_mut().zip(frame) {
                *dst = src - mean;
            }
            for i in (1..FRAME_LEN).rev() {
                windowed[i] -= PREEMPH * windowed[i - 1];
            }
            windowed[0] -= PREEMPH * windowed[0];

            for i in 0..FRAME_LEN {
                fft_buf[i] = Complex::new(windowed[i] * self.window[i], 0.0);
            }
            fft_buf[FRAME_LEN..].fill(Complex::new(0.0, 0.0));
            self.fft.process(&mut fft_buf);

            for (p, c) in power.iter_mut().zip(&fft_buf[..=FFT_SIZE / 2]) {
                *p = c.norm_sqr();
            }

            let mut feat = [0.0f32; NUM_MEL_BINS];
            for (b, (first, weights)) in self.mel_bins.iter().enumerate() {
                let mut energy = 0.0f32;
                for (j, &w) in weights.iter().enumerate() {
                    energy += power[first + j] * w;
                }
                feat[b] = energy.max(f32::EPSILON).ln();
            }
            self.frames.push_back(feat);
            self.buf.drain(..FRAME_SHIFT);
        }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.frames.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_produces_expected_frame_count_and_finite_features() {
        let mut fbank = KaldiFbank::new();
        // 1 second = 16000 samples -> (16000 - 400)/160 + 1 = 98 frames
        fbank.push_samples(&vec![0.0; 16_000]);
        assert_eq!(fbank.frames.len(), 98);
        for frame in &fbank.frames {
            assert!(frame.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn pure_tone_concentrates_energy_in_expected_mel_band() {
        let mut fbank = KaldiFbank::new();
        let low_tone: Vec<f32> = (0..1600)
            .map(|i| (2.0 * PI * 400.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5)
            .collect();
        fbank.push_samples(&low_tone);
        let low_peak = fbank.frames[0]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;

        fbank.reset();
        let high_tone: Vec<f32> = (0..1600)
            .map(|i| (2.0 * PI * 4000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5)
            .collect();
        fbank.push_samples(&high_tone);
        let high_peak = fbank.frames[0]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;

        assert!(
            high_peak > low_peak + 20,
            "expected 4 kHz bin ({high_peak}) well above 400 Hz bin ({low_peak})"
        );
    }
}
