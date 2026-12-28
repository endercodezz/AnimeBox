//! Поиск лобби в сети. Гость спрашивает всех сразу, хозяин отвечает только спросившему.
//!
//! Работаем только через один адаптер, который указал человек. В остальные сети, например в VPN, не уходит ни пакета.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

use animebox_together::PORT;
use serde::{Deserialize, Serialize};
use tokio::{net::UdpSocket, time::timeout};

const QUESTION: &[u8] = b"animebox-lan-1?";
/// Пакет по Wi-Fi может потеряться, поэтому спрашиваем несколько раз.
const REPEATS: u32 = 4;
const PAUSE: Duration = Duration::from_millis(500);

/// Название аниме сюда не кладём: его увидел бы любой в сети.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub name: String,
    pub port: u16,
    /// Случайная метка лобби, она же соль для ключа.
    pub salt: String,
}

#[derive(Debug)]
pub struct Found {
    pub card: Card,
    pub address: IpAddr,
    pub after: Duration,
    /// Ответил только на обход адресов по одному.
    pub swept: bool,
}

/// `own` — свой адрес в нужной сети.
pub async fn answer(own: Ipv4Addr, card: Card) -> std::io::Result<()> {
    let socket = UdpSocket::bind((own, PORT)).await?;
    // Windows отдаёт вопрос «всем» обычному сокету, а Linux и macOS — только открытому на адресе «всем».
    let common = if cfg!(unix) { Some(UdpSocket::bind((everyone(own)?, PORT)).await?) } else { None };
    let card = serde_json::to_vec(&card)?;
    let (mut buffer, mut shared) = ([0; 64], [0; 64]);
    loop {
        let to_all = async {
            match &common {
                Some(common) => common.recv_from(&mut shared).await,
                None => std::future::pending().await,
            }
        };
        let (received, direct) = tokio::select! {
            received = socket.recv_from(&mut buffer) => (received, true),
            received = to_all => (received, false),
        };
        // Windows сообщает ошибкой, что прошлый гость уже не слушает. Это не повод останавливаться.
        let Ok((length, guest)) = received else { continue };
        let question = if direct { &buffer[..length] } else { &shared[..length] };
        if question == QUESTION {
            let _ = socket.send_to(&card, guest).await;
        }
    }
}

/// `one` — хватит первого найденного.
pub async fn search(own: Ipv4Addr, one: bool) -> std::io::Result<Vec<Found>> {
    let everyone = everyone(own)?;
    let socket = UdpSocket::bind((own, 0)).await?;
    socket.set_broadcast(true)?;
    let started = Instant::now();
    let mut found = Vec::new();
    for _ in 0..REPEATS {
        let _ = socket.send_to(QUESTION, (everyone, PORT)).await;
        listen(&socket, started, false, &mut found).await;
        if one && !found.is_empty() {
            return Ok(found);
        }
    }
    if found.is_empty() {
        // Некоторые роутеры не пропускают вопрос «всем», но пропускают вопрос по адресу.
        let [a, b, c, _] = own.octets();
        for last in 1..255 {
            let _ = socket.send_to(QUESTION, (Ipv4Addr::new(a, b, c, last), PORT)).await;
        }
        for _ in 0..3 {
            listen(&socket, started, true, &mut found).await;
        }
    }
    Ok(found)
}

async fn listen(socket: &UdpSocket, started: Instant, swept: bool, found: &mut Vec<Found>) {
    let mut seen: HashSet<String> = found.iter().map(|found| found.card.salt.clone()).collect();
    let mut buffer = [0; 1024];
    let end = Instant::now() + PAUSE;
    while let Ok(received) =
        timeout(end.saturating_duration_since(Instant::now()), socket.recv_from(&mut buffer)).await
    {
        let Ok((length, from)) = received else { continue };
        let Ok(card) = serde_json::from_slice::<Card>(&buffer[..length]) else { continue };
        if seen.insert(card.salt.clone()) {
            found.push(Found { card, address: SocketAddr::ip(&from), after: started.elapsed(), swept });
        }
    }
}

/// Адрес «всем» в сети, где у нас адрес `own`.
fn everyone(own: Ipv4Addr) -> std::io::Result<Ipv4Addr> {
    let found = if_addrs::get_if_addrs()?.into_iter().find_map(|interface| match interface.addr {
        if_addrs::IfAddr::V4(address) if address.ip == own => address.broadcast,
        _ => None,
    });
    found.ok_or_else(|| std::io::Error::other(format!("у этого компьютера нет сети с адресом {own}")))
}
