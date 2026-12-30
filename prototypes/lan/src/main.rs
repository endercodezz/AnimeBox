//! Прототип просмотра по локальной сети: лобби и серия на компьютере хозяина.
#![forbid(unsafe_code)]

mod find;
mod key;
mod screen;

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use animebox_server::{Limits, router};
use animebox_together::{Event, Media, Rooms, random_code};
use anyhow::{Context, bail};
use axum::{
    Router,
    extract::{Path, Request},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use tokio::io::{AsyncBufReadExt, BufReader};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use find::Card;
use screen::Player;

const HELP: &str = "\
lan host <серия> [--name имя]     создать лобби и раздать серию
lan find                          какие лобби есть в сети
lan guest <код> [--address IP:порт --salt метка]   найти лобби, войти и смотреть

--own IP   обязательно: свой адрес в общей сети. Через другие адаптеры, например VPN, ничего не отправляем
--hidden   без окна и звука, раз в секунду писать время
--cache N  гость: сколько мегабайт держать про запас, обычно 64, как в приложении
--check N  гость: замерить открытие и перемотки, посмотреть N секунд и выйти

Во время просмотра: p — пауза, число — перемотать на секунду, q — выйти.";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut words = Vec::new();
    let (mut name, mut hidden, mut check) = ("Хозяин".to_owned(), false, None);
    let (mut cache, mut own) = (64, None);
    let (mut address, mut salt, mut code) = (None, None, None);
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().with_context(|| format!("{argument}: нет значения"));
        match argument.as_str() {
            "--name" => name = value()?,
            "--address" => address = Some(value()?.parse::<SocketAddr>()?),
            "--salt" => salt = Some(value()?),
            "--code" => code = Some(value()?),
            "--hidden" => hidden = true,
            "--own" => own = Some(value()?.parse::<Ipv4Addr>()?),
            "--cache" => cache = value()?.parse()?,
            "--check" => check = Some(value()?.parse::<u64>()?),
            _ => words.push(argument),
        }
    }
    let own = own.with_context(|| format!("укажите --own\n\n{HELP}"))?;
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["host", file] => host(own, file.into(), &name, code, hidden).await,
        ["find"] => {
            for found in find::search(own, false).await? {
                println!("{found:?}");
            }
            Ok(())
        }
        ["guest", code] => guest(own, code, address.zip(salt), hidden, check, cache).await,
        _ => bail!("{HELP}"),
    }
}

async fn host(
    own: Ipv4Addr,
    file: PathBuf,
    name: &str,
    code: Option<String>,
    hidden: bool,
) -> anyhow::Result<()> {
    let title = file.file_stem().context("нужен файл")?.to_string_lossy().into_owned();
    let code = code.or_else(|| random_code(key::CODE)).context("случайные числа")?;
    let salt = random_code(16).context("случайные числа")?;
    let listener = tokio::net::TcpListener::bind((own, 0)).await?;
    let port = listener.local_addr()?.port();
    let pass = key::pass(&code, &salt, &format!("{own}:{port}"))?;
    let app = router(Limits { rooms: 1, ..Limits::default() }, pass.entry())
        .merge(episode(&file, key::episode(&pass)));
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await });
    let card = Card { name: name.into(), port, salt: salt.clone() };
    tokio::spawn(async move {
        if let Err(error) = find::answer(own, card).await {
            println!("Найти лобби не смогут: {error}");
        }
    });

    let player = Player::new(hidden, 64)?;
    let rooms = rooms(&player);
    rooms.join(&pass, name, None, name).await?;
    player.report(rooms.clone())?;
    let media = Media { id: "lan:1".into(), number: 1.0, voice: String::new(), title };
    rooms.open(media, None, 0.0);
    player.load(&file.to_string_lossy(), 0.0)?;
    println!("Код: {code}. Порт {port}, метка {salt}");
    if hidden {
        follow_time(&player, u64::MAX).await;
    }
    commands(&rooms).await
}

/// Одна серия и только по секретной ссылке. Перемотку даёт `Range`, его понимает `ServeFile`.
fn episode(file: &std::path::Path, secret: String) -> Router {
    let file = ServeFile::new(file);
    let send = async move |Path(asked): Path<String>, request: Request| -> Response {
        if asked != secret {
            return StatusCode::NOT_FOUND.into_response();
        }
        file.oneshot(request).await.into_response()
    };
    Router::new().route("/episode/{secret}", get(send))
}

async fn guest(
    own: Ipv4Addr,
    code: &str,
    known: Option<(SocketAddr, String)>,
    hidden: bool,
    check: Option<u64>,
    cache: u32,
) -> anyhow::Result<()> {
    let started = Instant::now();
    let (address, salt) = match known {
        Some(known) => known,
        None => {
            let found = find::search(own, true).await?;
            let found = found.into_iter().next().context("лобби в этой сети не нашлось")?;
            println!(
                "Нашли «{}» на {} за {:?}, обходом: {}",
                found.card.name, found.address, found.after, found.swept
            );
            (SocketAddr::new(found.address, found.card.port), found.card.salt)
        }
    };
    let pass = key::pass(code, &salt, &address.to_string())?;
    let player = Player::new(hidden || check.is_some(), cache)?;
    let rooms = rooms(&player);
    let lobby = rooms.lobbies(&pass).await?.into_iter().next().context("лобби закрыто")?;
    let view = rooms.join(&pass, "Гость", Some(&lobby.code), "").await?;
    println!("Вошли через {:?}", started.elapsed());
    let media = view.playback.media.context("хозяин ничего не открыл")?;
    player.report(rooms.clone())?;
    let place = rooms.open(media, None, 0.0).context("связь пропала")?;
    let opening = Instant::now();
    player.load(&format!("http://{address}/episode/{}", key::episode(&pass)), place)?;
    if let Some(seconds) = check {
        return measure(player, rooms, opening, seconds).await;
    }
    if hidden {
        follow_time(&player, u64::MAX).await;
    }
    commands(&rooms).await
}

async fn measure(player: Player, rooms: Rooms, opening: Instant, seconds: u64) -> anyhow::Result<()> {
    let wait = async |before: u32| {
        let player = player.clone();
        tokio::task::spawn_blocking(move || player.wait_frame(before)).await.ok().flatten()
    };
    wait(0).await.context("серия не открылась")?;
    println!("Первый кадр через {:?} после открытия", opening.elapsed());
    rooms.pause(false);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let duration: f64 = player.0.get_property("duration")?;
    // Второй раз — когда часть серии уже могла скачаться про запас.
    for watch in [seconds, 0] {
        for part in [0.5, 0.1, 0.9, 0.3, 0.75, 0.2, 0.6, 0.05] {
            let (before, from) = (player.frames(), Instant::now());
            if !rooms.seek(duration * part) {
                bail!("перемотать нельзя");
            }
            wait(before).await.context("перемотка не закончилась")?;
            let own = from.elapsed();
            while rooms.view().is_some_and(|view| view.playback.waiting) && from.elapsed().as_secs() < 30 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            println!(
                "Перемотка на {:.0} с: кадр {own:?}, оба идут через {:?}",
                duration * part,
                from.elapsed()
            );
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        if watch > 0 {
            let stalls = player.stalls();
            follow_time(&player, watch).await;
            println!("Остановок за {watch} с просмотра: {}", player.stalls() - stalls);
        }
    }
    rooms.leave();
    Ok(())
}

/// Время по часам и место в серии: по ним сравниваем двоих.
async fn follow_time(player: &Player, seconds: u64) {
    for _ in 0..seconds {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        println!("T {now:.3} {:.3}", player.time());
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

fn rooms(player: &Player) -> Rooms {
    Rooms::new(player.clone(), |event| match event {
        Event::State { view } => {
            let names: Vec<_> = view.members.iter().map(|member| member.name.as_str()).collect();
            let playback = &view.playback;
            println!(
                "Лобби: {names:?}, связь {}, пауза {}, ждём {}, место {:.1}",
                view.online, playback.paused, playback.waiting, playback.position
            );
        }
        Event::Chat { name, text, .. } => println!("{name}: {text}"),
        Event::Closed { reason } => println!("Лобби закрыто: {reason}"),
    })
}

async fn commands(rooms: &Rooms) -> anyhow::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        match line.trim() {
            "q" => break,
            "p" => {
                let paused = rooms.view().is_some_and(|view| view.playback.paused);
                rooms.pause(!paused);
            }
            line => {
                if let Ok(seconds) = line.parse() {
                    rooms.seek(seconds);
                } else {
                    println!("{HELP}");
                }
            }
        }
    }
    rooms.leave();
    Ok(())
}
