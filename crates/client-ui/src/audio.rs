//! Klingelton-Wiedergabe über SDL3-Audio (für eingehende DM-Anrufe).
//!
//! Ein dauerhaft offener Playback-Stream gibt Stille aus, bis [`RingPlayer::set`]
//! das Klingeln aktiviert; dann erzeugt der Callback eine klassische
//! Telefon-Kadenz (1 s Ton, 2 s Pause). Kein Audio-Asset nötig — der Ton wird
//! synthetisch generiert.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use sdl3::audio::{AudioCallback, AudioFormat, AudioSpec, AudioStream, AudioStreamWithCallback};
use sdl3::AudioSubsystem;

const SAMPLE_RATE: i32 = 44_100;

/// Tongenerator-Callback: erzeugt die Klingel-Kadenz, solange `ringing` gesetzt
/// ist — sonst Stille.
struct RingCallback {
    ringing: Arc<AtomicBool>,
    /// Phase des Sinus-Oszillators (0..1).
    phase: f32,
    /// Laufende Sample-Position (für die An/Aus-Kadenz).
    pos: u64,
}

impl AudioCallback<f32> for RingCallback {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        let ringing = self.ringing.load(Ordering::Relaxed);
        let period = (SAMPLE_RATE as u64) * 3; // 3 s Gesamtperiode
        let tone_len = SAMPLE_RATE as u64; // 1 s Ton
        let inc = 440.0 / SAMPLE_RATE as f32; // 440 Hz Grundton

        let mut out = Vec::<f32>::with_capacity(requested.max(0) as usize);
        for _ in 0..requested.max(0) {
            let in_tone = ringing && (self.pos % period) < tone_len;
            let sample = if in_tone {
                let v = (self.phase * std::f32::consts::TAU).sin();
                self.phase = (self.phase + inc) % 1.0;
                v * 0.18
            } else {
                self.phase = 0.0;
                0.0
            };
            out.push(sample);
            self.pos = self.pos.wrapping_add(1);
        }
        let _ = stream.put_data_f32(&out);
    }
}

/// Hält den Audio-Stream am Leben und schaltet das Klingeln über ein Atomic.
pub struct RingPlayer {
    ringing: Arc<AtomicBool>,
    // Müssen am Leben bleiben, solange geklingelt werden kann.
    _audio: AudioSubsystem,
    _stream: AudioStreamWithCallback<RingCallback>,
}

impl RingPlayer {
    /// Öffnet den (resumed) Playback-Stream. Liefert `None`, wenn kein
    /// Audio-Gerät verfügbar ist — Aufrufer behandeln Klingeln dann als no-op.
    #[must_use]
    pub fn new(audio: AudioSubsystem) -> Option<Self> {
        let ringing = Arc::new(AtomicBool::new(false));
        let spec = AudioSpec {
            freq: Some(SAMPLE_RATE),
            channels: Some(1),
            format: Some(AudioFormat::f32_sys()),
        };
        let callback = RingCallback {
            ringing: ringing.clone(),
            phase: 0.0,
            pos: 0,
        };
        let stream = audio.open_playback_stream(&spec, callback).ok()?;
        stream.resume().ok()?;
        Some(Self {
            ringing,
            _audio: audio,
            _stream: stream,
        })
    }

    /// Schaltet das Klingeln an/aus (nicht-blockierend, Echtzeit-sicher).
    pub fn set(&self, on: bool) {
        self.ringing.store(on, Ordering::Relaxed);
    }
}
