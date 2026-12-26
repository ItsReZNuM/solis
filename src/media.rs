//! Çalan müzik. Bilgi, Windows'a ne çaldığını bildiren uygulamalardan
//! (Spotify, tarayıcılar vb.) gelir. Ayrı iş parçacığı olay bekler.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::core::Result;

use crate::matching::one_line;

#[derive(Clone, Default, PartialEq)]
pub struct Playing {
    /// Çalan uygulamanın kimliği.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub position: Duration,
    pub length: Duration,
}

pub enum Update {
    /// `None`: hiçbir uygulama müzik bildirmiyor.
    Playing(Option<Playing>),
    /// Kodlanmış kapak görüntüsü (JPEG veya PNG).
    Cover(Option<Vec<u8>>),
}

enum Message {
    SessionChanged,
    /// Parça değişti, kapak da değişmiş olabilir.
    TrackChanged,
    StateChanged,
    /// Tarayıcılar bunu saniyede birkaç kez gönderebiliyor.
    PositionChanged,
    Toggle,
    Next,
    Previous,
    Seek(Duration),
}

pub struct Media(Sender<Message>);

impl Media {
    /// `on_update` ayrı iş parçacığında çağrılır.
    pub fn start(on_update: impl Fn(Update) + Send + 'static) -> Self {
        let (send, receive) = channel();
        let sender = send.clone();
        thread::spawn(move || {
            if let Err(e) = run(sender, receive, on_update) {
                crate::log(&format!("müzik bilgisi alınamıyor: {e}"));
            }
        });
        Self(send)
    }

    pub fn toggle(&self) {
        let _ = self.0.send(Message::Toggle);
    }

    pub fn next(&self) {
        let _ = self.0.send(Message::Next);
    }

    pub fn previous(&self) {
        let _ = self.0.send(Message::Previous);
    }

    pub fn seek(&self, to: Duration) {
        let _ = self.0.send(Message::Seek(to));
    }
}

/// Bir oturuma bağlı olay kayıtları; oturum değişince geri verilir.
struct Watched {
    session: Session,
    tokens: [i64; 3],
}

impl Watched {
    fn new(session: Session, send: &Sender<Message>) -> Result<Self> {
        let (a, b, c) = (send.clone(), send.clone(), send.clone());
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Message::TrackChanged);
                Ok(())
            }))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Message::StateChanged);
                Ok(())
            }))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = c.send(Message::PositionChanged);
                Ok(())
            }))?,
        ];
        Ok(Self { session, tokens })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn run(send: Sender<Message>, receive: Receiver<Message>, on_update: impl Fn(Update)) -> Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let changed = send.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = changed.send(Message::SessionChanged);
        Ok(())
    }))?;

    let mut watched: Option<Watched> = None;
    let _ = send.send(Message::SessionChanged);
    let mut last: Option<(Playing, Instant)> = None;
    while let Ok(message) = receive.recv() {
        // Parça değişince olaylar peş peşe gelir; hepsi tek okumada karşılanır.
        let (mut session_changed, mut track_changed, mut only_position) = (false, false, true);
        for message in std::iter::once(message).chain(receive.try_iter()) {
            let session = watched.as_ref().map(|w| &w.session);
            only_position &= matches!(message, Message::PositionChanged);
            match (message, session) {
                (Message::SessionChanged, _) => session_changed = true,
                (Message::TrackChanged, _) => track_changed = true,
                // Komut reddedilirse durum değişmez, arayüz de değişmemiş kalır.
                (Message::Toggle, Some(s)) => drop(s.TryTogglePlayPauseAsync()),
                (Message::Next, Some(s)) => drop(s.TrySkipNextAsync()),
                (Message::Previous, Some(s)) => drop(s.TrySkipPreviousAsync()),
                (Message::Seek(to), Some(s)) => drop(s.TryChangePlaybackPositionAsync(to.as_nanos() as i64 / 100)),
                _ => {}
            }
        }
        if session_changed {
            // Oturum yoksa Windows boş değer, yani hata döndürür.
            watched = manager.GetCurrentSession().ok().and_then(|session| Watched::new(session, &send).ok());
        }
        let session = watched.as_ref().map(|w| &w.session);
        // Beklenen yerden ilerliyorsa anlatacak bir şey yok.
        if only_position
            && let (Some((playing, at)), Some(session)) = (&last, session)
            && as_expected(playing, at.elapsed(), session).unwrap_or(false)
        {
            continue;
        }
        let playing = session.and_then(|s| read(s).ok()).filter(|p| !p.title.is_empty());
        last = playing.clone().map(|p| (p, Instant::now()));
        on_update(Update::Playing(playing));
        if session_changed || track_changed {
            on_update(Update::Cover(session.and_then(|s| cover(s).ok())));
        }
    }
    Ok(())
}

fn ticks(t: i64) -> Duration {
    Duration::from_nanos(t.max(0) as u64 * 100)
}

/// Çalınan yer ve parçanın uzunluğu.
fn timeline(session: &Session, playing: bool) -> Result<(Duration, Duration)> {
    let timeline = session.GetTimelineProperties()?;
    let mut position = ticks(timeline.Position()?.duration);
    if playing {
        // Uygulamalar konumu seyrek bildirir, arada geçen süreyi ekle.
        let updated = timeline.LastUpdatedTime()?.universal_time;
        let passed = ticks(now_ticks() - updated);
        if updated > 0 && passed < Duration::from_secs(24 * 3600) {
            position += passed;
        }
    }
    let length = ticks(timeline.EndTime()?.duration);
    Ok((if length.is_zero() { position } else { position.min(length) }, length))
}

fn as_expected(before: &Playing, passed: Duration, session: &Session) -> Result<bool> {
    let (position, length) = timeline(session, before.playing)?;
    let expected = before.position + if before.playing { passed } else { Duration::ZERO };
    let expected = if length.is_zero() { expected } else { expected.min(length) };
    Ok(length == before.length && position.abs_diff(expected) < Duration::from_secs(2))
}

fn read(session: &Session) -> Result<Playing> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let info = session.GetPlaybackInfo()?;
    let controls = info.Controls()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let (position, length) = timeline(session, playing)?;
    Ok(Playing {
        app: session.SourceAppUserModelId()?.to_string_lossy(),
        // Bazı siteler başlığa satır sonu koyar; barda ikinci satır yazıyı yukarı iter.
        title: one_line(&properties.Title()?.to_string_lossy()),
        artist: one_line(&properties.Artist()?.to_string_lossy()),
        playing,
        can_next: controls.IsNextEnabled()?,
        can_previous: controls.IsPreviousEnabled()?,
        position,
        length,
    })
}

/// 1601'den bu yana 100 ns birimiyle şimdiki zaman, WinRT'nin DateTime'ı gibi.
fn now_ticks() -> i64 {
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (unix.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

fn cover(session: &Session) -> Result<Vec<u8>> {
    let stream = session.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    // 8 MB'tan büyük kapak olmaz; bozuk bir uygulama belleği doldurmasın.
    let size = stream.Size()?.min(8 << 20) as u32;
    let buffer = stream.ReadAsync(&Buffer::Create(size)?, size, InputStreamOptions::ReadAhead)?.join()?;
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
