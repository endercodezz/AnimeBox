//! Гость: просится в лобби и берёт у хозяина всё, что нужно для просмотра.

use std::{
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use animebox_together::{Address, Pass};
use reqwest::{Client, ClientBuilder, StatusCode, Url};

use crate::{
    Error, Found, PROTOCOL, Program, Result,
    secret::{Invitation, Pair, Reply, Request},
};

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(10);
/// Чуть дольше, чем ждёт сам хозяин: тогда об этом скажет он.
const DECISION: Duration = Duration::from_secs(130);
/// Столько ждём следующий кусок серии.
const SILENCE: Duration = Duration::from_secs(20);
/// Постер больше этого — не постер.
const MAX_POSTER: usize = 8 * 1024 * 1024;

pub struct Guest {
    pass: Pass,
    client: Client,
    own: Ipv4Addr,
    token: String,
    /// Всё, что раздаёт хозяин, лежит по этому адресу.
    base: Url,
}

impl Guest {
    /// Ждёт, пока хозяин решит. Чтобы передумать, достаточно перестать ждать.
    pub async fn knock(lobby: &Found, name: &str) -> Result<Self> {
        if lobby.protocol != PROTOCOL {
            return Err(Error::Protocol);
        }
        let client = client(lobby.own).build().map_err(silent)?;
        let pair = Pair::random()?;
        let request = Request { name: name.to_owned(), key: pair.public() };
        let answer = client
            .post(format!("http://{}/lan/knock", lobby.address))
            .header("x-animebox", PROTOCOL)
            .header("content-type", "application/json")
            .timeout(DECISION)
            .body(serde_json::to_vec(&request).unwrap_or_default())
            .send()
            .await
            .map_err(silent)?;
        match answer.status() {
            StatusCode::OK => {}
            StatusCode::FORBIDDEN => return Err(Error::Denied),
            StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => return Err(Error::Ignored),
            StatusCode::UPGRADE_REQUIRED => return Err(Error::Protocol),
            _ => return Err(Error::Silent),
        }
        let reply: Reply = serde_json::from_slice(&answer.bytes().await.map_err(silent)?).map_err(silent)?;
        let invitation = Invitation::open(&reply, &pair).ok_or(Error::Silent)?;
        Self::new(lobby, client, &invitation.pass, invitation.token)
    }

    /// Возвращается в то же лобби. Адрес берём новый: у хозяина или у нас могла смениться сеть.
    pub fn again(&self, lobby: &Found) -> Result<Self> {
        let client = client(lobby.own).build().map_err(silent)?;
        Self::new(lobby, client, &self.pass.text(), self.token.clone())
    }

    fn new(lobby: &Found, client: Client, pass: &str, token: String) -> Result<Self> {
        let mut pass = Pass::parse(pass).map_err(silent)?;
        pass.address = Address { host: lobby.address.to_string(), secure: false };
        let base = Url::parse(&format!("http://{}/lan/{token}/", lobby.address)).map_err(silent)?;
        Ok(Self { pass, client, own: lobby.own, token, base })
    }

    /// С ним гость заходит в лобби, как на обычный сервер.
    pub fn pass(&self) -> &Pass {
        &self.pass
    }

    pub async fn program(&self, id: &str) -> Result<Program> {
        let program = self.fetch(self.url("program", id, None)).await?;
        serde_json::from_slice(&program).map_err(silent)
    }

    /// Без постера смотреть можно, поэтому причина не важна.
    pub async fn poster(&self, id: &str) -> Option<Vec<u8>> {
        self.fetch(self.url("poster", id, None)).await.ok().filter(|poster| poster.len() <= MAX_POSTER)
    }

    /// Ссылка для плеера.
    pub fn episode(&self, id: &str, number: f64) -> String {
        self.url("episode", id, Some(number)).into()
    }

    /// Чем скачивать серию целиком. Если хозяин пропал из сети, загрузка не ждёт его вечно.
    pub fn downloads(&self) -> Result<Client> {
        client(self.own).read_timeout(SILENCE).build().map_err(silent)
    }

    fn url(&self, what: &str, id: &str, number: Option<f64>) -> Url {
        let mut url = self.base.clone();
        url.set_path(&format!("{}{what}", self.base.path()));
        url.query_pairs_mut().append_pair("id", id);
        if let Some(number) = number {
            url.query_pairs_mut().append_pair("number", &number.to_string());
        }
        url
    }

    async fn fetch(&self, url: Url) -> Result<Vec<u8>> {
        let answer = self.client.get(url).timeout(ANSWER).send().await.map_err(silent)?;
        match answer.status() {
            StatusCode::OK => Ok(answer.bytes().await.map_err(silent)?.to_vec()),
            StatusCode::NOT_FOUND => Err(Error::NoEpisode),
            _ => Err(Error::Silent),
        }
    }
}

/// Ни прокси, ни VPN: только та сеть, в которой нашлось лобби.
fn client(own: Ipv4Addr) -> ClientBuilder {
    Client::builder().no_proxy().local_address(IpAddr::V4(own)).connect_timeout(CONNECT)
}

/// Причина нужна только в журнале. Адрес из неё убираем: в нём ключ к серии.
fn silent(error: impl std::error::Error + 'static) -> Error {
    let error: &(dyn std::error::Error + 'static) = &error;
    match error.downcast_ref::<reqwest::Error>() {
        Some(error) => tracing::warn!(
            "хозяин лобби: соединение {}, время вышло {}, ответ {:?}",
            error.is_connect(),
            error.is_timeout(),
            error.status()
        ),
        None => tracing::warn!("хозяин лобби: {error}"),
    }
    Error::Silent
}
