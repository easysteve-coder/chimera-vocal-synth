//! Self-oscillating vocal folds: the two-mass model (Ishizaka & Flanagan 1972), each fold its own
//! pair of masses so the two sides can differ (Steinecke & Herzel 1995, JASA 97, 1874).
//!
//! The parametric glottis (`glottis.rs`) draws a pulse it is told to; these folds swing because
//! the air drives them: the pressure in the glottis pushes the lower masses apart, the upper ones
//! follow a little later through their coupling, and the flow's suction and the collision close
//! them again. Whatever loads them (the pressure above them, a tension that differs between
//! the sides) changes how they swing, which is how real folds go into subharmonics and
//! chaos: with an asymmetry between the sides this model passes through period doubling into
//! irregular vibration (Steinecke & Herzel 1995), and the pressure the network feeds back from
//! the tract above (a narrowed epilarynx, folds above it shutting) acts on it as on real folds.
//!
//! Units are cgs (g, cm, s, dyn), as in the airway network.

use crate::math::{PI, clamp, exp, js_max, js_min, sqrt};

/// Ishizaka & Flanagan 1972, the classic values: masses (g), stiffnesses (dyn/cm), coupling,
/// thicknesses (cm), and the damping ratios open and in contact.
const M1: f64 = 0.125;
const M2: f64 = 0.025;
const K1: f64 = 80_000.0;
const K2: f64 = 8_000.0;
const KC: f64 = 25_000.0;
const D1: f64 = 0.25;
const D2: f64 = 0.05;
const ZETA1: f64 = 0.1;
const ZETA2: f64 = 0.6;
/// in contact, the masses are damped harder (IF: ζ + 1) and pushed back (c = 3k)
const ZETA_CONTACT: f64 = 1.0;
const C_CONTACT: f64 = 3.0;
/// the shortest period the detector takes (s): above the highest sung note (1100 Hz)
const MIN_PERIOD: f64 = 1.0 / 1500.0;
/// the lower masses' offset at rest (cm)
const START: f64 = 0.002;

#[derive(Clone, Debug)]
pub struct TwoMassFolds {
    /// displacements (cm, + away from the midline) and velocities: [lower left, upper left,
    /// lower right, upper right]
    x: [f64; 4],
    v: [f64; 4],
    dt: f64,
    /// the opening's area (cm²) last computed
    pub area: f64,
    /// per-cycle pitch measurement: samples since the last opening, and the measured period (s)
    since_open: f64,
    was_open: bool,
    mean: f64,
    mean_coef: f64,
    /// the opening's typical swing about its mean (for the detector's hysteresis)
    dev: f64,
    pub period: f64,
    /// cycles measured so far
    pub cycles: u64,
}

/// What the folds are set to (all per sample, cheap to change).
#[derive(Clone, Copy, Debug)]
pub struct TwoMassParams {
    /// tension factor Q (masses / Q, stiffnesses · Q): the rate scales with it
    pub q: f64,
    /// the left fold's tension against the right's (1: symmetric; Steinecke & Herzel's Q_l/Q_r)
    pub asym: f64,
    /// fold length (cm)
    pub length: f64,
    /// resting opening of each section (cm², across both folds): the posture's adduction
    pub rest: f64,
}

impl TwoMassFolds {
    pub fn new(fs: f64) -> Self {
        let mut f = TwoMassFolds { x: [0.0; 4], v: [0.0; 4], dt: 1.0 / fs, area: 0.0, since_open: 0.0, was_open: false, mean: 0.0, mean_coef: 1.0 - exp(-60.0 * PI / fs), dev: 0.0, period: 0.0, cycles: 0 };
        f.reset();
        f
    }

    /// Back to rest, the lower masses a hair apart: perfectly at rest and symmetric, the flow
    /// through a parallel channel pushes neither way and nothing starts (real folds never are).
    pub fn reset(&mut self) {
        self.x = [START, 0.0, START, 0.0];
        self.v = [0.0; 4];
        self.area = 0.0;
        self.since_open = 0.0;
        self.was_open = false;
        self.mean = 0.0;
        self.dev = 0.0;
        self.period = 0.0;
        self.cycles = 0;
    }

    /// One sample. `ps` the pressure below the folds, `pe` above them (dyn/cm²). Returns the
    /// glottal opening (cm², ≥ 0).
    #[inline]
    pub fn next(&mut self, ps: f64, pe: f64, p: &TwoMassParams) -> f64 {
        if !(ps.is_finite() && pe.is_finite() && p.q.is_finite() && p.asym.is_finite() && p.rest.is_finite()) {
            self.reset();
            return 0.0;
        }
        let l = js_max(0.1, p.length);
        let q = clamp(p.q, 0.2, 8.0);
        let rest = js_max(0.0, p.rest);
        // the sections' openings: the rest, plus both folds' excursions along their length
        let a1 = rest + l * (self.x[0] + self.x[2]);
        let a2 = rest + l * (self.x[1] + self.x[3]);
        let amin = js_min(a1, a2);
        // pressures on the masses: Bernoulli up to the narrowest section, the flow separating
        // there (pressure above beyond it); a closed section takes the full pressure below it
        let dp = ps - pe;
        let (p1, p2) = if amin > 0.0 {
            let r = amin / a1;
            let p1 = pe + dp * (1.0 - r * r);
            (p1, pe)
        } else if a1 > 0.0 {
            // the upper section closed: the lower one is a pocket at the pressure below
            (ps, ps)
        } else {
            (ps, pe)
        };
        let sides = [(clamp(p.asym, 0.25, 4.0), 0usize), (1.0, 2usize)];
        for (qs, i) in sides {
            let qq = q * qs;
            let (m1, m2) = (M1 / qq, M2 / qq);
            let (k1, k2, kc) = (K1 * qq, K2 * qq, KC * qq);
            let (x1, x2, v1, v2) = (self.x[i], self.x[i + 1], self.v[i], self.v[i + 1]);
            let contact1 = a1 <= 0.0;
            let contact2 = a2 <= 0.0;
            let z1 = ZETA1 + if contact1 { ZETA_CONTACT } else { 0.0 };
            let z2 = ZETA2 + if contact2 { ZETA_CONTACT } else { 0.0 };
            let r1 = 2.0 * z1 * sqrt(m1 * k1);
            let r2 = 2.0 * z2 * sqrt(m2 * k2);
            // the collision pushes back as the tissue is compressed (each side takes half)
            let c1 = if contact1 { -C_CONTACT * k1 * a1 / (2.0 * l) } else { 0.0 };
            let c2 = if contact2 { -C_CONTACT * k2 * a2 / (2.0 * l) } else { 0.0 };
            let f1 = l * D1 * p1 - r1 * v1 - k1 * x1 - kc * (x1 - x2) + c1;
            let f2 = l * D2 * p2 - r2 * v2 - k2 * x2 - kc * (x2 - x1) + c2;
            // semi-implicit Euler: velocities first, then positions with the new velocities
            let v1n = v1 + self.dt * f1 / m1;
            let v2n = v2 + self.dt * f2 / m2;
            self.v[i] = v1n;
            self.v[i + 1] = v2n;
            self.x[i] = x1 + self.dt * v1n;
            self.x[i + 1] = x2 + self.dt * v2n;
        }
        // a runaway (cm, cm/s far past any fold's) starts over from rest
        if !(self.x.iter().all(|z| z.is_finite() && z.abs() < 2.0) && self.v.iter().all(|z| z.is_finite() && z.abs() < 2.0e4)) {
            self.reset();
            return 0.0;
        }
        let a = js_max(0.0, amin);
        // The period, from one opening to the next: a rise through the running mean by a quarter
        // of the typical swing, re-armed only once the opening has fallen as far below it (small
        // ripples on one opening don't count). Shorter than the highest sung note's period, a
        // rise is a ripple and the clock runs on; with no opening for 50 ms there is no period.
        self.since_open += self.dt;
        self.mean += self.mean_coef * (a - self.mean);
        self.dev += self.mean_coef * ((a - self.mean).abs() - self.dev);
        let h = 0.25 * self.dev;
        if !self.was_open && a > self.mean + h && self.dev > 1e-5 {
            if self.since_open >= MIN_PERIOD {
                self.period = self.since_open;
                self.cycles += 1;
                self.since_open = 0.0;
                self.was_open = true;
            }
        } else if self.was_open && a < self.mean - h {
            self.was_open = false;
        }
        if self.since_open > 0.05 {
            self.period = 0.0;
        }
        self.area = a;
        a
    }

    /// How many of the states are denormal (for tests: none should be).
    pub fn denormal_states(&self) -> usize {
        self.x.iter().chain(self.v.iter()).chain([&self.mean, &self.dev]).filter(|z| crate::airway::network::is_denormal(**z)).count()
    }

    /// Zero the states that have decayed to nothing (at control rate).
    pub fn flush_tiny(&mut self) {
        use crate::airway::network::tiny;
        for z in self.x.iter_mut().chain(self.v.iter_mut()) {
            tiny(z);
        }
        tiny(&mut self.mean);
        tiny(&mut self.dev);
    }
}
