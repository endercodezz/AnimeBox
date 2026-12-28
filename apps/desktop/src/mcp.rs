//! Управление программой из ИИ-агента по протоколу MCP. Работает, пока открыта программа и включена настройка.
//!
//! Слушаем только `127.0.0.1` и только тех, кто знает ключ. Страницам из браузера не отвечаем и с ключом.

mod tools;

use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use animebox_core::Settings;
use animebox_together::random_code;
use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::{Next, from_fn_with_state},
    response::Response,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, async_runtime::JoinHandle};
use tokio::{net::TcpListener, sync::oneshot, time::timeout};

use tools::Agent;

type Answer<T> = Result<T, String>;

/// `None` — агента не пускаем: так обрываются и уже открытые соединения.
type Key = Arc<Mutex<Option<String>>>;

#[derive(Default)]
pub struct Mcp {
    /// Включаем и выключаем по очереди.
    server: tokio::sync::Mutex<Option<Server>>,
    key: Key,
    error: Mutex<Option<String>>,
    asks: Asks,
}

struct Server {
    port: u16,
    work: JoinHandle<()>,
}

/// Что показать в настройках.
#[derive(Serialize)]
pub struct Status {
    address: String,
    /// Почему не вышло включить.
    error: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 160 бит: подобрать нельзя.
pub fn new_key() -> Answer<String> {
    random_code(32).ok_or_else(|| "система не дала случайных чисел".to_owned())
}

pub fn address(settings: &Settings) -> String {
    format!("http://{}:{}/mcp", Ipv4Addr::LOCALHOST, settings.mcp_port)
}

impl Mcp {
    /// Приводит сервер в соответствие с настройками.
    pub async fn configure(&self, app: &AppHandle, settings: &Settings) {
        let mut server = self.server.lock().await;
        let wanted = settings.mcp && !settings.mcp_key.is_empty();
        *lock(&self.key) = wanted.then(|| settings.mcp_key.clone());
        *lock(&self.error) = None;
        if wanted && server.as_ref().is_some_and(|server| server.port == settings.mcp_port) {
            return;
        }
        if let Some(Server { work, .. }) = server.take() {
            work.abort();
            // Порт освободится, только когда задача закончится.
            let _ = work.await;
        }
        if !wanted {
            return;
        }
        let port = settings.mcp_port;
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => {
                let router = router(Agent(app.clone()), self.key.clone());
                let work = tauri::async_runtime::spawn(async move {
                    if let Err(error) = axum::serve(listener, router).await {
                        tracing::error!("MCP остановился: {error}");
                    }
                });
                tracing::info!("MCP слушает 127.0.0.1:{port}");
                *server = Some(Server { port, work });
            }
            Err(error) => {
                tracing::error!("MCP не включился: {error}");
                *lock(&self.error) =
                    Some(format!("порт {port} занят другой программой или второй копией AnimeBox"));
            }
        }
    }

    pub fn status(&self, settings: &Settings) -> Status {
        Status { address: address(settings), error: lock(&self.error).clone() }
    }

    /// Интерфейс выполнил просьбу `id`.
    pub fn answered(&self, id: u64, answer: Answer<Value>) {
        if let Some(waiting) = lock(&self.asks.0).waiting.remove(&id) {
            let _ = waiting.send(answer);
        }
    }

    /// Просит интерфейс сделать `action`: плеер, лобби и страницы живут на экране, и он не должен отстать.
    async fn ask(&self, app: &AppHandle, action: &str, args: Value, wait: Duration) -> Answer<Value> {
        let (send, receive) = oneshot::channel();
        let id = {
            let mut asks = lock(&self.asks.0);
            asks.last += 1;
            let id = asks.last;
            asks.waiting.insert(id, send);
            id
        };
        let sent = app.emit("agent", Ask { id, action, args }).map_err(|error| error.to_string());
        let answer = match sent {
            Ok(()) => timeout(wait, receive).await,
            Err(error) => return Err(error),
        };
        lock(&self.asks.0).waiting.remove(&id);
        match answer {
            Ok(Ok(answer)) => answer,
            _ => Err("окно программы не ответило".into()),
        }
    }
}

#[derive(Default)]
struct Asks(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    last: u64,
    waiting: HashMap<u64, oneshot::Sender<Answer<Value>>>,
}

#[derive(Clone, Serialize)]
struct Ask<'a> {
    id: u64,
    action: &'a str,
    args: Value,
}

fn router<S: rmcp::ServerHandler + Clone + Sync>(agent: S, key: Key) -> Router {
    // Сеансов нет: программу перезапустили — агент продолжает с того же места.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        // Чужая страница в браузере не должна управлять программой.
        .enforce_origin_validation();
    let sessions = Arc::new(LocalSessionManager::default());
    let service = StreamableHttpService::new(move || Ok(agent.clone()), sessions, config);
    Router::new().route_service("/mcp", service).layer(from_fn_with_state(key, check_key))
}

async fn check_key(State(key): State<Key>, request: Request, next: Next) -> Result<Response, StatusCode> {
    let sent = request.headers().get(AUTHORIZATION).and_then(|value| value.to_str().ok());
    let sent = sent.and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
    let known = lock(&key).as_deref().is_some_and(|key| same(key, sent));
    if known { Ok(next.run(request).await) } else { Err(StatusCode::UNAUTHORIZED) }
}

/// Время сравнения не выдаёт, сколько знаков угадано.
fn same(key: &str, sent: &str) -> bool {
    key.len() == sent.len() && key.bytes().zip(sent.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::ServerHandler;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone)]
    struct Nothing;
    impl ServerHandler for Nothing {}

    async fn start(key: &Key) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = router(Nothing, key.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        port
    }

    async fn ask(port: u16, headers: &str) -> String {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let mut socket = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nConnection: close\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        );
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).await.unwrap();
        answer.split(' ').nth(1).unwrap().to_owned()
    }

    #[tokio::test]
    async fn only_the_agent_with_the_key_gets_in() {
        let key = Key::default();
        *lock(&key) = Some("KEY".into());
        let port = start(&key).await;
        let host = format!("Host: 127.0.0.1:{port}\r\n");
        assert_eq!(ask(port, &format!("{host}Authorization: Bearer KEY\r\n")).await, "200");
        assert_eq!(ask(port, &host).await, "401");
        assert_eq!(ask(port, &format!("{host}Authorization: Bearer KEZ\r\n")).await, "401");
        // Страница из браузера и подменённый адрес не проходят и с ключом.
        let page = format!("{host}Authorization: Bearer KEY\r\nOrigin: https://example.org\r\n");
        assert_eq!(ask(port, &page).await, "403");
        assert_eq!(ask(port, "Host: example.org\r\nAuthorization: Bearer KEY\r\n").await, "403");

        // Выключили — тот же ключ больше не подходит.
        *lock(&key) = None;
        assert_eq!(ask(port, &format!("{host}Authorization: Bearer KEY\r\n")).await, "401");
    }
}
