//! Поиск лобби. Гость спрашивает всех в сети, хозяин отвечает только спросившему.

use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::{net::UdpSocket, time::timeout};

use crate::{Network, PROTOCOL};

const QUESTION: &[u8] = b"animebox-lan?";
const MAX_CARD: usize = 1024;

/// Название аниме сюда не кладём: его увидел бы любой в сети.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Card {
    pub protocol: u32,
    /// Случайная метка лобби.
    pub id: String,
    /// Имя хозяина.
    pub name: String,
    pub port: u16,
}

/// Лобби, которое нашлось рядом.
#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub(crate) own: Ipv4Addr,
    pub(crate) address: SocketAddrV4,
    pub(crate) protocol: u32,
}

/// Отвечает на вопросы из одной сети.
pub(crate) struct Answering {
    direct: UdpSocket,
    /// Linux и macOS отдают вопрос «всем» только сокету, открытому на этом адресе. Windows — обычному.
    common: Option<UdpSocket>,
}

impl Answering {
    pub async fn open(network: Network, port: u16) -> std::io::Result<Self> {
        let direct = UdpSocket::bind((network.own, port)).await?;
        let common = if cfg!(unix) && network.everyone != network.own {
            Some(UdpSocket::bind((network.everyone, port)).await?)
        } else {
            None
        };
        Ok(Self { direct, common })
    }

    pub async fn run(self, card: Card) {
        let card = serde_json::to_vec(&card).unwrap_or_default();
        tokio::join!(self.listen(Some(&self.direct), &card), self.listen(self.common.as_ref(), &card));
    }

    async fn listen(&self, socket: Option<&UdpSocket>, card: &[u8]) {
        let Some(socket) = socket else { return };
        let mut buffer = [0; 64];
        loop {
            match socket.recv_from(&mut buffer).await {
                Ok((length, guest)) if &buffer[..length] == QUESTION => {
                    let _ = self.direct.send_to(card, guest).await;
                }
                Ok(_) => {}
                // Windows сообщает ошибкой, что прошлый гость уже не слушает. Если сети больше нет, ошибки
                // пойдут подряд: пауза не даёт занять ими процессор.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }
}

/// Спрашивает все сети разом и ждёт ответов.
///
/// `sweep` — спросить ещё и каждый соседний адрес: некоторые роутеры не пропускают вопрос «всем».
/// `known` — кто нашёлся в прошлый раз. Их спрашиваем лично, иначе за таким роутером лобби то появлялось бы, то
/// пропадало.
pub async fn search(
    networks: &[Network],
    port: u16,
    wait: Duration,
    sweep: bool,
    known: &[Found],
) -> Vec<Found> {
    let answers = join_all(networks.iter().map(|network| ask(*network, port, wait, sweep, known))).await;
    let mut found: Vec<Found> = Vec::new();
    for lobby in answers.into_iter().flatten().flatten() {
        // По кабелю и по Wi-Fi может ответить один и тот же компьютер.
        if !found.iter().any(|known| known.id == lobby.id) {
            found.push(lobby);
        }
    }
    found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    found
}

async fn ask(
    network: Network,
    port: u16,
    wait: Duration,
    sweep: bool,
    known: &[Found],
) -> std::io::Result<Vec<Found>> {
    let socket = UdpSocket::bind((network.own, 0)).await?;
    socket.set_broadcast(true)?;
    let mut found = Vec::new();
    // Пакет по Wi-Fi может потеряться, поэтому спрашиваем дважды.
    for _ in 0..2 {
        let _ = socket.send_to(QUESTION, (network.everyone, port)).await;
        for lobby in known.iter().filter(|lobby| lobby.own == network.own) {
            let _ = socket.send_to(QUESTION, (*lobby.address.ip(), port)).await;
        }
        if sweep {
            let [a, b, c, own] = network.own.octets();
            for last in (1..255).filter(|last| *last != own) {
                let _ = socket.send_to(QUESTION, (Ipv4Addr::new(a, b, c, last), port)).await;
            }
        }
        listen(&socket, network.own, wait / 2, &mut found).await;
    }
    Ok(found)
}

async fn listen(socket: &UdpSocket, own: Ipv4Addr, wait: Duration, found: &mut Vec<Found>) {
    let end = Instant::now() + wait;
    let mut buffer = [0; MAX_CARD];
    while let Ok(received) =
        timeout(end.saturating_duration_since(Instant::now()), socket.recv_from(&mut buffer)).await
    {
        // Адрес берём из ответа: сам хозяин не знает, под каким его видно.
        let Ok((length, SocketAddr::V4(from))) = received else { continue };
        let Ok(card) = serde_json::from_slice::<Card>(&buffer[..length]) else { continue };
        let name = animebox_together::clean(&card.name, animebox_together::MAX_NAME);
        found.push(Found {
            id: card.id,
            name: if name.is_empty() { "Без имени".into() } else { name },
            own,
            address: SocketAddrV4::new(*from.ip(), card.port),
            protocol: card.protocol,
        });
    }
}

impl Card {
    pub fn new(id: String, name: String, port: u16) -> Self {
        Self { protocol: PROTOCOL, id, name, port }
    }
}
