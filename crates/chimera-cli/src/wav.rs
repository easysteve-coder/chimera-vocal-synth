//! Mono WAV output, as `tools/lib/wav.ts` wrote it: 16-bit PCM, non-finite samples as 0, clamped
//! to [−1, 1], `Math.round(v · 32767)`. `--float` writes 32-bit IEEE float instead (the engine's
//! samples exactly, for comparisons). [`read`] takes what a recorder writes (`chimera match`).

use chimera::math::js_round;
use std::path::Path;

pub fn write(path: &str, x: &[f32], sample_rate: u32, float: bool) -> std::io::Result<()> {
    let (format, bytes_per_sample): (u16, u32) = if float { (3, 4) } else { (1, 2) };
    let data_bytes = x.len() as u32 * bytes_per_sample;
    let mut b = Vec::with_capacity(44 + data_bytes as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&format.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&sample_rate.to_le_bytes());
    b.extend_from_slice(&(sample_rate * bytes_per_sample).to_le_bytes());
    b.extend_from_slice(&(bytes_per_sample as u16).to_le_bytes());
    b.extend_from_slice(&(bytes_per_sample as u16 * 8).to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in x {
        if float {
            b.extend_from_slice(&s.to_le_bytes());
        } else {
            let mut v = s as f64;
            if !v.is_finite() {
                v = 0.0;
            }
            v = v.clamp(-1.0, 1.0);
            b.extend_from_slice(&(js_round(v * 32767.0) as i16).to_le_bytes());
        }
    }
    if let Some(dir) = Path::new(path).parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, b)
}

/// Mono samples (channels averaged) and the rate of a WAV: PCM of 8, 16, 24 or 32 bits, or float of
/// 32 or 64, plain or `WAVE_FORMAT_EXTENSIBLE`.
pub fn read(path: &str) -> Result<(Vec<f64>, f64), String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let bad = || format!("{path}: not a WAV file (RIFF/WAVE with fmt and data chunks)");
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad());
    }
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    // (format tag, channels, rate, bits per sample)
    let mut fmt: Option<(u16, usize, u32, usize)> = None;
    let mut data: Option<&[u8]> = None;
    let mut p = 12;
    while p + 8 <= b.len() {
        let size = u32_at(p + 4) as usize;
        let body = &b[p + 8..(p + 8 + size).min(b.len())];
        match &b[p..p + 4] {
            b"fmt " if body.len() >= 16 => {
                let mut tag = u16_at(p + 8);
                if tag == 0xFFFE && body.len() >= 26 {
                    tag = u16_at(p + 8 + 24);
                }
                fmt = Some((tag, u16_at(p + 10) as usize, u32_at(p + 12), u16_at(p + 22) as usize));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        p += 8 + size + (size & 1);
    }
    let ((tag, ch, rate, bits), data) = (fmt.ok_or_else(bad)?, data.ok_or_else(bad)?);
    let bytes = bits / 8;
    if ch == 0 || bytes == 0 || rate == 0 {
        return Err(bad());
    }
    let sample = |s: &[u8]| -> Option<f64> {
        Some(match (tag, bits) {
            (1, 8) => (s[0] as f64 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f64 / 8_388_608.0,
            (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 / 2_147_483_648.0,
            (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
            (3, 64) => f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]),
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(data.len() / (bytes * ch));
    for frame in data.chunks_exact(bytes * ch) {
        let mut s = 0.0;
        for c in frame.chunks_exact(bytes) {
            s += sample(c).ok_or_else(|| format!("{path}: unsupported sample format {tag}/{bits}-bit"))?;
        }
        let v = s / ch as f64;
        out.push(if v.is_finite() { v } else { 0.0 });
    }
    Ok((out, rate as f64))
}
