//! «Смотрит …» в профиле Discord. Работает через запущенный на этом же компьютере Discord, без входа и паролей.

use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use animebox_core::{Settings, anicli::is_public_url};
use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};

use crate::player::PlayerEvent;

/// Номер приложения AnimeBox в Discord. Не секрет; без него сборка работает, но статуса нет.
const APPLICATION: Option<&str> = option_env!("DISCORD_APPLICATION_ID");
const SITE: &str = "https://github.com/endercodezz/AnimeBox";
/// Картинка из конкретного коммита: ссылка не сломается, когда ветку вольют.
const ICON: &str = "https://raw.githubusercontent.com/endercodezz/AnimeBox/29661b2edabda3dc08652c7ebbb4b48d17486e58/apps/desktop/icons/icon.png";

/// Discord принимает не больше пяти обновлений за 20 секунд.
const PAUSE_BETWEEN: Duration = Duration::from_secs(4);
/// Перемотки и смена серии идут подряд: ждём, чем кончится.
const SETTLE: Duration = Duration::from_secs(1);
/// Discord могли закрыть или открыть снова.
const REFRESH: Duration = Duration::from_secs(30);
/// Столько секунд на паузе — и человек уже не смотрит.
const PAUSED_TOO_LONG: f64 = 300.0;
/// На сколько секунд может разойтись время, прежде чем его поправить.
const DRIFT: f64 = 3.0;

pub struct Discord(Option<Sender<Message>>);

pub struct Watching {
    pub title: String,
    pub poster: Option<String>,
    pub number: f64,
    pub voice: String,
}

enum Message {
    Settings { enabled: bool, hide: bool },
    Start(Watching),
    Speed(f64),
    Player(PlayerEvent),
    Stop,
}

impl Discord {
    pub fn new(settings: &Settings) -> Self {
        let sender = APPLICATION.map(|application| {
            let (sender, messages) = channel();
            thread::spawn(move || run(application, &messages));
            sender
        });
        let discord = Self(sender);
        discord.configure(settings);
        discord
    }

    pub fn available() -> bool {
        APPLICATION.is_some()
    }

    pub fn configure(&self, settings: &Settings) {
        self.send(Message::Settings { enabled: settings.discord, hide: settings.discord_hide });
    }

    pub fn start(&self, watching: Watching) {
        self.send(Message::Start(watching));
    }

    pub fn speed(&self, speed: f64) {
        self.send(Message::Speed(speed));
    }

    pub fn on_event(&self, event: &PlayerEvent) {
        self.send(Message::Player(event.clone()));
    }

    pub fn stop(&self) {
        self.send(Message::Stop);
    }

    fn send(&self, message: Message) {
        if let Some(sender) = &self.0 {
            // Поток живёт до выхода из программы.
            let _ = sender.send(message);
        }
    }
}

/// То, что видно в профиле.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    /// `None`, если название скрыто.
    title: Option<String>,
    state: Option<String>,
    poster: Option<String>,
    /// Начало и конец серии на часах, в миллисекундах.
    span: Option<(i64, i64)>,
}

#[derive(Default)]
struct Tracker {
    enabled: bool,
    hide: bool,
    speed: Option<f64>,
    video: Option<Video>,
}

struct Video {
    about: Watching,
    duration: f64,
    started: bool,
    /// Когда поставили на паузу.
    paused: Option<f64>,
    /// В какую секунду на часах какая секунда серии шла.
    anchor: Option<(f64, f64)>,
}

impl Tracker {
    /// `now` — секунды на часах.
    fn apply(&mut self, message: Message, now: f64) {
        let speed = self.speed();
        match message {
            Message::Settings { enabled, hide } => (self.enabled, self.hide) = (enabled, hide),
            Message::Start(about) => {
                self.video = Some(Video { about, duration: 0.0, started: false, paused: None, anchor: None });
            }
            Message::Stop => self.video = None,
            Message::Speed(speed) => {
                self.speed = Some(speed);
                if let Some(video) = &mut self.video {
                    video.anchor = None;
                }
            }
            Message::Player(event) => {
                let Some(video) = &mut self.video else { return };
                match event {
                    PlayerEvent::Started => video.started = true,
                    PlayerEvent::Duration { value } => video.duration = value,
                    PlayerEvent::Pause { value: true } => video.paused = video.paused.or(Some(now)),
                    PlayerEvent::Pause { value: false } => (video.paused, video.anchor) = (None, None),
                    PlayerEvent::Time { value } if video.started => {
                        let expected = video.anchor.map(|(at, time)| time + (now - at) * speed);
                        if expected.is_none_or(|expected| (expected - value).abs() > DRIFT) {
                            video.anchor = Some((now, value));
                        }
                    }
                    PlayerEvent::Error { .. } | PlayerEvent::Lost => video.started = false,
                    _ => {}
                }
            }
        }
    }

    fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.0)
    }

    fn card(&self, now: f64) -> Option<Card> {
        let video = self.video.as_ref().filter(|video| self.enabled && video.started)?;
        if video.paused.is_some_and(|since| now - since > PAUSED_TOO_LONG) {
            return None;
        }
        // Полоса в Discord идёт с обычной скоростью, поэтому на другой скорости серия для него короче.
        let span =
            video.anchor.filter(|_| video.paused.is_none() && video.duration > 0.0).map(|(at, time)| {
                let start = at - time / self.speed();
                let end = start + video.duration / self.speed();
                ((start * 1000.0) as i64, (end * 1000.0) as i64)
            });
        let pause = video.paused.map(|_| "На паузе".to_owned());
        if self.hide {
            return Some(Card { title: None, state: pause, poster: None, span });
        }
        let voice = Some(video.about.voice.clone()).filter(|voice| !voice.is_empty());
        let state = [Some(format!("Серия {}", video.about.number)), pause.or(voice)];
        Some(Card {
            title: Some(fit(&video.about.title)),
            state: Some(fit(&state.into_iter().flatten().collect::<Vec<_>>().join(" · "))),
            poster: video.about.poster.clone().filter(|url| url.len() <= 256 && is_public_url(url)),
            span,
        })
    }
}

/// Discord принимает строки от 2 до 128 знаков.
fn fit(text: &str) -> String {
    match text.chars().count() {
        0 | 1 => format!("«{text}»"),
        2..=120 => text.to_owned(),
        _ => text.chars().take(119).chain(['…']).collect(),
    }
}

fn run(application: &str, messages: &Receiver<Message>) {
    let mut tracker = Tracker::default();
    let mut client: Option<DiscordIpcClient> = None;
    // Что сейчас в профиле и что должно там быть.
    let (mut shown, mut wanted) = (None, None);
    let mut changed = Instant::now();
    let mut sent: Option<Instant> = None;
    loop {
        // Пока ничего не играет и не показано, поток спит.
        let message = if wanted.is_none() && shown.is_none() && tracker.video.is_none() {
            messages.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            messages.recv_timeout(Duration::from_millis(500))
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        match message {
            Ok(message) => tracker.apply(message, now),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let card = tracker.card(now);
        if card != wanted {
            (wanted, changed) = (card, Instant::now());
        }
        let since = sent.map_or(Duration::MAX, |sent| sent.elapsed());
        let outdated = wanted != shown && changed.elapsed() >= SETTLE && since >= PAUSE_BETWEEN;
        if !outdated && !(wanted.is_some() && since >= REFRESH) {
            continue;
        }
        // Не получилось — значит, Discord закрыт. Попробуем при следующем обновлении.
        if show(&mut client, application, wanted.as_ref()).is_err() {
            client = None;
        }
        shown.clone_from(&wanted);
        sent = Some(Instant::now());
        if wanted.is_none() {
            client = None;
        }
    }
}

fn show(
    client: &mut Option<DiscordIpcClient>,
    application: &str,
    card: Option<&Card>,
) -> Result<(), discord_rich_presence::error::Error> {
    let Some(card) = card else {
        // Discord убирает статус сам, когда соединение закрыто.
        return client.take().map_or(Ok(()), |mut client| client.close());
    };
    if client.is_none() {
        let mut fresh = DiscordIpcClient::new(application);
        fresh.connect()?;
        *client = Some(fresh);
    }
    let Some(client) = client else { return Ok(()) };
    client.set_activity(activity(card))?;
    let (_, answer) = client.recv()?;
    if answer["evt"] == "ERROR" {
        tracing::warn!("Discord не принял статус: {}", answer["data"]["message"]);
    }
    Ok(())
}

fn activity(card: &Card) -> Activity<'_> {
    let mut assets = Assets::new().large_text("AnimeBox");
    assets = match &card.poster {
        Some(poster) => assets.large_image(poster).small_image(ICON).small_text("AnimeBox"),
        None => assets.large_image(ICON),
    };
    let mut activity = Activity::new()
        .activity_type(ActivityType::Watching)
        .assets(assets)
        .buttons(vec![Button::new("Скачать AnimeBox", SITE)]);
    if let Some(title) = &card.title {
        // Так в списке друзей видно название аниме, а не программы.
        activity = activity.details(title).status_display_type(StatusDisplayType::Details);
    }
    if let Some(state) = &card.state {
        activity = activity.state(state);
    }
    if let Some((start, end)) = card.span {
        activity = activity.timestamps(Timestamps::new().start(start).end(end));
    }
    activity
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(hide: bool) -> Tracker {
        let mut tracker = Tracker::default();
        tracker.apply(Message::Settings { enabled: true, hide }, 0.0);
        tracker.apply(
            Message::Start(Watching {
                title: "Врата Штейна".into(),
                poster: Some("https://img.example.org/1".into()),
                number: 1.0,
                voice: "СВ-Дубль".into(),
            }),
            1000.0,
        );
        for event in [
            PlayerEvent::Duration { value: 1400.0 },
            PlayerEvent::Started,
            PlayerEvent::Time { value: 100.0 },
        ] {
            tracker.apply(Message::Player(event), 1000.0);
        }
        tracker
    }

    fn time(tracker: &mut Tracker, value: f64, now: f64) {
        tracker.apply(Message::Player(PlayerEvent::Time { value }), now);
    }

    #[test]
    fn card_changes_only_when_needed() {
        let mut tracker = playing(false);
        let card = tracker.card(1000.0).unwrap();
        assert_eq!(card.title.as_deref(), Some("Врата Штейна"));
        assert_eq!(card.state.as_deref(), Some("Серия 1 · СВ-Дубль"));
        assert_eq!(card.span, Some((900_000, 2_300_000)));
        time(&mut tracker, 110.0, 1010.0);
        assert_eq!(tracker.card(1010.0).as_ref(), Some(&card), "обычный ход времени ничего не меняет");
        time(&mut tracker, 700.0, 1011.0);
        assert_eq!(tracker.card(1011.0).unwrap().span, Some((311_000, 1_711_000)), "перемотка видна");
    }

    #[test]
    fn speed_shortens_the_bar() {
        let mut tracker = playing(false);
        tracker.apply(Message::Speed(2.0), 1000.0);
        time(&mut tracker, 100.0, 1000.0);
        let card = tracker.card(1000.0);
        assert_eq!(card.as_ref().unwrap().span, Some((950_000, 1_650_000)));
        time(&mut tracker, 200.0, 1050.0);
        assert_eq!(tracker.card(1050.0), card);
    }

    #[test]
    fn long_pause_clears_the_status() {
        let mut tracker = playing(false);
        tracker.apply(Message::Player(PlayerEvent::Pause { value: true }), 1100.0);
        let card = tracker.card(1101.0).unwrap();
        assert_eq!((card.state.as_deref(), card.span), (Some("Серия 1 · На паузе"), None));
        assert_eq!(tracker.card(1401.0), None);
        tracker.apply(Message::Player(PlayerEvent::Pause { value: false }), 1500.0);
        time(&mut tracker, 200.0, 1500.0);
        assert!(tracker.card(1500.0).unwrap().span.is_some());
    }

    #[test]
    fn nothing_leaks_when_hidden_or_off() {
        let mut tracker = playing(true);
        let card = tracker.card(1000.0).unwrap();
        assert_eq!((card.title, card.state, card.poster), (None, None, None));
        tracker.apply(Message::Settings { enabled: false, hide: false }, 1000.0);
        assert_eq!(tracker.card(1000.0), None);
        tracker.apply(Message::Settings { enabled: true, hide: false }, 1000.0);
        tracker.apply(Message::Stop, 1000.0);
        assert_eq!(tracker.card(1000.0), None);
    }

    #[test]
    fn text_fits_discord() {
        assert_eq!(fit("К"), "«К»");
        assert_eq!(fit(&"я".repeat(300)).chars().count(), 120);
    }
}
