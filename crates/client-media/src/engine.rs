//! Media-Worker: besitzt die LiveKit-`Room`-Verbindung und übersetzt zwischen
//! [`MediaCommand`]/[`MediaEvent`] und dem SDK.
//!
//! Läuft in einem eigenen Thread mit einer **Multi-Thread**-tokio-Runtime
//! (libwebrtc braucht mehr als einen Worker-Thread). Eine zentrale `select!`-
//! Schleife verarbeitet Steuerbefehle und Raum-Events; pro abonniertem
//! Remote-Video-Track läuft eine Reader-Task, die Frames als RGBA in den
//! geteilten [`VideoFrameBuffer`] schreibt.

use std::collections::HashMap;

use crossbeam_channel::Sender;
use futures_util::StreamExt;
use livekit::options::TrackPublishOptions;
use livekit::prelude::*;
use livekit::track::RemoteTrack;
use livekit::webrtc::video_frame::VideoFormatType;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use crate::{MediaCommand, MediaEvent, ParticipantInfo, VideoFrameBuffer};

/// Einstieg des Worker-Threads: baut die Runtime und fährt die Schleife.
pub fn run_worker(
    cmd_rx: UnboundedReceiver<MediaCommand>,
    event_tx: Sender<MediaEvent>,
    frames: VideoFrameBuffer,
) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let _ = event_tx.send(MediaEvent::Failed(format!("Runtime-Fehler: {e}")));
            return;
        }
    };
    rt.block_on(run(cmd_rx, event_tx, frames));
}

/// Aktive Raum-Sitzung (alles, was zwischen Connect und Disconnect lebt).
struct Session {
    room: Room,
    events: UnboundedReceiver<RoomEvent>,
    /// Veröffentlichter Mikrofon-Track (für Mute-Toggle gehalten).
    mic: Option<LocalAudioTrack>,
    /// ADM-Handle (Mikrofon-Capture + Lautsprecher-Wiedergabe). Beim Drop wird
    /// die Plattform-Audio-Schicht automatisch deaktiviert.
    _audio: Option<PlatformAudio>,
    /// Reader-Tasks je Remote-Video-Track (Key = Teilnehmer-Identity).
    video_tasks: HashMap<String, JoinHandle<()>>,
    /// Inkrementell gepflegter Teilnehmer-Zustand (Key = Identity).
    participants: HashMap<String, ParticipantInfo>,
}

async fn run(
    mut cmd_rx: UnboundedReceiver<MediaCommand>,
    event_tx: Sender<MediaEvent>,
    frames: VideoFrameBuffer,
) {
    let mut session: Option<Session> = None;

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(MediaCommand::Connect { url, token, video }) => {
                        teardown(&mut session, &frames).await;
                        match connect(&url, &token, video, &frames).await {
                            Ok(s) => {
                                session = Some(s);
                                let _ = event_tx.send(MediaEvent::Connected);
                            }
                            Err(e) => {
                                let _ = event_tx.send(MediaEvent::Failed(e));
                            }
                        }
                    }
                    Some(MediaCommand::Disconnect) => {
                        teardown(&mut session, &frames).await;
                        let _ = event_tx.send(MediaEvent::Disconnected);
                    }
                    Some(MediaCommand::SetMicEnabled(on)) => {
                        if let Some(s) = &session {
                            if let Some(mic) = &s.mic {
                                mic.rtc_track().set_enabled(on);
                            }
                        }
                    }
                    Some(MediaCommand::SetCameraEnabled(_on)) => {
                        // Lokale Kamera-Aufnahme (Capture via z. B. nokhwa, RGBA→I420
                        // über livekit::webrtc::native::yuv_helper, dann
                        // NativeVideoSource publishen) ist als isolierter Folgeschritt
                        // vorgesehen. Der Empfang von Remote-Video funktioniert bereits.
                        tracing::info!("SetCameraEnabled: lokale Kamera noch nicht implementiert");
                    }
                    Some(MediaCommand::Shutdown) | None => {
                        teardown(&mut session, &frames).await;
                        break;
                    }
                }
            }

            ev = next_event(&mut session) => {
                match ev {
                    Some(ev) => handle_room_event(ev, &mut session, &frames, &event_tx),
                    None => {
                        // Raum-Event-Strom endete → als Disconnect behandeln.
                        if session.is_some() {
                            teardown(&mut session, &frames).await;
                            let _ = event_tx.send(MediaEvent::Disconnected);
                        }
                    }
                }
            }
        }
    }
}

/// Wartet auf das nächste Raum-Event der aktiven Sitzung; ohne Sitzung „pending"
/// (blockiert nie den `select!`-Arm fälschlich).
async fn next_event(session: &mut Option<Session>) -> Option<RoomEvent> {
    match session {
        Some(s) => s.events.recv().await,
        None => std::future::pending().await,
    }
}

/// Verbindet zum LiveKit-Raum und veröffentlicht den Mikrofon-Track.
async fn connect(
    url: &str,
    token: &str,
    _video: bool,
    _frames: &VideoFrameBuffer,
) -> Result<Session, String> {
    let (room, events) = Room::connect(url, token, RoomOptions::default())
        .await
        .map_err(|e| format!("LiveKit-Verbindung fehlgeschlagen: {e}"))?;

    // Audio: Plattform-ADM aktivieren (Mikrofon-Capture + Lautsprecher-Wiedergabe
    // inkl. Echo-Unterdrückung) und den Mikrofon-Track veröffentlichen.
    let (mic, audio) = match PlatformAudio::new() {
        Ok(pa) => {
            let track = LocalAudioTrack::create_audio_track("microphone", pa.rtc_source());
            let opts = TrackPublishOptions {
                source: TrackSource::Microphone,
                ..Default::default()
            };
            if let Err(e) = room
                .local_participant()
                .publish_track(LocalTrack::Audio(track.clone()), opts)
                .await
            {
                tracing::warn!(error = %e, "Mikrofon-Track konnte nicht veröffentlicht werden");
            }
            (Some(track), Some(pa))
        }
        Err(e) => {
            tracing::warn!(error = %e, "Plattform-Audio (Mikrofon) nicht verfügbar");
            (None, None)
        }
    };

    Ok(Session {
        room,
        events,
        mic,
        _audio: audio,
        video_tasks: HashMap::new(),
        participants: HashMap::new(),
    })
}

/// Trennt die aktive Sitzung sauber: Video-Reader stoppen, Frames leeren, Raum
/// schließen.
async fn teardown(session: &mut Option<Session>, frames: &VideoFrameBuffer) {
    if let Some(mut s) = session.take() {
        for (_, h) in s.video_tasks.drain() {
            h.abort();
        }
        frames.clear();
        let _ = s.room.close().await;
    }
}

fn handle_room_event(
    ev: RoomEvent,
    session: &mut Option<Session>,
    frames: &VideoFrameBuffer,
    event_tx: &Sender<MediaEvent>,
) {
    let Some(s) = session.as_mut() else {
        return;
    };
    match ev {
        RoomEvent::ParticipantConnected(p) => {
            let id = p.identity().as_str().to_string();
            s.participants.insert(
                id.clone(),
                ParticipantInfo {
                    identity: id,
                    name: p.name(),
                    has_video: false,
                    mic_muted: false,
                    speaking: false,
                },
            );
            emit_participants(s, event_tx);
        }
        RoomEvent::ParticipantDisconnected(p) => {
            let id = p.identity().as_str().to_string();
            s.participants.remove(&id);
            if let Some(h) = s.video_tasks.remove(&id) {
                h.abort();
            }
            frames.remove(&id);
            emit_participants(s, event_tx);
        }
        RoomEvent::TrackSubscribed {
            track: RemoteTrack::Video(video_track),
            participant,
            ..
        } => {
            let id = participant.identity().as_str().to_string();
            start_video_reader(s, &id, video_track, frames);
            if let Some(info) = s.participants.get_mut(&id) {
                info.has_video = true;
            }
            emit_participants(s, event_tx);
        }
        RoomEvent::TrackUnsubscribed {
            track: RemoteTrack::Video(_),
            participant,
            ..
        } => {
            let id = participant.identity().as_str().to_string();
            if let Some(h) = s.video_tasks.remove(&id) {
                h.abort();
            }
            frames.remove(&id);
            if let Some(info) = s.participants.get_mut(&id) {
                info.has_video = false;
            }
            emit_participants(s, event_tx);
        }
        RoomEvent::TrackMuted {
            participant,
            publication,
        } => {
            if publication.source() == TrackSource::Microphone {
                let id = participant.identity().as_str().to_string();
                if let Some(info) = s.participants.get_mut(&id) {
                    info.mic_muted = true;
                }
                emit_participants(s, event_tx);
            }
        }
        RoomEvent::TrackUnmuted {
            participant,
            publication,
        } => {
            if publication.source() == TrackSource::Microphone {
                let id = participant.identity().as_str().to_string();
                if let Some(info) = s.participants.get_mut(&id) {
                    info.mic_muted = false;
                }
                emit_participants(s, event_tx);
            }
        }
        RoomEvent::ActiveSpeakersChanged { speakers } => {
            let speaking: std::collections::HashSet<String> = speakers
                .iter()
                .map(|p| p.identity().as_str().to_string())
                .collect();
            for (id, info) in s.participants.iter_mut() {
                info.speaking = speaking.contains(id);
            }
            emit_participants(s, event_tx);
        }
        RoomEvent::Disconnected { .. } => {
            for (_, h) in s.video_tasks.drain() {
                h.abort();
            }
            frames.clear();
            *session = None;
            let _ = event_tx.send(MediaEvent::Disconnected);
        }
        _ => {}
    }
}

/// Startet eine Reader-Task für einen Remote-Video-Track: liest Frames, wandelt
/// sie nach RGBA und schreibt sie in den geteilten Puffer (Key = Identity).
fn start_video_reader(
    s: &mut Session,
    identity: &str,
    track: RemoteVideoTrack,
    frames: &VideoFrameBuffer,
) {
    if let Some(old) = s.video_tasks.remove(identity) {
        old.abort();
    }
    let frames = frames.clone();
    let key = identity.to_string();
    let handle = tokio::spawn(async move {
        let mut stream = NativeVideoStream::new(track.rtc_track());
        let mut rgba: Vec<u8> = Vec::new();
        while let Some(frame) = stream.next().await {
            let buffer = frame.buffer;
            let w = buffer.width();
            let h = buffer.height();
            let needed = (w as usize) * (h as usize) * 4;
            if rgba.len() != needed {
                rgba.resize(needed, 0);
            }
            buffer.to_argb(VideoFormatType::RGBA, &mut rgba, w * 4, w as i32, h as i32);
            frames.write_rgba(&key, w, h, rgba.clone());
        }
        frames.remove(&key);
    });
    s.video_tasks.insert(identity.to_string(), handle);
}

fn emit_participants(s: &Session, event_tx: &Sender<MediaEvent>) {
    let list: Vec<ParticipantInfo> = s.participants.values().cloned().collect();
    let _ = event_tx.send(MediaEvent::Participants(list));
}
