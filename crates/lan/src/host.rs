//! Компьютер хозяина: отвечает на поиск, впускает гостей и раздаёт серии.

use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use animebox_server::{Limits, Server};
use animebox_together::{Address, MAX_NAME, Pass, clean, random_code};
use axum::{
    Json, Router,
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::{
    net::TcpListener,
    sync::{oneshot, watch},
    task::{AbortHandle, JoinHandle, spawn_blocking},
    time::{sleep, timeout},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::{
    Error, Network, PROTOCOL, Program, Result,
    find::{Answering, Card},
    secret::{self, Invitation},
};

/// Как часто смотрим, не сменилась ли сеть: Wi-Fi можно раздать и после создания лобби.
const LOOK: Duration = Duration::from_secs(3);
/// Сколько гость ждёт решения хозяина.
const PATIENCE: Duration = Duration::from_secs(120);
/// После отказа с этого компьютера какое-то время не просятся.
const REFUSED: Duration = Duration::from_secs(30);
/// Сколько гостей могут ждать решения сразу.
const QUEUE: usize = 6;

/// Скачанные серии хозяина. Вызывается не в async-потоке.
pub trait Shelf: Send + Sync + 'static {
    fn program(&self, id: &str) -> Option<Program>;
    fn poster(&self, id: &str) -> Option<PathBuf>;
    fn episode(&self, id: &str, number: f64) -> Option<PathBuf>;
}

/// Кто-то просится в лобби.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Knock {
    Here {
        id: u64,
        name: String,
    },
    /// Больше не ждёт: ему ответили или он ушёл.
    Gone {
        id: u64,
    },
}

pub struct Host {
    /// С ним хозяин заходит в своё лобби.
    pass: Pass,
    door: Arc<Door>,
    server: Server,
    closed: watch::Sender<bool>,
    work: JoinHandle<()>,
}

struct Door {
    shelf: Box<dyn Shelf>,
    knocks: Box<dyn Fn(Knock) + Send + Sync>,
    invitation: Invitation,
    /// Аниме, которые хозяин включал. Остальная библиотека гостям не видна.
    open: Mutex<HashSet<String>>,
    queue: Mutex<Queue>,
    closed: watch::Receiver<bool>,
}

#[derive(Default)]
struct Queue {
    last: u64,
    waiting: HashMap<u64, (IpAddr, oneshot::Sender<bool>)>,
    refused: HashMap<IpAddr, Instant>,
}

impl Host {
    /// `networks` спрашиваем снова и снова: сеть может появиться позже. `port` — где ждать поиск, обычно `PORT`.
    pub async fn open(
        name: &str,
        port: u16,
        networks: impl Fn() -> Vec<Network> + Send + Sync + 'static,
        shelf: impl Shelf,
        knocks: impl Fn(Knock) + Send + Sync + 'static,
    ) -> Result<Self> {
        let own = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = Address { host: own.local_addr()?.to_string(), secure: false };
        let pass = Pass::random(address).ok_or(Error::NoRandom)?;
        let (id, token) = (random_code(16).ok_or(Error::NoRandom)?, random_code(26).ok_or(Error::NoRandom)?);
        let server = Server::new(Limits { rooms: 1, ..Limits::default() }, pass.entry());
        let (closed, closing) = watch::channel(false);
        let door = Arc::new(Door {
            shelf: Box::new(shelf),
            knocks: Box::new(knocks),
            invitation: Invitation { pass: pass.text(), token },
            open: Mutex::default(),
            queue: Mutex::default(),
            closed: closing,
        });
        let app = Router::new()
            .route("/lan/knock", post(knock))
            .route("/lan/{token}/program", get(program))
            .route("/lan/{token}/poster", get(poster))
            .route("/lan/{token}/episode", get(episode))
            .layer(DefaultBodyLimit::max(1024))
            .with_state(door.clone())
            .merge(server.router());
        let mut places = Places { app, id, name: clean(name, MAX_NAME), port, web: 0, open: HashMap::new() };
        let networks = Arc::new(networks);
        // Занятый порт — ошибка сразу, а не лобби, которое никто не найдёт.
        for network in look(&networks).await {
            match places.add(network).await {
                Err(error) if error.kind() == ErrorKind::AddrInUse => return Err(Error::Busy),
                Err(error) => tracing::warn!("{}: {error}", network.own),
                Ok(()) => {}
            }
        }
        let work = tokio::spawn(async move {
            let _own = places.serve(own);
            loop {
                sleep(LOOK).await;
                let now = look(&networks).await;
                places.open.retain(|network, _| now.contains(network));
                for network in now {
                    if !places.open.contains_key(&network)
                        && let Err(error) = places.add(network).await
                    {
                        tracing::debug!("{}: {error}", network.own);
                    }
                }
            }
        });
        Ok(Self { pass, door, server, closed, work })
    }

    pub fn pass(&self) -> &Pass {
        &self.pass
    }

    /// Хозяин включает это аниме: теперь гости могут взять его серии.
    pub fn show(&self, id: &str) {
        lock(&self.door.open).insert(id.to_owned());
    }

    /// Решение хозяина. `false` — гость уже не ждёт.
    pub fn answer(&self, knock: u64, allow: bool) -> bool {
        let mut queue = lock(&self.door.queue);
        let Some((address, answer)) = queue.waiting.remove(&knock) else { return false };
        if !allow {
            queue.refused.insert(address, Instant::now());
        }
        answer.send(allow).is_ok()
    }

    /// Прощается с гостями и перестаёт раздавать. Без этого гости ещё долго ждали бы, что связь вернётся.
    pub async fn close(self) {
        self.stop();
        // Прощание должно успеть уйти.
        sleep(Duration::from_millis(300)).await;
    }

    /// Порты освобождаем сразу: следующее лобби могут создать, не дожидаясь конца прощания.
    fn stop(&self) {
        self.server.close();
        let _ = self.closed.send(true);
        self.work.abort();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Сети, в которых нас сейчас видно.
struct Places {
    app: Router,
    id: String,
    name: String,
    port: u16,
    /// Где отдаём лобби и серии. Сеть моргнула или сменилась — порт прежний, и гости возвращаются сами.
    web: u16,
    open: HashMap<Network, [Task; 2]>,
}

/// Задача, которая прекращается вместе с тем, кто её начал.
struct Task(AbortHandle);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Places {
    async fn add(&mut self, network: Network) -> std::io::Result<()> {
        let answering = Answering::open(network, self.port).await?;
        let listener = match TcpListener::bind((network.own, self.web)).await {
            Err(_) if self.web != 0 => TcpListener::bind((network.own, 0)).await?,
            listener => listener?,
        };
        self.web = listener.local_addr()?.port();
        let card = Card::new(self.id.clone(), self.name.clone(), self.web);
        let answering = Task(tokio::spawn(answering.run(card)).abort_handle());
        self.open.insert(network, [answering, self.serve(listener)]);
        Ok(())
    }

    fn serve(&self, listener: TcpListener) -> Task {
        let service = self.app.clone().into_make_service_with_connect_info::<SocketAddr>();
        Task(tokio::spawn(async move { _ = axum::serve(listener, service).await }).abort_handle())
    }
}

async fn look(networks: &Arc<impl Fn() -> Vec<Network> + Send + Sync + 'static>) -> Vec<Network> {
    let networks = networks.clone();
    spawn_blocking(move || networks()).await.unwrap_or_default()
}

type Refusal = (StatusCode, HeaderMap);

fn refusal(status: StatusCode) -> Refusal {
    (status, HeaderMap::new())
}

async fn knock(
    State(door): State<Arc<Door>>,
    ConnectInfo(guest): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(request): Json<secret::Request>,
) -> std::result::Result<Json<secret::Reply>, Refusal> {
    let protocol = headers.get("x-animebox").and_then(|value| value.to_str().ok()?.parse().ok());
    if protocol != Some(PROTOCOL) {
        return Err(refusal(StatusCode::UPGRADE_REQUIRED));
    }
    let name = clean(&request.name, MAX_NAME);
    let (answer, decision) = oneshot::channel();
    let id = {
        let mut queue = lock(&door.queue);
        queue.refused.retain(|_, when| when.elapsed() < REFUSED);
        if queue.refused.contains_key(&guest.ip()) {
            return Err(refusal(StatusCode::FORBIDDEN));
        }
        // Один компьютер ждёт один раз, иначе он закрыл бы хозяину весь экран.
        let again = queue.waiting.values().any(|(address, _)| *address == guest.ip());
        if (again && !guest.ip().is_loopback()) || queue.waiting.len() >= QUEUE {
            return Err(refusal(StatusCode::TOO_MANY_REQUESTS));
        }
        queue.last += 1;
        let id = queue.last;
        queue.waiting.insert(id, (guest.ip(), answer));
        id
    };
    // Гость может закрыть программу, не дождавшись: тогда эта функция просто прерывается.
    let _waiting = Waiting(door.clone(), id);
    (door.knocks)(Knock::Here { id, name: if name.is_empty() { "Гость".into() } else { name } });
    let mut closed = door.closed.clone();
    let decision = tokio::select! {
        decision = timeout(PATIENCE, decision) => decision,
        _ = closed.wait_for(|closed| *closed) => return Err(refusal(StatusCode::GONE)),
    };
    match decision {
        Ok(Ok(true)) => door
            .invitation
            .close(request.key)
            .map(Json)
            .map_err(|_| refusal(StatusCode::INTERNAL_SERVER_ERROR)),
        Ok(_) => Err(refusal(StatusCode::FORBIDDEN)),
        Err(_) => Err(refusal(StatusCode::REQUEST_TIMEOUT)),
    }
}

struct Waiting(Arc<Door>, u64);

impl Drop for Waiting {
    fn drop(&mut self) {
        lock(&self.0.queue).waiting.remove(&self.1);
        (self.0.knocks)(Knock::Gone { id: self.1 });
    }
}

#[derive(Deserialize)]
struct Which {
    id: String,
    #[serde(default)]
    number: f64,
}

impl Door {
    /// Чужим и для аниме, которое не включали, — одно и то же «нет такой страницы».
    async fn take<T: Send + 'static>(
        self: Arc<Self>,
        token: &str,
        which: Which,
        take: impl FnOnce(&dyn Shelf, &Which) -> Option<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        if token != self.invitation.token || *self.closed.borrow() || !lock(&self.open).contains(&which.id) {
            return Err(StatusCode::NOT_FOUND);
        }
        let taken = spawn_blocking(move || take(&*self.shelf, &which)).await;
        taken.ok().flatten().ok_or(StatusCode::NOT_FOUND)
    }
}

async fn program(
    State(door): State<Arc<Door>>,
    Path(token): Path<String>,
    Query(which): Query<Which>,
) -> std::result::Result<Json<Program>, StatusCode> {
    door.take(&token, which, |shelf, which| shelf.program(&which.id)).await.map(Json)
}

async fn poster(
    State(door): State<Arc<Door>>,
    Path(token): Path<String>,
    Query(which): Query<Which>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let file = door.take(&token, which, |shelf, which| shelf.poster(&which.id)).await?;
    Ok(ServeFile::new(file).oneshot(request).await.into_response())
}

/// Перемотку даёт заголовок `Range`, его понимает `ServeFile`.
async fn episode(
    State(door): State<Arc<Door>>,
    Path(token): Path<String>,
    Query(which): Query<Which>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let mut closed = door.closed.clone();
    let file = door.take(&token, which, |shelf, which| shelf.episode(&which.id, which.number)).await?;
    let mut answer = serve(file, request.headers()).await;
    // Ссылку не должны запомнить: она живёт столько же, сколько лобби.
    answer.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    Ok(answer.map(|body| {
        // Лобби закрыли — раздача прекращается сразу, а не в конце серии.
        let end = async move { _ = closed.wait_for(|closed| *closed).await };
        Body::from_stream(body.into_data_stream().take_until(Box::pin(end)))
    }))
}

/// Докачку гость просит заголовком `If-Range`: «продолжи, если файл прежний». `ServeFile` его не понимает и приклеил
/// бы к старому началу новый конец, поэтому спрашиваем через понятный ему `If-Match`.
async fn serve(file: PathBuf, headers: &HeaderMap) -> Response {
    let ask = |part: bool| {
        let mut request = Request::new(Body::empty());
        for (name, from) in [(header::RANGE, header::RANGE), (header::IF_MATCH, header::IF_RANGE)] {
            if let Some(value) = headers.get(from).filter(|_| part) {
                request.headers_mut().insert(name, value.clone());
            }
        }
        ServeFile::new(&file).oneshot(request)
    };
    let answer = ask(true).await.into_response();
    if answer.status() == StatusCode::PRECONDITION_FAILED { ask(false).await.into_response() } else { answer }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
