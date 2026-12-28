//! The host's sample rate and the voice's. Up to [`MAX_VOICE_RATE`] they are the same. Above it the
//! voice runs at half the host's rate and is interpolated up: the airway simulates at 88.2 or 96 kHz at
//! every usual rate (`oversample_for`), but a voice built for 176.4 or 192 kHz simulated there, and its
//! formants came out up to 6 % lower (F2 of a held "ah": 1444 Hz against 1529 Hz at 48 kHz).

use crate::core::{Core, Event, Transport};

/// The highest rate the voice runs at; a host above it gets the voice at half its rate, interpolated.
pub const MAX_VOICE_RATE: f64 = 100_000.0;

/// Half the interpolator's length, in voice samples: its delay.
const HALF: usize = 16;

/// Odd outputs' weights: a Blackman-windowed sinc at the half-sample points, summing to one.
fn weights() -> [f32; 2 * HALF] {
    let mut w = [0.0f64; 2 * HALF];
    for (k, x) in w.iter_mut().enumerate() {
        let u = k as f64 - HALF as f64 + 0.5;
        let t = std::f64::consts::PI * u;
        let r = (k as f64 + 0.5) / (2 * HALF) as f64;
        let window = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * r).cos() + 0.08 * (4.0 * std::f64::consts::PI * r).cos();
        *x = t.sin() / t * window;
    }
    let sum: f64 = w.iter().sum();
    w.map(|x| (x / sum) as f32)
}

/// The voice's samples, twice as many out: each input, then the point half a sample after it.
struct Upsampler {
    weights: [f32; 2 * HALF],
    /// the last `2 * HALF` inputs, oldest first
    history: [f32; 2 * HALF],
    /// an output from the last block that didn't fit in it
    spare: Option<f32>,
}

impl Upsampler {
    fn new() -> Self {
        Upsampler { weights: weights(), history: [0.0; 2 * HALF], spare: None }
    }

    /// Two outputs for `x`, `HALF` voice samples late.
    fn push(&mut self, x: f32) -> [f32; 2] {
        self.history.copy_within(1.., 0);
        self.history[2 * HALF - 1] = x;
        let odd = self.history.iter().zip(&self.weights).map(|(h, w)| h * w).sum();
        [self.history[HALF - 1], odd]
    }
}

/// How the host's blocks become the voice's.
pub struct HostRate {
    host: f64,
    up: Option<Upsampler>,
    /// the voice's samples for one block, when they are fewer than the host's
    voice: Vec<f32>,
}

impl HostRate {
    /// For a host at `host` Hz, in blocks of at most `max_block` samples.
    pub fn new(host: f64, max_block: usize) -> Self {
        let up = (host > MAX_VOICE_RATE).then(Upsampler::new);
        let voice = vec![0.0; if up.is_some() { max_block / 2 + 1 } else { 0 }];
        HostRate { host, up, voice }
    }

    /// The rate the voice runs at.
    pub fn voice_rate(&self) -> f64 {
        if self.up.is_some() { self.host / 2.0 } else { self.host }
    }

    /// The voice's samples in a host block of `n`.
    pub fn voice_samples(&self, n: usize) -> usize {
        match &self.up {
            Some(up) => n.saturating_sub(up.spare.is_some() as usize).div_ceil(2),
            None => n,
        }
    }

    /// The host's transport for a block of `n` samples, in the voice's samples.
    pub fn transport(&self, mut t: Transport, n: usize) -> Transport {
        if self.up.is_some() {
            t.samples_at = t.samples_at.map(|s| s.div_euclid(2));
            if t.beats.is_none() {
                t.position = t.position.map(|s| (s / 2.0).floor());
            }
        }
        t.samples = self.voice_samples(n);
        t
    }

    /// The latency the host is told: the voice's, in the host's samples, and the interpolator's.
    pub fn latency(&self, voice: u32) -> u32 {
        match self.up {
            Some(_) => 2 * voice + 2 * HALF as u32,
            None => voice,
        }
    }

    /// Clears the interpolator, as the voice is cleared.
    pub fn reset(&mut self) {
        if let Some(up) = self.up.as_mut() {
            up.history = [0.0; 2 * HALF];
            up.spare = None;
        }
    }

    /// Fills `out` (one host block): the voice rendered between the host's events, which `next`
    /// gives as (host sample in this block, event), in order. Returns what the voice rendered, at its
    /// own rate.
    pub fn render<'a>(&'a mut self, core: &mut Core, out: &'a mut [f32], mut next: impl FnMut() -> Option<(usize, Option<Event>)>) -> &'a [f32] {
        let n = out.len();
        let Some(up) = self.up.as_mut().filter(|_| n > 0) else {
            // the voice at the host's rate, split at each event
            let mut at = 0;
            while let Some((t, ev)) = next() {
                let t = t.min(n);
                if t > at {
                    core.render(&mut out[at..t]);
                    at = t;
                }
                if let Some(e) = ev {
                    core.event(e);
                }
            }
            if at < n {
                core.render(&mut out[at..n]);
            }
            return out;
        };
        let spare = up.spare.is_some() as usize;
        let k = (n - spare).div_ceil(2);
        let voice = &mut self.voice[..k];
        // an event at host sample t is heard from the first voice sample whose outputs come at or after t
        let mut at = 0;
        while let Some((t, ev)) = next() {
            let v = (t.min(n).saturating_sub(spare)).div_ceil(2).min(k);
            if v > at {
                core.render(&mut voice[at..v]);
                at = v;
            }
            if let Some(e) = ev {
                core.event(e);
            }
        }
        if at < k {
            core.render(&mut voice[at..k]);
        }
        let mut j = 0;
        if let Some(x) = up.spare.take() {
            out[0] = x;
            j = 1;
        }
        for &x in voice.iter() {
            let [a, b] = up.push(x);
            out[j] = a;
            if j + 1 < n {
                out[j + 1] = b;
            } else {
                up.spare = Some(b);
            }
            j += 2;
        }
        voice
    }
}
