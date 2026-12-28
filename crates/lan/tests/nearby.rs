//! Хозяин и гость на этом же компьютере. Проверки не выходят за `127.0.0.1`.

use std::{
    net::{Ipv4Addr, UdpSocket},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use animebox_lan::{Episode, Error, Found, Guest, Host, Knock, Network, Program, Shelf, search};
use animebox_together::{Event, Media, Rooms, Screen};
use tokio::{
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::{sleep, timeout},
};

const HERE: Network = Network { own: Ipv4Addr::LOCALHOST, everyone: Ipv4Addr::LOCALHOST };
const ID: &str = "animego:/anime/кэйон?a=1&b=2";

struct Disk(PathBuf);

impl Shelf for Disk {
    fn program(&self, id: &str) -> Option<Program> {
        let episodes =
            vec![Episode { number: 1.5, voice: "AniLibria".into(), quality: 720, ..Episode::default() }];
        (id == ID).then(|| Program { title: "Кэйон!".into(), episodes, ..Program::default() })
    }
    fn poster(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn episode(&self, _: &str, number: f64) -> Option<PathBuf> {
        (number == 1.5).then(|| self.0.clone())
    }
}

struct Still;

impl Screen for Still {
    fn pause(&self, _: bool) {}
    fn seek(&self, _: f64) {}
    fn speed(&self, _: f64) {}
}

/// Свободный порт: проверки идут одновременно, а у программы порт один.
fn free_port() -> u16 {
    // Система может выдать только что освободившийся порт второй раз.
    static TAKEN: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut taken = TAKEN.lock().unwrap();
    loop {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        if !taken.contains(&port) {
            taken.push(port);
            return port;
        }
    }
}

async fn open(file: PathBuf) -> (Host, u16, UnboundedReceiver<Knock>) {
    let (send, knocks) = unbounded_channel();
    let port = free_port();
    let host = Host::open("Дима", port, || vec![HERE], Disk(file), move |knock| _ = send.send(knock));
    (host.await.unwrap(), port, knocks)
}

async fn find(port: u16) -> Found {
    let found = search(&[HERE], port, Duration::from_millis(400), false, &[]).await;
    assert_eq!(found.len(), 1);
    found.into_iter().next().unwrap()
}

/// Гость стучится, хозяин решает.
async fn enter(
    host: &Host,
    port: u16,
    knocks: &mut UnboundedReceiver<Knock>,
    allow: bool,
) -> Result<Guest, Error> {
    let lobby = find(port).await;
    let decide = async {
        let Some(Knock::Here { id, name }) = knocks.recv().await else {
            panic!("никто не постучался")
        };
        assert_eq!(name, "Аня");
        assert!(host.answer(id, allow));
        assert_eq!(knocks.recv().await, Some(Knock::Gone { id }));
    };
    tokio::join!(Guest::knock(&lobby, "Аня"), decide).0
}

async fn get(url: &str, range: Option<&str>) -> (u16, Vec<u8>) {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut request = client.get(url);
    if let Some(range) = range {
        request = request.header("range", range);
    }
    let answer = request.send().await.unwrap();
    (answer.status().as_u16(), answer.bytes().await.unwrap().to_vec())
}

#[tokio::test]
async fn guest_watches_the_episode_of_the_host() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Episode 1.5.mkv");
    std::fs::write(&file, b"0123456789").unwrap();
    let (host, port, mut knocks) = open(file).await;
    let lobby = find(port).await;
    assert_eq!(lobby.name, "Дима");

    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    // Пока хозяин ничего не включил, гостю ничего не видно.
    assert!(matches!(guest.program(ID).await, Err(Error::NoEpisode)));
    assert_eq!(get(&guest.episode(ID, 1.5), None).await.0, 404);

    host.show(ID);
    assert_eq!(guest.program(ID).await.unwrap().title, "Кэйон!");
    assert!(guest.poster(ID).await.is_none());
    assert_eq!(get(&guest.episode(ID, 1.5), None).await, (200, b"0123456789".to_vec()));
    assert_eq!(get(&guest.episode(ID, 1.5), Some("bytes=4-6")).await, (206, b"456".to_vec()));
    assert_eq!(get(&guest.episode(ID, 2.0), None).await.0, 404);
    assert_eq!(get(&guest.episode("animego:/anime/other", 1.5), None).await.0, 404);
    let foreign = guest.episode(ID, 1.5).replace("/lan/", "/lan/X");
    assert_eq!(get(&foreign, None).await.0, 404);
}

#[tokio::test]
async fn both_are_in_one_lobby_until_the_host_leaves() {
    let (host, port, mut knocks) = open(PathBuf::new()).await;
    let (send, mut events) = unbounded_channel();
    let owner = Rooms::new(Still, |_| {});
    let friend = Rooms::new(Still, move |event| _ = send.send(event));
    owner.join(host.pass(), "Дима", None, "Дима").await.unwrap();

    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    let lobbies = friend.lobbies(guest.pass()).await.unwrap();
    friend.join(guest.pass(), "Аня", Some(&lobbies[0].code), "").await.unwrap();
    let media = Media { id: ID.into(), number: 1.5, voice: String::new(), title: "Кэйон!".into() };
    owner.open(media.clone(), None, 0.0);
    let arrived = async {
        while let Some(event) = events.recv().await {
            if matches!(event, Event::State { view } if view.playback.media.as_ref() == Some(&media)) {
                return;
            }
        }
    };
    timeout(Duration::from_secs(5), arrived).await.unwrap();

    owner.leave();
    let started = Instant::now();
    host.close().await;
    let over = async {
        while let Some(event) = events.recv().await {
            if matches!(event, Event::Closed { .. }) {
                return;
            }
        }
    };
    timeout(Duration::from_secs(2), over).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(search(&[HERE], port, Duration::from_millis(300), false, &[]).await.is_empty());
}

#[tokio::test]
async fn refused_guest_cannot_knock_again_at_once() {
    let (host, port, mut knocks) = open(PathBuf::new()).await;
    assert!(matches!(enter(&host, port, &mut knocks, false).await, Err(Error::Denied)));
    let again = Guest::knock(&find(port).await, "Аня").await;
    assert!(matches!(again, Err(Error::Denied)));
    assert!(knocks.try_recv().is_err(), "хозяина больше не беспокоим");
}

#[tokio::test]
async fn host_sees_that_the_guest_changed_their_mind() {
    let (host, port, mut knocks) = open(PathBuf::new()).await;
    let lobby = find(port).await;
    let guest = tokio::spawn(async move { Guest::knock(&lobby, "Аня").await.map(|_| ()) });
    let Some(Knock::Here { id, .. }) = knocks.recv().await else { panic!() };
    guest.abort();
    let gone = timeout(Duration::from_secs(5), knocks.recv()).await.unwrap();
    assert_eq!(gone, Some(Knock::Gone { id }));
    assert!(!host.answer(id, true));
}

/// Гость уже смотрит, а хозяин закрывает лобби: раздача обрывается, а не идёт до конца файла.
#[tokio::test]
async fn sharing_stops_with_the_lobby() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.mkv");
    std::fs::write(&file, vec![7; 64 * 1024 * 1024]).unwrap();
    let (host, port, mut knocks) = open(file).await;
    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    host.show(ID);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut answer = client.get(guest.episode(ID, 1.5)).send().await.unwrap();
    assert!(answer.chunk().await.unwrap().is_some());
    host.close().await;
    let mut rest = 0;
    let broken = loop {
        match timeout(Duration::from_secs(5), answer.chunk()).await.unwrap() {
            Ok(Some(chunk)) => rest += chunk.len(),
            Ok(None) => break false,
            Err(_) => break true,
        }
    };
    assert!(broken && rest < 32 * 1024 * 1024, "после закрытия пришло {rest}");
}

#[tokio::test]
async fn second_lobby_on_the_same_computer_is_an_error() {
    let (_host, port, _knocks) = open(PathBuf::new()).await;
    let second = Host::open("Аня", port, || vec![HERE], Disk(PathBuf::new()), |_| {}).await;
    assert!(matches!(second, Err(Error::Busy)));
}

/// Роутер не пропускает вопрос «всем»: найденное лобби не пропадает, пока хозяин отвечает.
#[tokio::test]
async fn known_lobby_is_asked_directly() {
    let (host, port, _knocks) = open(PathBuf::new()).await;
    let deaf = Network { everyone: Ipv4Addr::new(127, 0, 0, 2), ..HERE };
    let wait = Duration::from_millis(300);
    assert!(search(&[deaf], port, wait, false, &[]).await.is_empty());
    let known = [find(port).await];
    assert_eq!(search(&[deaf], port, wait, false, &known).await.len(), 1);
    host.close().await;
    assert!(search(&[deaf], port, wait, false, &known).await.is_empty());
}

/// Докачка: конец приходит, только если файл прежний.
#[tokio::test]
async fn changed_episode_comes_whole() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.mkv");
    std::fs::write(&file, b"0123456789").unwrap();
    let (host, port, mut knocks) = open(file.clone()).await;
    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    host.show(ID);
    let (url, client) = (guest.episode(ID, 1.5), guest.downloads().unwrap());
    let first = client.get(&url).send().await.unwrap();
    let tag = first.headers()["etag"].clone();
    let rest = async || {
        let answer =
            client.get(&url).header("range", "bytes=6-").header("if-range", &tag).send().await.unwrap();
        (answer.status().as_u16(), answer.bytes().await.unwrap().to_vec())
    };
    assert_eq!(rest().await, (206, b"6789".to_vec()));
    std::fs::write(&file, b"abcdefghijkl").unwrap();
    assert_eq!(rest().await, (200, b"abcdefghijkl".to_vec()));
}

/// Сеть хозяина моргнула: прежние ссылки гостя снова работают.
#[tokio::test]
async fn guest_survives_a_network_blink() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.mkv");
    std::fs::write(&file, b"0123").unwrap();
    let networks = Arc::new(Mutex::new(vec![HERE]));
    let (send, mut knocks) = unbounded_channel();
    let (port, now) = (free_port(), networks.clone());
    let look = move || now.lock().unwrap().clone();
    let host = Host::open("Дима", port, look, Disk(file), move |knock| _ = send.send(knock)).await.unwrap();
    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    host.show(ID);
    networks.lock().unwrap().clear();
    sleep(Duration::from_secs(4)).await;
    assert!(search(&[HERE], port, Duration::from_millis(200), false, &[]).await.is_empty());
    networks.lock().unwrap().push(HERE);
    sleep(Duration::from_secs(4)).await;
    let url = guest.episode(ID, 1.5);
    assert_eq!(get(&url, None).await.0, 200);
    let again = guest.again(&find(port).await).unwrap();
    assert_eq!(again.episode(ID, 1.5), url);
    assert_eq!(again.pass().text(), guest.pass().text());
}

/// Лобби хозяина оборвалось без прощания: гости не остаются в нём одни, а порт свободен.
#[tokio::test]
async fn dropped_lobby_lets_everyone_go() {
    let (host, port, mut knocks) = open(PathBuf::new()).await;
    let (send, mut events) = unbounded_channel();
    let owner = Rooms::new(Still, |_| {});
    let friend = Rooms::new(Still, move |event| _ = send.send(event));
    owner.join(host.pass(), "Дима", None, "Дима").await.unwrap();
    let guest = enter(&host, port, &mut knocks, true).await.unwrap();
    let lobbies = friend.lobbies(guest.pass()).await.unwrap();
    friend.join(guest.pass(), "Аня", Some(&lobbies[0].code), "").await.unwrap();
    drop(host);
    let over = async { while !matches!(events.recv().await, Some(Event::Closed { .. })) {} };
    timeout(Duration::from_secs(2), over).await.unwrap();
    let next = Host::open("Дима", port, || vec![HERE], Disk(PathBuf::new()), |_| {}).await;
    assert!(next.is_ok());
}

/// Wi-Fi раздали уже после того, как создали лобби.
#[tokio::test]
async fn new_network_is_noticed() {
    let networks = Arc::new(Mutex::new(Vec::new()));
    let port = free_port();
    let now = networks.clone();
    let _host = Host::open("Дима", port, move || now.lock().unwrap().clone(), Disk(PathBuf::new()), |_| {})
        .await
        .unwrap();
    assert!(search(&[HERE], port, Duration::from_millis(200), false, &[]).await.is_empty());
    networks.lock().unwrap().push(HERE);
    sleep(Duration::from_secs(4)).await;
    find(port).await;
}
