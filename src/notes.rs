use crate::project::{Asset, RATE, frames};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub start: u16,
    pub end: u16,
    pub key: u8,
    pub velocity: u8,
}
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    pub notes: Vec<Note>,
    pub bright: bool,
}
impl Sketch {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.notes.len() <= 4096
                && self.notes.iter().all(|n| n.start < n.end
                    && n.end <= 256
                    && (24..=119).contains(&n.key)
                    && (1..=127).contains(&n.velocity)),
            "Invalid piano roll data"
        );
        Ok(())
    }
    pub fn put(&mut self, n: Note) {
        self.notes
            .retain(|old| old.key != n.key || n.end <= old.start || n.start >= old.end);
        if self.notes.len() < 4096 {
            self.notes.push(n)
        }
    }
    pub fn render(&self, bpm: u32) -> Result<Asset> {
        self.validate()?;
        ensure!(!self.notes.is_empty(), "Enter notes first");
        let step = 15. / bpm as f64;
        let end = self.notes.iter().map(|n| n.end).max().unwrap();
        let mut out = vec![[0f32; 2]; frames(end.div_ceil(16) as f64 * 16. * step)];
        for n in &self.notes {
            let start = frames(n.start as f64 * step);
            let stop = frames(n.end as f64 * step);
            let freq = 440. * 2f32.powf((n.key as f32 - 69.) / 12.);
            for (i, frame) in out[start..stop].iter_mut().enumerate() {
                let t = i as f32 / RATE as f32;
                let phase = std::f32::consts::TAU * freq * t;
                let env = (t * 250.).min(1.) * ((stop - start - i - 1) as f32 / 800.).min(1.);
                let tone = if self.bright {
                    phase.sin() + 0.28 * (phase * 2.).sin() + 0.11 * (phase * 3.).sin()
                } else {
                    phase.sin()
                };
                let v = tone * env * (n.velocity as f32 / 127.) * 0.19;
                for s in frame {
                    *s += v
                }
            }
        }
        for s in out.iter_mut().flatten() {
            *s = s.tanh()
        }
        Asset::from_frames("Piano roll".into(), out, None)
    }
    pub fn midi(&self, bpm: u32) -> Result<Vec<u8>> {
        self.validate()?;
        ensure!(!self.notes.is_empty(), "Enter notes first");
        let mut out = b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk".to_vec();
        let mut track = vec![0, 0xff, 0x51, 3];
        track.extend_from_slice(&(60_000_000 / bpm).to_be_bytes()[1..]);
        let mut events = Vec::new();
        for n in &self.notes {
            events.push((n.start, 0x90, n.key, n.velocity));
            events.push((n.end, 0x80, n.key, 0));
        }
        events.sort_unstable();
        let mut last = 0;
        for (step, code, key, vel) in events {
            let delta = (step - last) * 120;
            if delta >= 16384 {
                track.push((delta >> 14) as u8 | 128)
            }
            if delta >= 128 {
                track.push((delta >> 7) as u8 | 128)
            }
            track.extend_from_slice(&[(delta & 127) as u8, code, key, vel]);
            last = step;
        }
        track.extend_from_slice(&[0, 255, 47, 0]);
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend(track);
        Ok(out)
    }
}
