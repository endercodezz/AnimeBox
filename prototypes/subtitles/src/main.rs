//! Подходят ли русские субтитры Anime365 к видео с наших сайтов. Подробности и результаты — в README.
#![forbid(unsafe_code)]

mod anime365;
mod ass;
mod sync;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use anicli::{Client, Player, Source, Title, Video, VideoKind};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::{process::Command, sync::Semaphore};

/// Запрос, номер MyAnimeList, серия.
const TITLES: [(&str, u64, f64); 22] = [
    ("Cowboy Bebop", 1, 3.0),
    ("Shinseiki Evangelion", 30, 2.0),
    ("Death Note", 1535, 5.0),
    ("Code Geass: Hangyaku no Lelouch", 1575, 4.0),
    ("K-On!", 5680, 2.0),
    ("Fullmetal Alchemist: Brotherhood", 5114, 10.0),
    ("Steins;Gate", 9253, 6.0),
    ("Shingeki no Kyojin", 16498, 3.0),
    ("One Punch Man", 30276, 4.0),
    ("Mob Psycho 100", 32182, 5.0),
    ("Vinland Saga", 37521, 7.0),
    ("Kimetsu no Yaiba", 38000, 8.0),
    ("Jujutsu Kaisen", 40748, 9.0),
    ("Spy x Family", 50265, 5.0),
    ("Bocchi the Rock!", 47917, 5.0),
    ("Sousou no Frieren", 52991, 10.0),
    ("Dungeon Meshi", 52701, 6.0),
    ("Dandadan", 57334, 4.0),
    // Выходят сейчас, осень 2026.
    ("Seitokai ni mo Ana wa Aru!", 61578, 10.0),
    ("Kyoufu Collector", 63053, 10.0),
    ("Spirit Circle", 65323, 3.0),
    ("Kusuriya no Hitorigoto 3rd Season", 61987, 6.0),
];

/// Видео и субтитры к нему. Лежит в кеше, чтобы менять расчёт без повторных запросов.
#[derive(Serialize, Deserialize)]
struct Case {
    title: String,
    number: f64,
    source: String,
    voice: String,
    host: String,
    /// Как нашли тайтл на Anime365 и тот ли он.
    matched: String,
    seconds: f64,
    audio: PathBuf,
    subtitles: Vec<Subtitle>,
}

#[derive(Serialize, Deserialize)]
struct Subtitle {
    id: u64,
    authors: String,
    release: String,
    seconds: f64,
    file: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let cache = PathBuf::from(args.next().unwrap_or_else(|| "../../.tmp/subtitles".into()));
    match command.as_str() {
        "collect" => {
            // Номера MyAnimeList, если нужны не все.
            let only: Vec<u64> = args.filter_map(|id| id.parse().ok()).collect();
            collect(&cache, &only).await
        }
        "measure" => measure(&cache),
        _ => bail!("использование: subtitles-prototype collect|measure [папка кеша] [номера MyAnimeList]"),
    }
}

async fn collect(cache: &Path, only: &[u64]) -> Result<()> {
    fs::create_dir_all(cache)?;
    let client = Client::new(None)?;
    // К Anime365 обращаемся строго по очереди, видео качаем по пять.
    let (site, downloads) = (Arc::new(Semaphore::new(1)), Arc::new(Semaphore::new(5)));
    let mut tasks = Vec::new();
    for (query, mal, number) in TITLES.into_iter().filter(|title| only.is_empty() || only.contains(&title.1))
    {
        for source in [Source::Yummy, Source::AnimeGo] {
            let (client, cache) = (client.clone(), cache.to_owned());
            let (site, downloads) = (site.clone(), downloads.clone());
            tasks.push(tokio::spawn(async move {
                let name = format!("{query} {number} {}", source.label());
                match one(&client, &cache, source, (query, mal, number), &site, &downloads).await {
                    Ok(count) => println!("готово  {name}: видео {count}"),
                    Err(error) => println!("ошибка  {name}: {error:#}"),
                }
            }));
        }
    }
    for task in tasks {
        task.await?;
    }
    Ok(())
}

async fn one(
    client: &Client,
    cache: &Path,
    source: Source,
    (query, mal, number): (&str, u64, f64),
    site: &Semaphore,
    downloads: &Semaphore,
) -> Result<usize> {
    let slug = format!("{mal}-{number}-{}", source.id());
    if cache.join(format!("{slug}-0.json")).exists() {
        return Ok(0);
    }
    let _turn = downloads.acquire().await?;
    let title = find(client, source, query, mal).await?;
    let episode = title.episodes.iter().find(|e| e.number == number).context("у нас нет такой серии")?;

    let turn = site.acquire().await?;
    let (series, matched) = match source {
        // У Yummy Anime есть номер MyAnimeList, у AnimeGO только название.
        Source::Yummy => {
            (anime365::by_mal(client, mal).await?.context("нет на Anime365")?, "номер".to_owned())
        }
        _ => {
            // Названия на сайтах расходятся: «Cowboy Bebop» на Anime365 записан как «CBB», а русское то же.
            let mut series = Err(anyhow::anyhow!("у тайтла нет названия"));
            for name in title.original.iter().chain([&title.title]) {
                series = by_name(client, name, title.year).await;
                if series.is_ok() {
                    break;
                }
            }
            let series = series?;
            let right = if series.my_anime_list_id == Some(mal) {
                "название"
            } else {
                "название, НЕ ТОТ"
            };
            (series, right.to_owned())
        }
    };
    let found = anime365::subtitles(client, series.id, number).await?;
    drop(turn);
    if found.is_empty() {
        bail!("на Anime365 нет русских субтитров");
    }

    let mut done = 0;
    let mut problems = Vec::new();
    for player in choose(client.players(source, episode).await?) {
        // Озвучка с одним и тем же названием бывает в нескольких плеерах, поэтому сбой не страшен.
        let audio = cache.join(format!("{slug}-{done}.pcm"));
        let seconds = match sound(client, &player, &audio).await {
            Ok(seconds) => seconds,
            Err(error) => {
                problems.push(format!("{} {}: {error:#}", player.voice, player.host));
                continue;
            }
        };
        // Ближайшие по длительности и ещё одни другие: так видно, помогает ли длительность выбрать.
        let mut list = found.clone();
        list.sort_by(|a, b| (a.seconds() - seconds).abs().total_cmp(&(b.seconds() - seconds).abs()));
        let last = list.last().filter(|_| list.len() > 1).cloned();
        // Второй файл — самый непохожий по длине.
        let order: Vec<_> = list.iter().take(4).chain(&last).cloned().collect();
        let mut subtitles: Vec<Subtitle> = Vec::new();
        for (index, item) in order.into_iter().enumerate() {
            let enough = subtitles.len() == 2 || (!subtitles.is_empty() && index < 4 && last.is_some());
            if enough || subtitles.iter().any(|subtitle| subtitle.id == item.id) {
                continue;
            }
            let file = cache.join(format!("{}.ass", item.id));
            if !file.exists() {
                let _turn = site.acquire().await?;
                match anime365::ass(client, item.id).await {
                    Ok(text) => fs::write(&file, text)?,
                    // У части переводов отдельного файла нет.
                    Err(error) => {
                        println!("нет файла {} {}: {error:#}", item.id, query);
                        continue;
                    }
                }
            }
            subtitles.push(Subtitle {
                id: item.id,
                seconds: item.seconds(),
                authors: item.authors_summary.unwrap_or_default(),
                release: item.quality_type.unwrap_or_default(),
                file,
            });
        }
        if subtitles.is_empty() {
            bail!("ни у одного перевода нет файла");
        }
        let case = Case {
            title: query.into(),
            number,
            source: source.label().into(),
            voice: player.voice,
            host: player.host,
            matched: matched.clone(),
            seconds,
            audio,
            subtitles,
        };
        fs::write(cache.join(format!("{slug}-{done}.json")), serde_json::to_vec_pretty(&case)?)?;
        done += 1;
        if done == 2 {
            break;
        }
    }
    if done == 0 {
        bail!("видео не открылось: {}", problems.join("; "));
    }
    Ok(done)
}

/// Тайтл на нашем сайте. Чтобы не мерить чужую серию, сверяем номер MyAnimeList или точное название.
async fn find(client: &Client, source: Source, query: &str, mal: u64) -> Result<Title> {
    let plain = |text: &str| text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    for hit in client.search(source, query).await?.into_iter().take(8) {
        let right = if source == Source::Yummy {
            let url = format!("https://api.yani.tv/anime/{}", hit.key);
            let body = client.http().get(&url).send().await?.text().await?;
            let answer: serde_json::Value = serde_json::from_str(&body)?;
            answer["response"]["remote_ids"]["myanimelist_id"].as_u64() == Some(mal)
        } else {
            hit.original.as_deref().is_some_and(|name| plain(name) == plain(query))
        };
        if right {
            return Ok(client.title(source, &hit.key).await?);
        }
    }
    bail!("у нас не нашли")
}

/// Так искало бы приложение: по названию и году.
async fn by_name(client: &Client, name: &str, year: Option<u16>) -> Result<anime365::Series> {
    let plain = |text: &str| text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let found = anime365::by_name(client, name).await?;
    let exact = |series: &&anime365::Series| {
        let titles = series.titles.as_object().into_iter().flat_map(|titles| titles.values());
        titles.filter_map(|title| title.as_str()).any(|title| plain(title) == plain(name))
    };
    let same_year = |series: &&anime365::Series| year.is_none() || series.year == year;
    let best = found.iter().find(|s| exact(s) && same_year(s)).or_else(|| found.iter().find(exact));
    best.cloned().with_context(|| format!("«{name}» по названию не нашли"))
}

/// Сначала оригинальный звук, затем озвучки в порядке сайта: у них бывает своя нарезка.
fn choose(players: Vec<Player>) -> Vec<Player> {
    let original = |player: &Player| player.voice.to_lowercase().contains("субтитр");
    let (mut first, rest): (Vec<_>, Vec<_>) = players.into_iter().partition(original);
    first.truncate(1);
    let mut voices = HashSet::new();
    let known =
        |player: &Player| ["kodik", "aniboom", "cvh", "aksor", "sibnet"].contains(&player.host.as_str());
    first.extend(rest.into_iter().filter(known).filter(|player| voices.insert(player.voice.clone())).take(5));
    first
}

/// Скачивает только звук. Возвращает длительность.
async fn sound(client: &Client, player: &Player, file: &Path) -> Result<f64> {
    let videos = client.videos(player).await?;
    let Video { url, kind, headers, .. } =
        videos.into_iter().min_by_key(|v| v.quality).context("нет видео")?;
    let headers: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-rw_timeout", "30000000", "-headers", &headers]);
    if kind == VideoKind::Hls {
        ffmpeg.args(["-allowed_extensions", "ALL", "-extension_picky", "0"]);
    }
    ffmpeg.args(["-i", &url, "-map", "0:a:0", "-vn"]);
    // Полоса голоса. `aresample` сохраняет паузы, если звук начинается не с нуля.
    ffmpeg.args(["-af", "aresample=async=1:first_pts=0,highpass=f=250,lowpass=f=3400"]);
    ffmpeg.args(["-ac", "1", "-ar", "8000", "-f", "s16le"]).arg(file);
    ffmpeg.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(900), ffmpeg.output()).await??;
    let seconds = fs::metadata(file).map_or(0, |data| data.len()) as f64 / 16000.0;
    if !output.status.success() || seconds < 600.0 {
        // Адрес видео в вывод не попадает: в нём бывает подпись.
        bail!("ffmpeg: {}, получено {seconds:.0} с", output.status);
    }
    Ok(seconds)
}

fn measure(cache: &Path) -> Result<()> {
    let mut cases: Vec<Case> = Vec::new();
    for entry in fs::read_dir(cache)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "json") {
            cases.push(serde_json::from_slice(&fs::read(path)?)?);
        }
    }
    cases.sort_by(|a, b| (&a.title, &b.source, &a.voice).cmp(&(&b.title, &a.source, &b.voice)));
    println!(
        "| Серия | Сайт, плеер | Озвучка | Субтитры | Длина видео / сабов | Сдвиг | Уверенность | По четвертям | Чужие сабы | Итог |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    let mut totals = std::collections::BTreeMap::new();
    for (index, case) in cases.iter().enumerate() {
        let speech = sync::speech(&fs::read(&case.audio)?);
        for (order, subtitle) in case.subtitles.iter().enumerate() {
            let lines = ass::dialogue(&fs::read_to_string(&subtitle.file)?);
            let end = lines.last().map_or(0.0, |line| line.1);
            let Some(fit) = sync::fit(&speech, &lines, (0.0, end), 0.0, sync::REACH) else {
                println!("| {} {} | мало реплик в {} |", case.title, case.number, subtitle.id);
                continue;
            };
            let quarter = end / 4.0;
            let shifts: Vec<Option<f64>> = (0..4)
                .map(|part| {
                    let range = (quarter * f64::from(part), quarter * f64::from(part + 1));
                    let fit = sync::fit(&speech, &lines, range, fit.shift, 40.0)?;
                    (fit.sure >= 5.0).then_some(fit.shift)
                })
                .collect();
            let parts: Vec<_> =
                shifts.iter().map(|shift| shift.map_or("?".into(), |shift| format!("{shift:+.1}"))).collect();
            let verdict = verdict(fit, &shifts);
            let choice = if order == 0 {
                "ближайшие по длине"
            } else {
                "самые непохожие"
            };
            *totals.entry((choice, verdict)).or_insert(0) += 1;
            // Контроль: субтитры другого аниме не должны «подойти».
            let other = cases.iter().cycle().skip(index + 1).find(|c| c.title != case.title);
            let wrong = other
                .and_then(|other| fs::read_to_string(&other.subtitles[0].file).ok())
                .and_then(|text| {
                    let lines = ass::dialogue(&text);
                    sync::fit(&speech, &lines, (0.0, lines.last()?.1), 0.0, sync::REACH)
                })
                .map_or(0.0, |fit| fit.sure);
            println!(
                "| {} {} | {}, {} | {} | {} {} ({}) | {:.0} / {:.0} | {:+.2} | {:.1} | {} | {:.1} | {verdict} |",
                case.title,
                case.number,
                case.source,
                case.host,
                case.voice,
                subtitle.id,
                subtitle.authors,
                subtitle.release,
                case.seconds,
                subtitle.seconds,
                fit.shift,
                fit.sure,
                parts.join(" "),
                wrong,
            );
        }
    }
    println!();
    for ((choice, verdict), count) in totals {
        println!("- {choice}, {verdict}: {count}");
    }
    Ok(())
}

/// До полусекунды расхождение почти незаметно.
const FINE: f64 = 0.5;

fn verdict(fit: sync::Fit, parts: &[Option<f64>]) -> &'static str {
    let known: Vec<f64> = parts.iter().flatten().copied().collect();
    if fit.sure < 6.0 || known.len() < 2 {
        return "не совпало";
    }
    let (low, high) = known.iter().fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(*s), h.max(*s)));
    if low >= -FINE && high <= FINE {
        "сразу"
    } else if high - low <= FINE {
        "один сдвиг"
    } else {
        "сдвиг меняется"
    }
}
