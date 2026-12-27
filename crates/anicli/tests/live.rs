//! Проверка на настоящих сайтах: `cargo test -p anicli --test live -- --ignored --nocapture`.

use anicli::{Client, Player, Source, Video};

/// Поиск → серии → озвучки → ссылка → первые байты видео. Возвращает число рабочих плееров.
async fn walk(source: Source, query: &str) -> usize {
    let client = Client::new(None).unwrap();
    let hits = client.search(source, query).await.expect("поиск");
    let hit = hits.first().expect("поиск ничего не нашёл");
    let title = client.title(source, &hit.key).await.expect("тайтл");
    let episode = title.episodes.first().expect("нет серий");
    let players = client.players(source, episode).await.expect("озвучки");
    println!(
        "{}: {} — серий {}, озвучек и плееров {}",
        source.label(),
        title.title,
        title.episodes.len(),
        players.len()
    );

    let mut checked: Vec<&str> = Vec::new();
    let mut working = 0;
    for player in &players {
        if checked.contains(&player.host.as_str()) {
            continue;
        }
        checked.push(&player.host);
        match open(&client, player).await {
            Ok(video) => {
                working += 1;
                println!("  {} ({}): {:?} {}p", player.host, player.voice, video.kind, video.quality);
            }
            Err(error) => println!("  {} ({}): {error}", player.host, player.voice),
        }
    }
    working
}

async fn open(client: &Client, player: &Player) -> Result<Video, String> {
    let video = client.videos(player).await.map_err(|e| e.to_string())?.remove(0);
    let mut request = client.http().get(&video.url).header("Range", "bytes=0-1023");
    for (name, value) in &video.headers {
        request = request.header(name, value);
    }
    let status = request.send().await.map_err(|e| e.without_url().to_string())?.status();
    if status.is_success() { Ok(video) } else { Err(format!("видео: {status}")) }
}

macro_rules! live {
    ($($name:ident: $source:ident, $query:literal;)*) => {$(
        #[tokio::test]
        #[ignore = "ходит на настоящий сайт"]
        async fn $name() {
            assert!(walk(Source::$source, $query).await > 0, "ни один плеер не работает");
        }
    )*};
}

live! {
    animego: AnimeGo, "кэйон";
    animego_new: AnimeGo, "фрирен";
    animego_film: AnimeGo, "твоё имя";
    aniliberty: AniLiberty, "naruto";
    animevost: AnimeVost, "naruto";
    yummy: Yummy, "наруто";
    yummy_new: Yummy, "фрирен";
    dreamcast: DreamCast, "жизнь с нуля";
    sameband: SameBand, "кагуя";
    anilib: AniLib, "naruto";
}

#[tokio::test]
#[ignore = "ходит на настоящий сайт"]
async fn large_poster() {
    let client = Client::new(None).expect("клиент");
    let poster = client.poster("Провожающая в последний путь Фрирен", None).await.expect("ответ Shikimori");
    println!("{poster:?}");
    assert!(poster.is_some());
}
