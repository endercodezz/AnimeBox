//! Участник комнаты: держит связь с сервером и ведёт за комнатой плеер.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::{
    net::TcpStream,
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{self, Message, protocol::WebSocketConfig},
};

use crate::{
    Address, BadPass, Follow, FromMember, FromServer, Kind, Lobby, MAX_MESSAGE, MAX_NAME, MAX_TEXT, Media,
    Member, PROTOCOL, Pass, Playback, Question, Refusal, Seal, clean, follow, prove, random_code,
};

const CONNECT: Duration = Duration::from_secs(10);
/// Сервер отвечает на каждый `Ping`. Нет ни одного ответа так долго — связь пропала.
const SILENCE: Duration = Duration::from_secs(16);
const PING: Duration = Duration::from_secs(5);
/// После перемотки плеер ещё показывает старое время. Обычно она кончается раньше, и об этом скажет `started`.
const HOLD: f64 = 10.0;
/// Перед общим стартом выравниваем точнее, чем на простой паузе.
const START_GAP: f64 = 0.1;
/// На паузе такая разница ещё видна по кадру.
const PAUSED_GAP: f64 = 0.3;

/// Плеер, которым управляет комната.
pub trait Screen: Send + Sync + 'static {
    fn pause(&self, pause: bool);
    fn seek(&self, seconds: f64);
    fn speed(&self, speed: f64);
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub server: String,
    pub code: String,
    pub title: String,
    pub me: u32,
    pub host: Option<u32>,
    pub members: Vec<Member>,
    pub playback: Playback<Media>,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    State {
        view: View,
    },
    Chat {
        from: u32,
        name: String,
        text: String,
    },
    /// Комнаты больше нет.
    Closed {
        reason: String,
    },
}

#[derive(Debug)]
pub enum Error {
    Pass(BadPass),
    NoRandom,
    Silent,
    /// По адресу отвечает что-то другое.
    NotRooms,
    Refused(Refusal),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pass(error) => error.fmt(f),
            Self::NoRandom => f.write_str("система не дала случайных чисел для шифрования"),
            Self::Silent => {
                f.write_str("сервер не отвечает: проверьте интернет или спросите у владельца сервера")
            }
            Self::NotRooms => f.write_str("по адресу из пропуска нет сервера AnimeBox"),
            Self::Refused(reason) => reason.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone)]
pub struct Rooms(Arc<Inner>);

struct Inner {
    screen: Box<dyn Screen>,
    emit: Box<dyn Fn(Event) + Send + Sync>,
    started: Instant,
    /// Метка этого запуска программы. Другим участникам не видна.
    who: String,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Растёт с каждым входом и выходом: прошлое соединение по нему узнаёт, что больше не нужно.
    visit: u64,
    room: Option<Room>,
    loaded: Option<Loaded>,
}

struct Room {
    view: View,
    seal: Arc<Seal>,
    /// `None`, пока связи нет.
    line: Option<UnboundedSender<FromMember>>,
    clock: Clock,
    /// До какого момента не поправляем время: плеер ещё перематывает.
    hold: f64,
    /// О каком `turn` уже сказали, что готовы.
    ready: u64,
}

/// Серия, открытая в плеере.
struct Loaded {
    id: String,
    number: f64,
    started: bool,
    /// Куда плеер попадёт, когда откроет серию или перемотает.
    aim: f64,
    time: Option<f64>,
    duration: f64,
    paused: Option<bool>,
    buffering: bool,
    speed: Option<f64>,
}

/// Разница с часами сервера. Верим ответу, который шёл быстрее всех.
#[derive(Default)]
struct Clock(VecDeque<(f64, f64)>);

impl Clock {
    fn learn(&mut self, sent: f64, server: f64, received: f64) {
        let trip = received - sent;
        if self.0.len() == 8 {
            self.0.pop_front();
        }
        self.0.push_back((trip, server + trip / 2.0 - received));
    }

    fn server(&self, now: f64) -> f64 {
        now + self.0.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |best| best.1)
    }
}

/// С чем заходим в лобби. Отсюда же берётся всё для повторного входа.
struct Entry {
    address: Address,
    key: String,
    name: String,
    seal: Arc<Seal>,
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Всё, что сервер рассказал при входе.
struct Greeting {
    socket: Socket,
    room: String,
    title: String,
    me: u32,
    host: Option<u32>,
    members: Vec<Member>,
    playback: Playback<Media>,
    clock: Clock,
}

impl Rooms {
    pub fn new(screen: impl Screen, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner {
            screen: Box::new(screen),
            emit: Box::new(emit),
            started: Instant::now(),
            who: random_code(20).unwrap_or_default(),
            state: Mutex::default(),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> f64 {
        self.0.started.elapsed().as_secs_f64()
    }

    pub fn view(&self) -> Option<View> {
        self.lock().room.as_ref().map(|room| room.view.clone())
    }

    /// Какие лобби сейчас есть на сервере. В само лобби при этом не заходим.
    pub async fn lobbies(&self, pass: &Pass) -> Result<Vec<Lobby<Media>>, Error> {
        let seal = pass.seal();
        let looking = async {
            let (mut socket, question) = connect(&pass.address).await?;
            let proof = prove(&pass.entry(), &question, &pass.address.host);
            let look = FromMember::Look { protocol: PROTOCOL, proof };
            socket.send(text(&look)).await.map_err(|_| Error::Silent)?;
            let mut lobbies = Vec::new();
            while let Some(Ok(message)) = socket.next().await {
                match read(&message) {
                    // Не расшифровалось — лобби создал тот, у кого пропуск от другого сервера.
                    Some(FromServer::Lobby(lobby)) => lobbies.extend(open_lobby(&seal, lobby)),
                    Some(FromServer::Listed) => return Ok(lobbies),
                    Some(FromServer::Refused { reason }) => return Err(Error::Refused(reason)),
                    _ => {}
                }
            }
            Err(Error::Silent)
        };
        timeout(CONNECT, looking).await.unwrap_or(Err(Error::Silent))
    }

    /// Создаёт лобби с названием `title`, если `code` — `None`. Вызывать внутри tokio.
    pub async fn join(
        &self,
        pass: &Pass,
        name: &str,
        code: Option<&str>,
        title: &str,
    ) -> Result<View, Error> {
        self.leave();
        let visit = self.lock().visit;
        let seal = Arc::new(pass.seal());
        let pass = Entry {
            address: pass.address.clone(),
            key: pass.entry(),
            name: clean(name, MAX_NAME),
            seal: seal.clone(),
        };
        let greeting = self.greet(&pass, code.map(str::to_owned), &clean(title, MAX_NAME)).await?;
        let (line, orders) = unbounded_channel();
        let view = View {
            server: pass.address.text(),
            code: greeting.room,
            title: greeting.title,
            me: greeting.me,
            host: greeting.host,
            members: greeting.members,
            playback: greeting.playback,
            online: true,
        };
        {
            let mut state = self.lock();
            if state.visit != visit {
                return Err(Error::Silent);
            }
            state.room = Some(Room {
                view: view.clone(),
                seal,
                line: Some(line),
                clock: greeting.clock,
                hold: 0.0,
                ready: 0,
            });
        }
        let rooms = self.clone();
        tokio::spawn(async move { rooms.stay(visit, pass, greeting.socket, orders).await });
        Ok(view)
    }

    pub fn leave(&self) {
        let mut state = self.lock();
        state.visit += 1;
        let State { room: Some(room), loaded, .. } = &mut *state else { return };
        // Поправка скорости больше не нужна.
        if let Some(loaded) = loaded {
            self.set_speed(loaded, room.view.playback.speed);
        }
        state.room = None;
    }

    pub fn say(&self, text: &str) {
        if let Some(room) = &self.lock().room {
            let text = clean(text, MAX_TEXT);
            if !text.is_empty()
                && let Some(text) = room.seal.close(Kind::Chat, &text)
            {
                room.send(FromMember::Say { text });
            }
        }
    }

    /// Плеер закрыл серию.
    pub fn unload(&self) {
        let mut state = self.lock();
        if state.loaded.take().is_some()
            && let Some(room) = &mut state.room
        {
            room.ready = 0;
            room.send(FromMember::Away);
        }
    }

    /// Новую серию открывать не будем: пусть остальные начинают без нас.
    pub fn skip(&self) {
        let state = self.lock();
        if let State { room: Some(room), loaded: None, .. } = &*state {
            room.send(FromMember::Ready { turn: room.view.playback.turn });
            room.send(FromMember::Away);
        }
    }

    /// Серия нашлась и сейчас откроется. Возвращает место, с которого её открыть на паузе.
    /// `None` — смотрим не в комнате.
    ///
    /// `voice` — озвучка, которую просили: у друзей может не быть той, что в комнате, и это не повод её менять.
    pub fn open(&self, media: Media, voice: Option<&str>, position: f64) -> Option<f64> {
        let now = self.now();
        let mut state = self.lock();
        state.loaded = Some(Loaded {
            id: media.id.clone(),
            number: media.number,
            started: false,
            aim: position,
            time: None,
            duration: 0.0,
            paused: None,
            buffering: false,
            speed: None,
        });
        let room = state.room.as_ref().filter(|room| room.view.online)?;
        let playback = &room.view.playback;
        let same = playback.media.as_ref().is_some_and(|current| {
            current.same_episode(&media.id, media.number) && voice.is_none_or(|voice| voice == current.voice)
        });
        if same {
            let place = playback.position_at(room.clock.server(now));
            if let Some(loaded) = &mut state.loaded {
                loaded.aim = place;
            }
            return Some(place);
        }
        let media =
            serde_json::to_string(&media).ok().and_then(|media| room.seal.close(Kind::Media, &media))?;
        room.send(FromMember::Open { turn: playback.turn, media, position });
        Some(position)
    }

    /// Команды зрителя. `false` — комнаты нет, плеером управляет он сам.
    pub fn pause(&self, pause: bool) -> bool {
        self.control(|playback, time| {
            playback.paused = pause;
            playback.position = time.unwrap_or(playback.position);
        })
    }

    pub fn seek(&self, seconds: f64) -> bool {
        self.jump(|_, _| Some(seconds.max(0.0)))
    }

    /// Хост выравнивает всех по себе: лобби переходит туда, где сейчас его плеер, и ждёт отставших.
    pub fn gather(&self) -> bool {
        self.jump(|room, loaded| loaded.time.filter(|_| room.view.host == Some(room.view.me)))
    }

    fn jump(&self, place: impl FnOnce(&Room, &Loaded) -> Option<f64>) -> bool {
        let now = self.now();
        let mut state = self.lock();
        let State { room: Some(room), loaded: Some(loaded), .. } = &mut *state else { return false };
        if !room.leads(loaded) {
            return false;
        }
        let Some(position) = place(room, loaded) else { return false };
        let playback = &mut room.view.playback;
        let turn = playback.turn;
        // То же самое сделает сервер. Пока перемотка не закончилась у всех, время лобби стоит.
        playback.turn += 1;
        playback.position = position;
        playback.at = room.clock.server(now);
        playback.waiting = !playback.paused;
        playback.by = Some(room.view.me);
        room.hold = now + HOLD;
        loaded.aim = position;
        room.send(FromMember::Seek { turn, position });
        self.steer(room, loaded, now);
        self.0.screen.seek(position);
        (self.0.emit)(Event::State { view: room.view.clone() });
        true
    }

    pub fn speed(&self, speed: f64) -> bool {
        self.control(|playback, _| playback.speed = speed)
    }

    fn control(&self, change: impl FnOnce(&mut Playback<Media>, Option<f64>)) -> bool {
        let now = self.now();
        let mut state = self.lock();
        let State { room: Some(room), loaded: Some(loaded), .. } = &mut *state else { return false };
        if !room.leads(loaded) {
            return false;
        }
        let server = room.clock.server(now);
        let mut playback = room.view.playback.clone();
        playback.position = playback.position_at(server);
        playback.at = server;
        // Пока плеер перематывает, он ещё показывает старое место.
        change(&mut playback, loaded.time.filter(|_| now >= room.hold));
        playback.waiting = false;
        playback.by = Some(room.view.me);
        room.send(FromMember::Control {
            turn: playback.turn,
            position: playback.position,
            paused: playback.paused,
            speed: playback.speed,
        });
        // Свой плеер слушается сразу, не дожидаясь ответа.
        room.view.playback = playback;
        self.steer(room, loaded, now);
        (self.0.emit)(Event::State { view: room.view.clone() });
        true
    }

    /// Показан первый кадр после открытия или перемотки.
    pub fn started(&self) {
        self.player(|loaded, room| {
            loaded.started = true;
            // На паузе плеер может не сообщить новое время, а старое уже неверно.
            loaded.time = Some(loaded.aim);
            if let Some(room) = room {
                room.hold = 0.0;
            }
        });
    }

    pub fn time(&self, seconds: f64) {
        self.player(|loaded, _| loaded.time = Some(seconds));
    }

    pub fn duration(&self, seconds: f64) {
        self.player(|loaded, _| loaded.duration = seconds);
    }

    pub fn paused(&self, paused: bool) {
        self.player(|loaded, _| loaded.paused = Some(paused));
    }

    pub fn buffering(&self, buffering: bool) {
        self.player(|loaded, _| loaded.buffering = buffering);
    }

    fn player(&self, change: impl FnOnce(&mut Loaded, Option<&mut Room>)) {
        let now = self.now();
        let mut state = self.lock();
        let State { room, loaded: Some(loaded), .. } = &mut *state else { return };
        change(loaded, room.as_mut());
        if let Some(room) = room {
            self.steer(room, loaded, now);
        }
    }

    /// Приводит плеер к тому, что сейчас в комнате.
    fn steer(&self, room: &mut Room, loaded: &mut Loaded, now: f64) {
        if !room.leads(loaded) {
            return;
        }
        let playback = &room.view.playback;
        let target = playback.position_at(room.clock.server(now));
        // Серия кончилась. Дальше решает зритель или следующая серия.
        if loaded.duration > 0.0 && target > loaded.duration - 0.5 {
            return;
        }
        let stands = playback.stands();
        let settled = now >= room.hold && !loaded.buffering;
        if let Some(time) = loaded.time.filter(|_| settled) {
            let next = if stands {
                if (target - time).abs() > if playback.waiting { START_GAP } else { PAUSED_GAP } {
                    Follow::Seek(target)
                } else {
                    Follow::Speed(playback.speed)
                }
            } else {
                let nudging = loaded.speed.is_some_and(|speed| speed != playback.speed);
                follow(target, time, playback.speed, nudging)
            };
            match next {
                Follow::Seek(target) => {
                    room.hold = now + HOLD;
                    loaded.aim = target;
                    self.0.screen.seek(target);
                }
                Follow::Speed(speed) => self.set_speed(loaded, speed),
            }
        }
        // Нужна была перемотка — скажем, когда она закончится.
        if room.ready != playback.turn && now >= room.hold {
            room.ready = playback.turn;
            room.send(FromMember::Ready { turn: playback.turn });
        }
        if loaded.paused != Some(stands) {
            loaded.paused = Some(stands);
            self.0.screen.pause(stands);
        }
    }

    fn set_speed(&self, loaded: &mut Loaded, speed: f64) {
        if loaded.speed.is_none_or(|old| (old - speed).abs() > 0.004) {
            loaded.speed = Some(speed);
            self.0.screen.speed(speed);
        }
    }

    async fn greet(&self, pass: &Entry, room: Option<String>, title: &str) -> Result<Greeting, Error> {
        let meeting = async {
            let (mut socket, question) = connect(&pass.address).await?;
            let proof = prove(&pass.key, &question, &pass.address.host);
            let name = pass.seal.close(Kind::Name, &pass.name).ok_or(Error::NoRandom)?;
            let title = pass.seal.close(Kind::Title, title).ok_or(Error::NoRandom)?;
            let join =
                FromMember::Join { protocol: PROTOCOL, name, room, title, who: self.0.who.clone(), proof };
            for message in [join, FromMember::Ping { sent: self.now() }] {
                socket.send(text(&message)).await.map_err(|_| Error::Silent)?;
            }
            // Порядок ответов не важен: ждём, пока придут все.
            let (mut joined, mut members, mut playback, mut clock) = (None, None, None, Clock::default());
            while let Some(Ok(message)) = socket.next().await {
                match read(&message) {
                    Some(FromServer::Joined { room, title, you }) => {
                        joined = Some((room, title_of(&pass.seal, &title), you));
                    }
                    Some(FromServer::Members { host, members: list }) => {
                        members = Some((host, names(&pass.seal, list)));
                    }
                    Some(FromServer::Playback(now)) => {
                        playback = Some(now.map(|media| open_media(&pass.seal, &media)))
                    }
                    Some(FromServer::Pong { sent, now }) => clock.learn(sent, now, self.now()),
                    Some(FromServer::Refused { reason }) => return Err(Error::Refused(reason)),
                    _ => {}
                }
                (joined, members, playback) = match (joined, members, playback) {
                    (Some((room, title, me)), Some((host, members)), Some(playback))
                        if !clock.0.is_empty() =>
                    {
                        return Ok(Greeting { socket, room, title, me, host, members, playback, clock });
                    }
                    waiting => waiting,
                };
            }
            Err(Error::NotRooms)
        };
        timeout(CONNECT, meeting).await.unwrap_or(Err(Error::Silent))
    }

    /// Держит связь, пока зритель не выйдет. Пропала — подключается снова.
    async fn stay(
        self,
        visit: u64,
        pass: Entry,
        mut socket: Socket,
        mut orders: UnboundedReceiver<FromMember>,
    ) {
        loop {
            let refused = self.talk(visit, socket, orders).await;
            if let Some(reason) = refused {
                return self.close(visit, &reason.to_string());
            }
            let Some(code) = self.update(visit, |room| {
                room.line = None;
                room.view.online = false;
                room.view.code.clone()
            }) else {
                return;
            };
            let mut pause = Duration::from_secs(1);
            let greeting = loop {
                match self.greet(&pass, Some(code.clone()), "").await {
                    Ok(greeting) => break greeting,
                    Err(Error::Refused(reason)) => return self.close(visit, &reason.to_string()),
                    Err(_) => sleep(pause).await,
                }
                pause = (pause * 2).min(Duration::from_secs(10));
                if self.lock().visit != visit {
                    return;
                }
            };
            let (line, fresh) = unbounded_channel();
            let back = self.update(visit, |room| {
                room.line = Some(line);
                room.clock = greeting.clock;
                room.ready = 0;
                room.view.me = greeting.me;
                room.view.host = greeting.host;
                room.view.members = greeting.members;
                room.view.playback = greeting.playback;
                room.view.online = true;
            });
            if back.is_none() {
                return;
            }
            (socket, orders) = (greeting.socket, fresh);
        }
    }

    /// Возвращает причину, если сервер отказал.
    async fn talk(
        &self,
        visit: u64,
        socket: Socket,
        mut orders: UnboundedReceiver<FromMember>,
    ) -> Option<Refusal> {
        let (mut write, mut read_half) = socket.split();
        let mut ping = tokio::time::interval(PING);
        let mut heard = Instant::now();
        loop {
            let message = tokio::select! {
                message = read_half.next() => {
                    let Some(Ok(message)) = message else { return None };
                    heard = Instant::now();
                    if let Some(message) = read(&message) {
                        if let FromServer::Refused { reason } = message {
                            return Some(reason);
                        }
                        self.hear(visit, message);
                    }
                    continue;
                }
                order = orders.recv() => match order {
                    Some(order) => order,
                    None => {
                        let _ = timeout(Duration::from_secs(1), write.close()).await;
                        return None;
                    }
                },
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE {
                        return None;
                    }
                    FromMember::Ping { sent: self.now() }
                }
            };
            if !matches!(timeout(SILENCE, write.send(text(&message))).await, Ok(Ok(()))) {
                return None;
            }
        }
    }

    fn hear(&self, visit: u64, message: FromServer) {
        match message {
            FromServer::Pong { sent, now } => {
                let received = self.now();
                let mut state = self.lock();
                if state.visit == visit
                    && let Some(room) = &mut state.room
                {
                    room.clock.learn(sent, now, received);
                }
            }
            FromServer::Members { host, members } => {
                self.update(visit, |room| {
                    room.view.host = host;
                    room.view.members = names(&room.seal, members);
                });
            }
            FromServer::Playback(playback) => {
                self.update(visit, |room| {
                    // На чужую перемотку отвечаем сразу, даже если только что перематывали сами.
                    if playback.by != Some(room.view.me) {
                        room.hold = 0.0;
                    }
                    room.view.playback = playback.map(|media| open_media(&room.seal, &media));
                });
            }
            FromServer::Chat { from, text } => {
                let state = self.lock();
                let Some(room) = state.room.as_ref().filter(|_| state.visit == visit) else { return };
                let author = room.view.members.iter().find(|member| member.id == from);
                // Не расшифровалось — значит, прислал не участник.
                if let (Some(author), Some(text)) = (author, room.seal.open(Kind::Chat, &text)) {
                    let text = clean(&text, MAX_TEXT);
                    (self.0.emit)(Event::Chat { from, name: author.name.clone(), text });
                }
            }
            FromServer::Hello { .. }
            | FromServer::Lobby(_)
            | FromServer::Listed
            | FromServer::Joined { .. }
            | FromServer::Refused { .. } => {}
        }
    }

    /// Меняет комнату, поправляет плеер и показывает перемену. `None`, если зритель уже вышел.
    fn update<T>(&self, visit: u64, change: impl FnOnce(&mut Room) -> T) -> Option<T> {
        let now = self.now();
        let mut state = self.lock();
        if state.visit != visit {
            return None;
        }
        let State { room: Some(room), loaded, .. } = &mut *state else { return None };
        let done = change(room);
        if let Some(loaded) = loaded {
            self.steer(room, loaded, now);
        }
        (self.0.emit)(Event::State { view: room.view.clone() });
        Some(done)
    }

    fn close(&self, visit: u64, reason: &str) {
        if self.lock().visit == visit {
            self.leave();
            (self.0.emit)(Event::Closed { reason: reason.to_owned() });
        }
    }
}

impl Room {
    fn send(&self, message: FromMember) {
        if let Some(line) = &self.line {
            // Соединение закрывается: после нового входа сервер расскажет, что сейчас в комнате.
            let _ = line.send(message);
        }
    }

    /// Ведёт ли комната то, что открыто в плеере.
    fn leads(&self, loaded: &Loaded) -> bool {
        let current = self.view.playback.media.as_ref();
        self.view.online
            && loaded.started
            && current.is_some_and(|media| media.same_episode(&loaded.id, loaded.number))
    }
}

/// Соединение, в котором сервер уже задал свой вопрос.
async fn connect(address: &Address) -> Result<(Socket, Question), Error> {
    let config =
        WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE * 8)).read_buffer_size(16 * 1024);
    let (mut socket, _) =
        connect_async_with_config(address.url(), Some(config), true).await.map_err(|error| {
            tracing::warn!("сервер лобби: {error}");
            match error {
                tungstenite::Error::Http(_) | tungstenite::Error::Protocol(_) => Error::NotRooms,
                _ => Error::Silent,
            }
        })?;
    loop {
        let Some(Ok(message)) = socket.next().await else { return Err(Error::NotRooms) };
        match read(&message) {
            Some(FromServer::Hello { protocol: PROTOCOL, question }) => return Ok((socket, question)),
            Some(FromServer::Hello { .. }) => return Err(Error::Refused(Refusal::Protocol)),
            Some(FromServer::Refused { reason }) => return Err(Error::Refused(reason)),
            _ => {}
        }
    }
}

fn name_of(seal: &Seal, name: &str) -> String {
    let name = seal.open(Kind::Name, name).map(|name| clean(&name, MAX_NAME));
    name.filter(|name| !name.is_empty()).unwrap_or_else(|| "Гость".into())
}

fn title_of(seal: &Seal, title: &str) -> String {
    let title = seal.open(Kind::Title, title).map(|title| clean(&title, MAX_NAME));
    title.filter(|title| !title.is_empty()).unwrap_or_else(|| "Лобби".into())
}

fn names(seal: &Seal, members: Vec<Member>) -> Vec<Member> {
    members.into_iter().map(|member| Member { name: name_of(seal, &member.name), ..member }).collect()
}

fn open_lobby(seal: &Seal, lobby: Lobby) -> Option<Lobby<Media>> {
    seal.open(Kind::Title, &lobby.title)?;
    Some(Lobby {
        code: lobby.code,
        title: title_of(seal, &lobby.title),
        people: lobby.people.iter().map(|name| name_of(seal, name)).collect(),
        media: lobby.media.and_then(|media| open_media(seal, &media)),
    })
}

fn open_media(seal: &Seal, sealed: &str) -> Option<Media> {
    let media: Media = serde_json::from_str(&seal.open(Kind::Media, sealed)?).ok()?;
    media.is_sane().then_some(media)
}

fn text(message: &FromMember) -> Message {
    // Числа и строки всегда становятся JSON.
    Message::text(serde_json::to_string(message).unwrap_or_default())
}

/// Сообщения более нового сервера пропускаем.
fn read(message: &Message) -> Option<FromServer> {
    serde_json::from_str(message.to_text().ok()?).ok()
}
