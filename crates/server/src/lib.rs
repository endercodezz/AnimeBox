//! Сервер комнат. Всё хранит в памяти: ни базы, ни журнала сообщений.
#![forbid(unsafe_code)]

mod room;

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use animebox_together::{
    CODE, FromMember, FromServer, MAX_MESSAGE, Member, PATH, PROTOCOL, Question, Refusal, check, clean_code,
    random_code,
};
use axum::{
    Router,
    extract::{
        ConnectInfo, State, WebSocketUpgrade,
        ws::{Message, Utf8Bytes, WebSocket},
    },
    http::{HeaderMap, header::HOST},
    response::{Html, Response},
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use tokio::{sync::mpsc, time::timeout};

use room::{Room, is_sealed};

/// Участник присылает `Ping` каждые несколько секунд. Молчит дольше — связь потеряна.
const SILENCE: Duration = Duration::from_secs(30);
/// Не успевает забирать сообщения — отключаем, а не копим их в памяти.
const QUEUE: usize = 64;
/// Команд в секунду и сколько можно прислать разом.
const RATE: f64 = 10.0;
const BURST: f64 = 40.0;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub rooms: usize,
    pub people: usize,
    /// Соединений с одного адреса.
    pub per_address: usize,
    /// Тех, кто ещё не вошёл в комнату.
    pub strangers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { rooms: 200, people: 12, per_address: 24, strangers: 100 }
    }
}

/// Сервер в памяти. Ссылается на одни и те же лобби, сколько бы раз его ни скопировали.
#[derive(Clone)]
pub struct Server(Arc<Inner>);

struct Inner {
    limits: Limits,
    /// Ключ входа из пропуска.
    key: String,
    started: Instant,
    state: Mutex<Rooms>,
}

#[derive(Default)]
struct Rooms {
    rooms: HashMap<String, Hall>,
    /// Только счётчики, и только пока соединения открыты.
    addresses: HashMap<IpAddr, usize>,
    strangers: usize,
    last_member: u32,
}

/// Комната и связь с теми, кто в ней.
struct Hall {
    room: Room,
    lines: HashMap<u32, mpsc::Sender<Utf8Bytes>>,
}

/// `key` — ключ входа, `Pass::entry`. Вызывать внутри tokio.
pub fn router(limits: Limits, key: String) -> Router {
    Server::new(limits, key).router()
}

async fn connect(
    State(server): State<Server>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    // Заголовку верим, только если его поставил веб-сервер на этой же машине.
    let real = header("x-real-ip").and_then(|ip| ip.parse().ok()).filter(|_| peer.ip().is_loopback());
    let address = real.unwrap_or(peer.ip());
    let host = header(HOST.as_str()).unwrap_or_default().to_owned();
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .read_buffer_size(4 * 1024)
        .write_buffer_size(0)
        .on_upgrade(async move |socket| server.serve(socket, address, host).await)
}

impl Server {
    /// `key` — ключ входа, `Pass::entry`. Вызывать внутри tokio.
    pub fn new(limits: Limits, key: String) -> Self {
        let server = Self(Arc::new(Inner { limits, key, started: Instant::now(), state: Mutex::default() }));
        let clock = Arc::downgrade(&server.0);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Some(inner) = clock.upgrade() else { return };
                Server(inner).tick();
            }
        });
        server
    }

    pub fn router(&self) -> Router {
        Router::new()
            .route(PATH, get(connect))
            .fallback(async || Html(include_str!("page.html")))
            .with_state(self.clone())
    }

    /// Закрывает все лобби. Участники узнают об этом сразу и не пытаются вернуться.
    pub fn close(&self) {
        for (_, mut hall) in self.lock().rooms.drain() {
            hall.send(&FromServer::Refused { reason: Refusal::NoRoom });
        }
    }

    fn lock(&self) -> MutexGuard<'_, Rooms> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> f64 {
        self.0.started.elapsed().as_secs_f64()
    }

    fn tick(&self) {
        let now = self.now();
        self.lock().rooms.retain(|_, hall| {
            if let Some(news) = hall.room.tick(now) {
                hall.send(&news);
            }
            !hall.room.is_over(now)
        });
    }

    async fn serve(self, mut socket: WebSocket, address: IpAddr, host: String) {
        let (stranger, _place) = {
            let mut state = self.lock();
            let connections = state.addresses.entry(address).or_default();
            *connections += 1;
            let mut full = *connections > self.0.limits.per_address;
            state.strangers += 1;
            full |= state.strangers > self.0.limits.strangers;
            (Stranger(self.clone(), full), Place(self.clone(), address))
        };
        let entered =
            if stranger.1 { Err(Refusal::ServerFull) } else { self.enter(&mut socket, &host).await };
        drop(stranger);
        let (code, me, mut news) = match entered {
            Ok(Some(entered)) => entered,
            // Только посмотрел список.
            Ok(None) => return,
            Err(reason) => {
                let _ = socket.send(Message::Text(text(&FromServer::Refused { reason }))).await;
                return;
            }
        };
        let (mut write, mut read) = socket.split();
        let (reply, mut replies) = mpsc::channel(QUEUE);
        let listen = async {
            let (mut tokens, mut last) = (BURST, Instant::now());
            // Молчание, обрыв и слишком длинное сообщение одинаково завершают разговор.
            while let Ok(Some(Ok(message))) = timeout(SILENCE, read.next()).await {
                let Message::Text(message) = message else {
                    if matches!(message, Message::Close(_)) { break } else { continue }
                };
                tokens = (tokens + last.elapsed().as_secs_f64() * RATE).min(BURST) - 1.0;
                last = Instant::now();
                if tokens < 0.0 {
                    let _ = reply.try_send(text(&FromServer::Refused { reason: Refusal::TooFast }));
                    // Даём отказу уйти раньше, чем закроется соединение.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    break;
                }
                let now = self.now();
                match serde_json::from_str(&message) {
                    Ok(FromMember::Ping { sent }) => {
                        if reply.try_send(text(&FromServer::Pong { sent, now })).is_err() {
                            break;
                        }
                    }
                    Ok(message) => {
                        let mut state = self.lock();
                        let Some(hall) = state.rooms.get_mut(&code) else { break };
                        if let Some(news) = hall.room.apply(me, message, now) {
                            hall.send(&news);
                        }
                    }
                    // Команда из более новой версии.
                    Err(_) => {}
                }
            }
        };
        let speak = async {
            loop {
                let message = tokio::select! {
                    message = replies.recv() => message,
                    message = news.recv() => message,
                };
                let Some(message) = message else { break };
                if write.send(Message::Text(message)).await.is_err() {
                    break;
                }
            }
        };
        tokio::select! { () = listen => {}, () = speak => {} }
        self.leave(&code, me);
        // Если закрыть соединение, не дочитав присланное, система оборвёт его вместе с нашим последним сообщением.
        let part = async {
            let _ = write.close().await;
            while let Some(Ok(_)) = read.next().await {}
        };
        let _ = timeout(Duration::from_secs(1), part).await;
    }

    async fn enter(
        &self,
        socket: &mut WebSocket,
        host: &str,
    ) -> Result<Option<(String, u32, mpsc::Receiver<Utf8Bytes>)>, Refusal> {
        let mut question = Question::default();
        getrandom::fill(&mut question).map_err(|_| Refusal::Other)?;
        let hello = FromServer::Hello { protocol: PROTOCOL, question };
        let first = async {
            socket.send(Message::Text(text(&hello))).await.ok()?;
            socket.recv().await?.ok()
        };
        let first = timeout(Duration::from_secs(10), first).await;
        let Ok(Some(Message::Text(first))) = first else { return Err(Refusal::Other) };
        let (protocol, proof, join) = match serde_json::from_str(&first) {
            Ok(FromMember::Look { protocol, proof }) => (protocol, proof, None),
            Ok(FromMember::Join { protocol, name, room, title, who, proof })
                if is_sealed(&name) && is_sealed(&title) && who.len() <= 64 =>
            {
                (protocol, proof, Some((name, room, title, who)))
            }
            _ => return Err(Refusal::Other),
        };
        if protocol != PROTOCOL {
            return Err(Refusal::Protocol);
        }
        if !check(&self.0.key, &question, host, &proof) {
            // Подбор ключа не должен быть быстрым.
            tokio::time::sleep(Duration::from_secs(1)).await;
            return Err(Refusal::Key);
        }
        let Some((name, room, title, who)) = join else {
            let _ = timeout(Duration::from_secs(10), self.list(socket)).await;
            return Ok(None);
        };
        let mut state = self.lock();
        let code = match room {
            Some(code) => clean_code(&code),
            None if state.rooms.len() >= self.0.limits.rooms => return Err(Refusal::ServerFull),
            None => {
                let code = random_code(CODE).ok_or(Refusal::Other)?;
                state.rooms.insert(
                    code.clone(),
                    Hall { room: Room::new(title, who.clone()), lines: HashMap::new() },
                );
                code
            }
        };
        state.last_member += 1;
        let id = state.last_member;
        let hall = state.rooms.get_mut(&code).ok_or(Refusal::NoRoom)?;
        if hall.room.len() >= self.0.limits.people {
            return Err(Refusal::RoomFull);
        }
        hall.room.enter(Member { id, name }, &who);
        let (line, news) = mpsc::channel(QUEUE);
        let title = hall.room.title().to_owned();
        for message in [FromServer::Joined { room: code.clone(), title, you: id }, hall.room.playback()] {
            let _ = line.try_send(text(&message));
        }
        hall.lines.insert(id, line);
        let members = hall.room.members();
        hall.send(&members);
        Ok(Some((code, id, news)))
    }

    /// Пустые лобби тоже показываем: их хозяин мог на минуту потерять связь.
    async fn list(&self, socket: &mut WebSocket) -> Result<(), axum::Error> {
        let lobbies: Vec<_> = self.lock().rooms.iter().map(|(code, hall)| hall.room.lobby(code)).collect();
        for lobby in lobbies {
            socket.feed(Message::Text(text(&FromServer::Lobby(lobby)))).await?;
        }
        socket.send(Message::Text(text(&FromServer::Listed))).await
    }

    fn leave(&self, code: &str, member: u32) {
        let now = self.now();
        let mut state = self.lock();
        let Some(hall) = state.rooms.get_mut(code) else { return };
        hall.lines.remove(&member);
        for news in hall.room.leave(member, now) {
            hall.send(&news);
        }
    }
}

impl Hall {
    fn send(&mut self, message: &FromServer) {
        let message = text(message);
        // Линия закрывается, и участник отключается сам.
        self.lines.retain(|_, line| line.try_send(message.clone()).is_ok());
    }
}

/// Освобождает место, чем бы ни кончилось соединение.
struct Place(Server, IpAddr);

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        if let Some(connections) = state.addresses.get_mut(&self.1) {
            *connections -= 1;
            if *connections == 0 {
                state.addresses.remove(&self.1);
            }
        }
    }
}

/// Тот, кто ещё не вошёл. `true` — мест нет.
struct Stranger(Server, bool);

impl Drop for Stranger {
    fn drop(&mut self) {
        self.0.lock().strangers -= 1;
    }
}

fn text(message: &FromServer) -> Utf8Bytes {
    // Числа, строки и списки всегда становятся JSON.
    serde_json::to_string(message).unwrap_or_default().into()
}
