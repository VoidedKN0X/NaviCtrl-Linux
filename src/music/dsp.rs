// SPDX-License-Identifier: GPL-3.0-only
//! The sound inside the player (ParamEq.kt, ParamEqProcessor.kt, AudioFx.kt): the equalizer with its
//! presets and bass boost, the parametric equalizer, ReplayGain and the crossfade ramps, all as
//! NaviCtrl's own filters on the decoded audio, so they work the same on any output (speaker,
//! headphones, Bluetooth).
//!
//! The filters are Robert Bristow-Johnson's Audio EQ Cookbook biquads (peaking, low shelf, high
//! shelf), run on 32-bit float samples in a buffer probe of the player's audio filter.

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gst::prelude::*;

use crate::data::prefs::{PEQ_MIN_PREAMP_TENTHS, PeqBand, PeqType, Prefs};
use crate::i18n::t;

/// One second-order section, normalised so a0 is 1.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    /// How much this section raises or lowers a tone of `hz`, in dB.
    pub fn gain_db_at(&self, hz: f64, rate: f64) -> f64 {
        let w = 2.0 * PI * hz / rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let num_re = self.b0 + self.b1 * c1 + self.b2 * c2;
        let num_im = -(self.b1 * s1 + self.b2 * s2);
        let den_re = 1.0 + self.a1 * c1 + self.a2 * c2;
        let den_im = -(self.a1 * s1 + self.a2 * s2);
        let num = num_re * num_re + num_im * num_im;
        let den = den_re * den_re + den_im * den_im;
        if num <= 0.0 || den <= 0.0 { 0.0 } else { 10.0 * (num / den).log10() }
    }
}

/// The filter for a band at `rate` (frequency kept below 45 % of the sample rate).
pub fn biquad(kind: PeqType, hz: f64, gain_db: f64, q: f64, rate: f64) -> Biquad {
    let a = 10f64.powf(gain_db / 40.0);
    let f = hz.min(rate * 0.45);
    let w0 = 2.0 * PI * f / rate;
    let cosw = w0.cos();
    let alpha = w0.sin() / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2) = match kind {
        PeqType::Peak => (1.0 + alpha * a, -2.0 * cosw, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cosw, 1.0 - alpha / a),
        PeqType::LowShelf => {
            let r = 2.0 * a.sqrt() * alpha;
            (a * ((a + 1.0) - (a - 1.0) * cosw + r), 2.0 * a * ((a - 1.0) - (a + 1.0) * cosw), a * ((a + 1.0) - (a - 1.0) * cosw - r), (a + 1.0) + (a - 1.0) * cosw + r, -2.0 * ((a - 1.0) + (a + 1.0) * cosw), (a + 1.0) + (a - 1.0) * cosw - r)
        }
        PeqType::HighShelf => {
            let r = 2.0 * a.sqrt() * alpha;
            (a * ((a + 1.0) + (a - 1.0) * cosw + r), -2.0 * a * ((a - 1.0) + (a + 1.0) * cosw), a * ((a + 1.0) + (a - 1.0) * cosw - r), (a + 1.0) - (a - 1.0) * cosw + r, 2.0 * ((a - 1.0) - (a + 1.0) * cosw), (a + 1.0) - (a - 1.0) * cosw - r)
        }
    };
    Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}

fn band_biquad(b: &PeqBand, rate: f64) -> Biquad {
    let b = b.clean();
    biquad(b.kind, b.hz as f64, b.gain_tenths as f64 / 10.0, b.q_hundredths as f64 / 100.0, rate)
}

/// The parametric equalizer's gain at `hz` in dB: every band plus the preamp (the curve on screen).
pub fn response_db(bands: &[PeqBand], preamp_tenths: i32, hz: f64) -> f64 {
    preamp_tenths as f64 / 10.0 + bands.iter().filter(|b| b.gain_tenths != 0).map(|b| band_biquad(b, 48_000.0).gain_db_at(hz, 48_000.0)).sum::<f64>()
}

/// The highest point of the curve (20 Hz to 20 kHz): above 0 dB loud passages can distort.
pub fn peak_db(bands: &[PeqBand], preamp_tenths: i32) -> f64 {
    (0..=120).map(|i| response_db(bands, preamp_tenths, 20.0 * 1000f64.powf(i as f64 / 120.0))).fold(-1000.0, f64::max)
}

// ---------------------------------------------------------------- the equalizer and its presets

/// The equalizer's bands (Hz), the same five as Android's built-in equalizer.
pub const EQ_HZ: [i32; 5] = [60, 230, 910, 3600, 14_000];
/// Band levels in millibels.
pub const EQ_MIN: i32 = -1500;
pub const EQ_MAX: i32 = 1500;
const EQ_Q: f64 = 0.96;

/// The built-in presets (Android's): name and band levels in millibels.
pub fn presets() -> Vec<(&'static str, [i32; 5])> {
    vec![
        (t("Normal"), [300, 0, 0, 0, 300]),
        (t("Classical"), [500, 300, -200, 400, 400]),
        (t("Dance"), [600, 0, 200, 400, 100]),
        (t("Flat"), [0, 0, 0, 0, 0]),
        (t("Folk"), [300, 0, 0, 200, -100]),
        (t("Heavy Metal"), [400, 100, 900, 300, 0]),
        (t("Hip Hop"), [500, 300, 0, 100, 300]),
        (t("Jazz"), [400, 200, -200, 200, 500]),
        (t("Pop"), [-100, 200, 500, 100, -200]),
        (t("Rock"), [500, 300, -100, 300, 500]),
    ]
}

/// The band levels heard: the preset's, or your own.
pub fn eq_levels(p: &Prefs) -> Vec<i32> {
    let ps = presets();
    if p.eq_preset >= 0 && (p.eq_preset as usize) < ps.len() {
        return ps[p.eq_preset as usize].1.to_vec();
    }
    (0..EQ_HZ.len()).map(|i| p.eq_bands.get(i).copied().unwrap_or(0).clamp(EQ_MIN, EQ_MAX)).collect()
}

/// Bass boost: a low shelf, up to 12 dB at full strength.
fn bass_band(strength: i32) -> (PeqType, f64, f64, f64) {
    (PeqType::LowShelf, 100.0, strength.clamp(0, 1000) as f64 / 1000.0 * 12.0, 0.71)
}

// ---------------------------------------------------------------- what plays now

#[derive(Clone, Debug, Default, PartialEq)]
struct Design {
    /// (kind, Hz, dB, Q) for every active section.
    sections: Vec<(PeqType, f64, f64, f64)>,
    /// Linear gain before the bands (the parametric preamp).
    pre: f64,
}

static DESIGN: Mutex<Option<Arc<Design>>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(1);
/// ReplayGain × crossfade, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0x3F80_0000);

fn design_of(eq_on: bool, levels: &[i32], bass: i32, peq_on: bool, preamp_tenths: i32, bands: &[PeqBand]) -> Design {
    let mut d = Design { sections: vec![], pre: 1.0 };
    if eq_on {
        for (i, hz) in EQ_HZ.iter().enumerate() {
            let mb = levels.get(i).copied().unwrap_or(0);
            if mb != 0 {
                d.sections.push((PeqType::Peak, *hz as f64, mb as f64 / 100.0, EQ_Q));
            }
        }
        if bass > 0 {
            d.sections.push(bass_band(bass));
        }
    }
    if peq_on {
        d.pre = 10f64.powf(preamp_tenths.clamp(PEQ_MIN_PREAMP_TENTHS, 0) as f64 / 200.0);
        for b in bands.iter().filter(|b| b.gain_tenths != 0) {
            let b = b.clean();
            d.sections.push((b.kind, b.hz as f64, b.gain_tenths as f64 / 10.0, b.q_hundredths as f64 / 100.0));
        }
    }
    d
}

fn set_design(d: Design) {
    let mut g = DESIGN.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_deref() != Some(&d) {
        *g = Some(Arc::new(d));
        GENERATION.fetch_add(1, Ordering::SeqCst);
    }
}

/// The settings as they are now (called at start and on every change).
pub fn apply(p: &Prefs) {
    set_design(design_of(p.eq_enabled, &eq_levels(p), p.bass_boost, p.peq_enabled, p.peq_preamp, &p.peq()));
}

/// Heard straight away while a slider moves (saved when it's let go).
pub fn preview(p: &Prefs) {
    apply(p);
}

/// The ReplayGain and crossfade gain (linear) for the samples from now on.
pub fn set_gain(g: f32) {
    GAIN.store(g.clamp(0.0, 8.0).to_bits(), Ordering::Relaxed);
}

struct Processor {
    generation: u64,
    rate: f64,
    channels: usize,
    coefs: Vec<Biquad>,
    /// Per section and channel: x1, x2, y1, y2.
    state: Vec<[f64; 4]>,
    pre: f64,
    gain: f32,
}

impl Processor {
    fn configure(&mut self, rate: f64, channels: usize) {
        let generation_now = GENERATION.load(Ordering::SeqCst);
        if generation_now == self.generation && rate == self.rate && channels == self.channels {
            return;
        }
        let d = DESIGN.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
        let coefs: Vec<Biquad> = d.sections.iter().map(|(k, hz, db, q)| biquad(*k, *hz, *db, *q, rate)).collect();
        // Keep the filters' memory when only values changed, so a slider doesn't click.
        if coefs.len() != self.coefs.len() || channels != self.channels || rate != self.rate {
            self.state = vec![[0.0; 4]; coefs.len() * channels.max(1)];
        }
        self.coefs = coefs;
        self.pre = d.pre;
        self.rate = rate;
        self.channels = channels;
        self.generation = generation_now;
    }

    fn run(&mut self, data: &mut [u8]) {
        let target = f32::from_bits(GAIN.load(Ordering::Relaxed));
        let ch = self.channels.max(1);
        let frames = data.len() / 4 / ch;
        if self.coefs.is_empty() && self.pre == 1.0 && target == 1.0 && self.gain == 1.0 {
            return;
        }
        let start_gain = self.gain;
        for f in 0..frames {
            // A short ramp to the new gain, so a change never clicks.
            let g = if frames > 1 { start_gain + (target - start_gain) * (f as f32 / (frames - 1) as f32) } else { target };
            for c in 0..ch {
                let at = (f * ch + c) * 4;
                let mut x = f32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as f64 * self.pre;
                for (s, q) in self.coefs.iter().enumerate() {
                    let st = &mut self.state[s * ch + c];
                    let y = q.b0 * x + q.b1 * st[0] + q.b2 * st[1] - q.a1 * st[2] - q.a2 * st[3];
                    st[1] = st[0];
                    st[0] = x;
                    st[3] = st[2];
                    st[2] = y;
                    x = y;
                }
                let out = ((x as f32) * g).clamp(-1.0, 1.0);
                data[at..at + 4].copy_from_slice(&out.to_le_bytes());
            }
        }
        self.gain = target;
        // Denormals and silence: reset rather than carry tiny numbers forever.
        for st in self.state.iter_mut() {
            for v in st.iter_mut() {
                if v.abs() < 1e-25 {
                    *v = 0.0;
                }
            }
        }
    }
}

/// The audio filter for playbin: converts to 32-bit float and runs the filters on every buffer.
pub fn filter_bin() -> Option<gst::Element> {
    let bin = gst::Bin::with_name("navictrl-dsp");
    let conv = gst::ElementFactory::make("audioconvert").build().ok()?;
    let caps = gst::ElementFactory::make("capsfilter").property("caps", gst::Caps::builder("audio/x-raw").field("format", "F32LE").field("layout", "interleaved").build()).build().ok()?;
    let conv2 = gst::ElementFactory::make("audioconvert").build().ok()?;
    bin.add_many([&conv, &caps, &conv2]).ok()?;
    gst::Element::link_many([&conv, &caps, &conv2]).ok()?;
    let sink = gst::GhostPad::with_target(&conv.static_pad("sink")?).ok()?;
    let src = gst::GhostPad::with_target(&conv2.static_pad("src")?).ok()?;
    bin.add_pad(&sink).ok()?;
    bin.add_pad(&src).ok()?;
    let pad = caps.static_pad("src")?;
    let proc = Mutex::new(Processor { generation: 0, rate: 0.0, channels: 0, coefs: vec![], state: vec![], pre: 1.0, gain: 1.0 });
    pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let Some(caps) = pad.current_caps() else { return gst::PadProbeReturn::Ok };
        let Some(s) = caps.structure(0) else { return gst::PadProbeReturn::Ok };
        let rate = s.get::<i32>("rate").unwrap_or(48_000) as f64;
        let channels = s.get::<i32>("channels").unwrap_or(2).max(1) as usize;
        if let Some(gst::PadProbeData::Buffer(buffer)) = info.data.as_mut() {
            let mut p = proc.lock().unwrap_or_else(|e| e.into_inner());
            p.configure(rate, channels);
            let b = buffer.make_mut();
            if let Ok(mut map) = b.map_writable() {
                p.run(map.as_mut_slice());
            }
        }
        gst::PadProbeReturn::Ok
    });
    Some(bin.upcast())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_band_gain() {
        let b = PeqBand { kind: PeqType::Peak, hz: 1000, gain_tenths: 60, q_hundredths: 100 };
        let g = band_biquad(&b, 48_000.0).gain_db_at(1000.0, 48_000.0);
        assert!((g - 6.0).abs() < 0.01, "{g}");
        let far = band_biquad(&b, 48_000.0).gain_db_at(20.0, 48_000.0);
        assert!(far.abs() < 0.2);
    }

    #[test]
    fn shelves() {
        let low = biquad(PeqType::LowShelf, 100.0, 9.0, 0.71, 48_000.0);
        assert!((low.gain_db_at(20.0, 48_000.0) - 9.0).abs() < 0.5);
        assert!(low.gain_db_at(10_000.0, 48_000.0).abs() < 0.1);
        let high = biquad(PeqType::HighShelf, 5000.0, -6.0, 0.71, 48_000.0);
        assert!((high.gain_db_at(18_000.0, 48_000.0) + 6.0).abs() < 0.5);
    }

    #[test]
    fn curve_peak() {
        let bands = vec![PeqBand { kind: PeqType::Peak, hz: 1000, gain_tenths: 60, q_hundredths: 100 }];
        assert!((peak_db(&bands, -20) - 4.0).abs() < 0.1);
    }

    #[test]
    fn processor_passes_and_filters() {
        set_design(design_of(false, &[], 0, false, 0, &[]));
        let mut p = Processor { generation: 0, rate: 0.0, channels: 0, coefs: vec![], state: vec![], pre: 1.0, gain: 1.0 };
        p.configure(48_000.0, 2);
        let mut data: Vec<u8> = [0.5f32, -0.25].iter().flat_map(|x| x.to_le_bytes()).collect();
        p.run(&mut data);
        assert_eq!(f32::from_le_bytes([data[0], data[1], data[2], data[3]]), 0.5);
    }
}
