//! Настоящий сервер и настоящие участники на этом же компьютере. Вместо видео — плеер, который только считает время.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use animebox_server::{Limits, router};
use animebox_together::{
    Error, Event, FromMember, FromServer, Media, PROTOCOL, Pass, Refusal, Rooms, Screen, prove,
};
use futures_util::{SinkExt, StreamExt};
use tokio::{net::TcpListener, task::JoinHandle, time::sleep};

const SECRET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23";

#[derive(Clone)]
struct Fake(Arc<Mutex<Film>>);

struct Film {
    time: f64,
    at: Instant,
    paused: bool,
    speed: f64,
    seeks: usize,
    /// Перемотка закончилась, плеер об этом ещё не сказал.
    landed: bool,
}

impl Film {
    fn time(&self) -> f64 {
        if self.paused { self.time } else { self.time + self.at.elapsed().as_secs_f64() * self.speed }
    }

    fn settle(&mut self) {
        self.time = self.time();
        self.at = Instant::now();
    }
}

impl Screen for Fake {
    fn pause(&self, pause: bool) {
        let mut film = self.0.lock().unwrap();
        film.settle();
        film.paused = pause;
    }
    fn seek(&self, seconds: f64) {
        let mut film = self.0.lock().unwrap();
        film.settle();
        film.time = seconds;
        film.seeks += 1;
        film.landed = true;
    }
    fn speed(&self, speed: f64) {
        let mut film = self.0.lock().unwrap();
        film.settle();
        film.speed = speed;
    }
}

struct Friend {
    rooms: Rooms,
    film: Fake,
    events: Arc<Mutex<Vec<Event>>>,
    playing: JoinHandle<()>,
}

impl Friend {
    fn new() -> Self {
        let film = Film { time: 0.0, at: Instant::now(), paused: true, speed: 1.0, seeks: 0, landed: false };
        let film = Fake(Arc::new(Mutex::new(film)));
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let rooms = Rooms::new(film.clone(), move |event| seen.lock().unwrap().push(event));
        let (player, screen) = (rooms.clone(), film.clone());
        let playing = tokio::spawn(async move {
            loop {
                sleep(Duration::from_millis(50)).await;
                let (time, landed) = {
                    let mut film = screen.0.lock().unwrap();
                    (film.time(), std::mem::take(&mut film.landed))
                };
                if landed {
                    player.started();
                }
                player.time(time);
            }
        });
        Self { rooms, film, events, playing }
    }

    /// Открывает серию так же, как команда `play`.
    fn open(&self, number: f64, position: f64) {
        let start = self.rooms.open(media(number), None, position).unwrap();
        *self.film.0.lock().unwrap() =
            Film { time: start, at: Instant::now(), paused: true, speed: 1.0, seeks: 0, landed: false };
        self.rooms.duration(1400.0);
        self.rooms.started();
    }

    fn time(&self) -> f64 {
        self.film.0.lock().unwrap().time()
    }

    fn paused(&self) -> bool {
        self.film.0.lock().unwrap().paused
    }

    fn chat(&self) -> Vec<String> {
        let events = self.events.lock().unwrap();
        let chat = events.iter().filter_map(|event| match event {
            Event::Chat { name, text, .. } => Some(format!("{name}: {text}")),
            _ => None,
        });
        chat.collect()
    }
}

impl Drop for Friend {
    fn drop(&mut self) {
        self.playing.abort();
        self.rooms.leave();
    }
}

fn media(number: f64) -> Media {
    Media {
        id: "animego:/anime/a-1".into(), number, voice: "СВ-Дубль".into(), title: "Врата Штейна".into()
    }
}

fn pass(server: &str, secret: &str) -> Pass {
    Pass::parse(&format!("animebox:{server}/{secret}")).unwrap()
}

async fn serve(address: &str) -> (Pass, JoinHandle<()>) {
    let listener = TcpListener::bind(address).await.unwrap();
    let pass = pass(&listener.local_addr().unwrap().to_string(), SECRET);
    let key = pass.entry();
    let limits = Limits { rooms: 2, people: 3, per_address: 6, strangers: 10 };
    // Все соединения живут внутри своей среды и пропадают вместе с сервером.
    let task = tokio::spawn(async move {
        let service = router(limits, key).into_make_service_with_connect_info::<SocketAddr>();
        axum::serve(listener, service).await.unwrap()
    });
    (pass, task)
}

async fn until(what: &str, check: impl Fn() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        sleep(Duration::from_millis(25)).await;
    }
    panic!("не дождались: {what}");
}

#[tokio::test]
async fn friends_share_one_time() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let (one, two) = (Friend::new(), Friend::new());
    assert!(two.rooms.lobbies(&server).await.unwrap().is_empty());
    let room = one.rooms.join(&server, "Первый", None, "Ночной сеанс").await.unwrap();
    let lobbies = two.rooms.lobbies(&server).await.unwrap();
    assert_eq!((lobbies.len(), lobbies[0].title.as_str()), (1, "Ночной сеанс"));
    assert_eq!((&lobbies[0].people[..], &lobbies[0].media), (&["Первый".to_owned()][..], &None));
    let second = two.rooms.join(&server, "Второй", Some(&lobbies[0].code), "").await.unwrap();
    assert_eq!((second.code, second.title), (room.code, room.title));
    until("оба в комнате", || one.rooms.view().unwrap().members.len() == 2).await;

    one.open(1.0, 300.0);
    until("серия у второго", || two.rooms.view().unwrap().playback.media == Some(media(1.0))).await;
    let lobbies = two.rooms.lobbies(&server).await.unwrap();
    assert_eq!((lobbies[0].people.len(), &lobbies[0].media), (2, &Some(media(1.0))));
    sleep(Duration::from_millis(300)).await;
    assert!(one.paused(), "первый ждёт второго");
    two.open(1.0, 0.0);
    until("обе серии идут", || !one.paused() && !two.paused()).await;
    sleep(Duration::from_millis(500)).await;
    assert!(two.time() > 300.0);
    assert!((one.time() - two.time()).abs() < 0.3, "{} и {}", one.time(), two.time());

    assert!(two.rooms.seek(900.0));
    until("перемотка у первого", || one.time() > 899.0).await;
    assert_eq!(two.film.0.lock().unwrap().seeks, 1, "свою перемотку не повторяем");
    assert!(one.rooms.pause(true));
    until("пауза у второго", || two.paused()).await;
    sleep(Duration::from_millis(200)).await;
    assert!((one.time() - two.time()).abs() < 0.35);
    assert!(one.time() > 899.0, "пауза сразу после перемотки не возвращает назад");
    assert!(two.rooms.speed(1.5) && two.rooms.pause(false));
    until("скорость у первого", || !one.paused() && one.film.0.lock().unwrap().speed > 1.3).await;

    one.rooms.say("привет");
    until("чат у обоих", || one.chat() == ["Первый: привет"] && two.chat() == ["Первый: привет"]).await;
    two.rooms.leave();
    until("второй вышел", || one.rooms.view().unwrap().members.len() == 1).await;
    assert!(!two.rooms.pause(true), "вне комнаты плеером управляет сам зритель");
}

#[tokio::test]
async fn viewer_who_lags_catches_up_smoothly() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let one = Friend::new();
    one.rooms.join(&server, "", None, "").await.unwrap();
    assert_eq!(one.rooms.view().unwrap().members[0].name, "Гость");
    assert_eq!(one.rooms.view().unwrap().title, "Лобби");
    one.open(1.0, 10.0);
    until("серия идёт", || !one.paused()).await;
    one.film.0.lock().unwrap().time -= 0.5;
    sleep(Duration::from_millis(200)).await;
    let film = one.film.0.lock().unwrap();
    assert!(film.speed > 1.0 && film.speed < 1.1 && film.seeks == 0, "догоняем скоростью: {}", film.speed);
}

#[tokio::test]
async fn host_gathers_everyone() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let (host, friend) = (Friend::new(), Friend::new());
    let code = host.rooms.join(&server, "Хост", None, "").await.unwrap().code;
    friend.rooms.join(&server, "Друг", Some(&code), "").await.unwrap();
    host.open(1.0, 100.0);
    until("серия у друга", || friend.rooms.view().unwrap().playback.media.is_some()).await;
    friend.open(1.0, 0.0);
    until("серия идёт", || !host.paused() && !friend.paused()).await;
    // Хост отстал от времени лобби, а друг — ещё сильнее.
    host.film.0.lock().unwrap().time -= 0.8;
    friend.film.0.lock().unwrap().time -= 1.8;
    sleep(Duration::from_millis(150)).await;
    assert!(!friend.rooms.gather(), "друг не хост");
    let place = host.time();
    assert!(host.rooms.gather());
    until("все стартовали", || {
        !host.paused() && !friend.paused() && friend.film.0.lock().unwrap().seeks == 1
    })
    .await;
    assert!((host.time() - friend.time()).abs() < 0.15, "{} и {}", host.time(), friend.time());
    assert!((friend.time() - place).abs() < 1.0, "по времени хоста");
}

#[tokio::test]
async fn nobody_waits_for_the_one_who_skips() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let (one, two) = (Friend::new(), Friend::new());
    let code = one.rooms.join(&server, "Аня", None, "").await.unwrap().code;
    two.rooms.join(&server, "Миша", Some(&code), "").await.unwrap();
    one.open(1.0, 0.0);
    until("серия у друга", || two.rooms.view().unwrap().playback.media.is_some()).await;
    sleep(Duration::from_millis(200)).await;
    assert!(one.paused(), "друг ещё может открыть серию");
    two.rooms.skip();
    until("серия идёт", || !one.paused()).await;
}

#[tokio::test]
async fn nobody_waits_for_the_one_who_closes_the_player() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let (one, two) = (Friend::new(), Friend::new());
    let code = one.rooms.join(&server, "Аня", None, "").await.unwrap().code;
    two.rooms.join(&server, "Миша", Some(&code), "").await.unwrap();
    one.open(1.0, 0.0);
    until("серия у друга", || two.rooms.view().unwrap().playback.media.is_some()).await;
    // Первого кадра ещё нет.
    two.rooms.open(media(1.0), None, 0.0).unwrap();
    sleep(Duration::from_millis(200)).await;
    assert!(one.paused(), "у друга серия ещё загружается");
    // То же делает команда `stop`.
    two.rooms.unload();
    two.rooms.skip();
    until("серия идёт", || !one.paused()).await;
}

#[tokio::test]
async fn refusals_are_explained() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let friends: Vec<_> = (0..4).map(|_| Friend::new()).collect();
    let refused = friends[0].rooms.join(&server, "а", Some("AAAAAAAA"), "").await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::NoRoom))));
    let code = friends[0].rooms.join(&server, "а", None, "").await.unwrap().code;
    for friend in &friends[1..3] {
        friend.rooms.join(&server, "а", Some(&code), "").await.unwrap();
    }
    let refused = friends[3].rooms.join(&server, "а", Some(&code), "").await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::RoomFull))));
    let nobody = friends[3].rooms.join(&pass("127.0.0.1:1", SECRET), "а", None, "").await;
    assert!(matches!(nobody, Err(Error::Silent)));

    for _ in 0..100 {
        friends[0].rooms.say("спам");
    }
    until("болтуна отключили", || {
        friends[0].events.lock().unwrap().iter().any(|event| matches!(event, Event::Closed { .. }))
    })
    .await;
    assert!(friends[0].rooms.view().is_none());
    until("остальные на месте", || friends[1].rooms.view().unwrap().members.len() == 2).await;
}

/// Всё, что видит сервер, видно и в списке лобби: его достаточно, чтобы проверить, что там нет открытых слов.
#[tokio::test]
async fn server_sees_no_names_or_words() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let owner = Friend::new();
    owner.rooms.join(&server, "Хозяин", None, "Тайное").await.unwrap();
    owner.open(1.0, 0.0);
    let (mut socket, _) = tokio_tungstenite::connect_async(server.address.url()).await.unwrap();
    let hello = socket.next().await.unwrap().unwrap().into_text().unwrap();
    let FromServer::Hello { question, .. } = serde_json::from_str(&hello).unwrap() else { panic!() };
    let proof = prove(&server.entry(), &question, &server.address.host);
    let look = serde_json::to_string(&FromMember::Look { protocol: PROTOCOL, proof }).unwrap();
    socket.send(look.into()).await.unwrap();
    let seen = socket.next().await.unwrap().unwrap().into_text().unwrap();
    let FromServer::Lobby(lobby) = serde_json::from_str(&seen).unwrap() else { panic!("{seen}") };
    assert!(lobby.media.is_some() && lobby.people.len() == 1);
    for word in ["Хозяин", "Тайное", "Врата", "animego"] {
        assert!(!seen.contains(word), "{word}");
    }
}

#[tokio::test]
async fn strangers_are_kept_out() {
    let (server, _task) = serve("127.0.0.1:0").await;
    let owner = Friend::new();
    let code = owner.rooms.join(&server, "Хозяин", None, "").await.unwrap().code;
    let stranger = Friend::new();
    let forged = pass(&server.address.host, "AAAAAAAAAAAAAAAAAAAAAAAAAA");
    assert!(matches!(stranger.rooms.lobbies(&forged).await, Err(Error::Refused(Refusal::Key))));
    let refused = stranger.rooms.join(&forged, "", Some(&code), "").await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::Key))));
    assert_eq!(owner.rooms.view().unwrap().members.len(), 1);

    let crowd: Vec<_> = (0..5).map(|_| Friend::new()).collect();
    for (index, friend) in crowd.iter().enumerate() {
        let (code, last) = if index < 2 { (Some(code.as_str()), false) } else { (None, index > 2) };
        let entered = friend.rooms.join(&server, "", code, "").await;
        // Лобби на этом сервере два.
        assert_eq!(entered.is_err(), last, "{index}: {entered:?}");
    }
}
