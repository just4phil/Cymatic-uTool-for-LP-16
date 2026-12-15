//! Sample rate conversion for the stereo export (e.g. songs at 48 kHz into a
//! WAV at 44.1 kHz): band-limited interpolation with a Kaiser-windowed sinc
//! (beta 9, about -90 dB), exact rational polyphase. The rates reduce to
//! `up / down` (48000 -> 44100: 147/160); every output frame uses one of
//! the `up` precomputed coefficient sets, so there is no drift and no
//! interpolation between table entries.
//!
//! The filter has 64 zero crossings of the narrower of the two Nyquist
//! limits on each side; its cutoff lies a little below that limit, so that
//! the transition band ends there (nothing above it folds back).
//!
//! Streaming: `process` takes the input block by block and returns what can
//! be computed, `finish` the rest. The output has exactly
//! `output_frames(input)` frames; the delay of the filter is compensated
//! (output frame 0 is input frame 0).

use std::f64::consts::PI;

/// Zero crossings on each side of the filter.
const ZERO_CROSSINGS: f64 = 64.0;
/// Kaiser window shape: about -90 dB stop band.
const KAISER_BETA: f64 = 9.0;
/// More phases than this (odd rates) are not supported.
const MAX_PHASES: u64 = 4096;
/// The input already used is removed from the buffer in chunks of this size.
const TRIM: usize = 1 << 14;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Modified Bessel function of the first kind, order 0 (series).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (k as f64 * k as f64);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Stereo resampler from one fixed rate to another.
pub struct Resampler {
    up: u64,
    down: u64,
    /// taps per output frame
    taps: usize,
    /// `up` coefficient sets of `taps` each
    table: Vec<f32>,
    /// input of both channels, from input frame `start` on (negative:
    /// the zeros before the first frame)
    buf: [Vec<f32>; 2],
    start: i64,
    /// input frames given so far
    input: u64,
    /// next output frame
    next: u64,
}

impl Resampler {
    /// A resampler `from` -> `to` Hz; None if a rate is 0 or the ratio
    /// needs more than 4096 phases.
    pub fn new(from: u32, to: u32) -> Option<Resampler> {
        if from == 0 || to == 0 {
            return None;
        }
        let g = gcd(from as u64, to as u64);
        let (up, down) = (to as u64 / g, from as u64 / g);
        if up > MAX_PHASES {
            return None;
        }
        // cutoff relative to the input Nyquist frequency
        let ratio = (up as f64 / down as f64).min(1.0);
        let half = (ZERO_CROSSINGS / ratio).ceil() as usize;
        let width = half as f64;
        // Kaiser's estimate of the transition band (A = stop band in dB,
        // N = filter length), relative to the input Nyquist frequency; the
        // cutoff (-6 dB) lies half of it below the narrower Nyquist limit
        let atten = KAISER_BETA / 0.1102 + 8.7;
        let transition = (atten - 8.0) / (2.285 * 2.0 * width * PI);
        let cutoff = (ratio - transition / 2.0).clamp(0.5 * ratio, ratio);
        let taps = 2 * half;
        let mut table = vec![0f32; up as usize * taps];
        let i0_beta = bessel_i0(KAISER_BETA);
        for p in 0..up as usize {
            let frac = p as f64 / up as f64;
            let row = &mut table[p * taps..(p + 1) * taps];
            let mut sum = 0.0;
            let mut vals = vec![0f64; taps];
            for (j, v) in vals.iter_mut().enumerate() {
                // distance from the output position to input frame j
                let t = frac + (half as f64 - 1.0 - j as f64);
                let x = cutoff * t;
                let sinc = if x.abs() < 1e-12 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let w = t / width;
                let window = if w.abs() >= 1.0 { 0.0 } else { bessel_i0(KAISER_BETA * (1.0 - w * w).sqrt()) / i0_beta };
                *v = cutoff * sinc * window;
                sum += *v;
            }
            // each phase passes DC with gain 1
            for (r, v) in row.iter_mut().zip(vals) {
                *r = (v / sum) as f32;
            }
        }
        let pre = vec![0f32; half];
        Some(Resampler { up, down, taps, table, buf: [pre.clone(), pre], start: -(half as i64), input: 0, next: 0 })
    }

    /// Output frames for `input` input frames: ceil(input * to / from).
    pub fn output_frames(&self, input: u64) -> u64 {
        (input * self.up).div_ceil(self.down)
    }

    /// Input frame and phase of output frame `n`.
    fn locate(&self, n: u64) -> (i64, usize) {
        let num = n * self.down;
        ((num / self.up) as i64, (num % self.up) as usize)
    }

    /// Compute output frames while `ready(n, i)` allows it.
    fn run(&mut self, out_l: &mut Vec<f32>, out_r: &mut Vec<f32>, limit: impl Fn(u64, i64) -> bool) {
        let half = (self.taps / 2) as i64;
        loop {
            let (i, p) = self.locate(self.next);
            if !limit(self.next, i) {
                break;
            }
            let at = (i - half + 1 - self.start) as usize;
            let c = &self.table[p * self.taps..(p + 1) * self.taps];
            let l = &self.buf[0][at..at + self.taps];
            let r = &self.buf[1][at..at + self.taps];
            let (mut sl, mut sr) = (0f32, 0f32);
            for ((c, l), r) in c.iter().zip(l).zip(r) {
                sl += c * l;
                sr += c * r;
            }
            out_l.push(sl);
            out_r.push(sr);
            self.next += 1;
        }
        // drop the input no output frame needs any more
        let (i, _) = self.locate(self.next);
        let used = (i - half + 1 - self.start).max(0) as usize;
        if used >= TRIM {
            for b in self.buf.iter_mut() {
                b.drain(..used);
            }
            self.start += used as i64;
        }
    }

    /// Give the next input block (`left` and `right` of the same length);
    /// the output frames that can be computed now are appended.
    pub fn process(&mut self, left: &[f32], right: &[f32], out_l: &mut Vec<f32>, out_r: &mut Vec<f32>) {
        self.buf[0].extend_from_slice(left);
        self.buf[1].extend_from_slice(right);
        self.input += left.len() as u64;
        let (input, half) = (self.input as i64, (self.taps / 2) as i64);
        // output frame n needs input frames up to i + half
        self.run(out_l, out_r, |_, i| i + half < input);
    }

    /// The input has ended: the remaining output frames are appended.
    pub fn finish(&mut self, out_l: &mut Vec<f32>, out_r: &mut Vec<f32>) {
        let zeros = vec![0f32; self.taps];
        self.buf[0].extend_from_slice(&zeros);
        self.buf[1].extend_from_slice(&zeros);
        let total = self.output_frames(self.input);
        self.run(out_l, out_r, |n, _| n < total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resample `input` (same on both channels) in blocks of `block`.
    fn convert(from: u32, to: u32, input: &[f32], block: usize) -> Vec<f32> {
        let mut r = Resampler::new(from, to).unwrap();
        let (mut l, mut rr) = (Vec::new(), Vec::new());
        for chunk in input.chunks(block) {
            r.process(chunk, chunk, &mut l, &mut rr);
        }
        r.finish(&mut l, &mut rr);
        assert_eq!(l, rr);
        assert_eq!(l.len() as u64, r.output_frames(input.len() as u64));
        l
    }

    fn sine(rate: u32, freq: f64, frames: usize, amp: f64) -> Vec<f32> {
        (0..frames).map(|n| (amp * (2.0 * PI * freq * n as f64 / rate as f64).sin()) as f32).collect()
    }

    /// RMS of `x` from `skip` to `len - skip`.
    fn rms(x: &[f32], skip: usize) -> f64 {
        let s = &x[skip..x.len() - skip];
        (s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
    }

    #[test]
    fn lengths_are_exact() {
        let r = Resampler::new(48000, 44100).unwrap();
        assert_eq!(r.output_frames(48000), 44100);
        assert_eq!(r.output_frames(1), 1);
        assert_eq!(r.output_frames(0), 0);
        assert_eq!(Resampler::new(44100, 48000).unwrap().output_frames(44100), 48000);
        assert!(Resampler::new(0, 48000).is_none());
        assert!(Resampler::new(48000, 44101).is_none(), "too many phases");
        assert_eq!(convert(48000, 44100, &[], 100).len(), 0);
    }

    #[test]
    fn a_sine_keeps_its_level_and_frequency() {
        for (from, to) in [(48000, 44100), (44100, 48000), (96000, 44100)] {
            let input = sine(from, 1000.0, from as usize, 0.5);
            let out = convert(from, to, &input, 4096);
            // compare with the ideal sine at the new rate
            let ideal = sine(to, 1000.0, out.len(), 0.5);
            let skip = 200;
            let err: Vec<f32> = out.iter().zip(&ideal).map(|(a, b)| a - b).collect();
            let snr = 20.0 * (rms(&ideal, skip) / rms(&err, skip)).log10();
            assert!(snr > 80.0, "{} -> {}: {} dB", from, to, snr);
        }
    }

    #[test]
    fn block_size_does_not_matter() {
        let input = sine(48000, 440.0, 50_000, 0.3);
        let a = convert(48000, 44100, &input, 4096);
        let b = convert(48000, 44100, &input, 77);
        let c = convert(48000, 44100, &input, 50_000);
        assert_eq!(a, b);
        assert_eq!(a, c);
    }

    #[test]
    fn frequencies_above_the_new_nyquist_are_removed() {
        // 23 kHz cannot exist at 44.1 kHz: it must not fold back to 21.1 kHz
        let input = sine(48000, 23000.0, 48000, 0.5);
        let out = convert(48000, 44100, &input, 4096);
        let level = 20.0 * (rms(&out, 500) / (0.5 / 2f64.sqrt())).log10();
        assert!(level < -70.0, "{} dB", level);
    }

    #[test]
    fn dc_passes_unchanged() {
        let input = vec![0.25f32; 20_000];
        let out = convert(44100, 48000, &input, 1000);
        for v in &out[300..out.len() - 300] {
            assert!((v - 0.25).abs() < 1e-5, "{}", v);
        }
    }
}
