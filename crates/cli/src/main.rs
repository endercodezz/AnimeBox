//! Проверка ядра без окна.

use std::path::PathBuf;

use animebox_core::{Core, Event, JobState, Paths};
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "animebox-cli", about = "AnimeBox без окна")]
struct Args {
    /// Папка для базы и серий.
    #[arg(long, default_value = ".tmp/cli")]
    home: PathBuf,
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Найти тайтл во всех источниках.
    Search { query: String },
    /// Подборки для главной.
    Discover,
    /// Описание и серии.
    Title { id: String },
    /// Озвучки серии.
    Voices { id: String, number: f64 },
    /// Получить ссылку на видео.
    Play { id: String, number: f64, voice: Option<String> },
    /// Скачать серии: `1 2 3`.
    Download {
        id: String,
        #[arg(required = true)]
        numbers: Vec<f64>,
        #[arg(long)]
        voice: Option<String>,
        #[arg(long, default_value_t = 1080)]
        quality: u32,
    },
    /// Скачанные серии.
    Library,
    /// Проверить источники: все или один.
    Check { source: Option<String> },
    /// Сведения для сообщения об ошибке.
    Diagnostics,
    /// Сверить библиотеку с диском.
    Rescan,
    /// Перенести данные из папки AnimeBox 1.x или 2.0.
    Import { folder: PathBuf },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_max_level(tracing::Level::WARN).init();
    let args = Args::parse();
    let home = std::path::absolute(&args.home)?;
    let core =
        Core::open(Paths { data: home.join("data"), library: home.join("library"), ffmpeg: args.ffmpeg })?;
    match args.command {
        Command::Search { query } => {
            for source in core.search(&query, |_| ()).await {
                println!(
                    "{}: {}",
                    source.label,
                    source.error.unwrap_or_else(|| source.hits.len().to_string())
                );
                for found in source.hits.iter().take(5) {
                    let year = found.hit.year.map(|year| format!(" ({year})")).unwrap_or_default();
                    println!("  {}{year}  {}", found.hit.title, found.id);
                }
            }
        }
        Command::Discover => {
            for shelf in core.discover().await {
                println!("{} ({}): {}", shelf.name, shelf.source, shelf.items.len());
                for found in shelf.items.iter().take(4) {
                    let episode =
                        found.item.episode.map(|number| format!(", серия {number}")).unwrap_or_default();
                    println!("  {}{episode}  {}", found.item.hit.title, found.id);
                }
            }
        }
        Command::Title { id } => {
            let title = core.title(&id).await?;
            println!("{} / {}\n{}", title.title, title.original.unwrap_or_default(), title.description);
            for episode in title.episodes {
                let mark = if episode.downloaded { " ✓" } else { "" };
                println!("  {} {}{mark}", episode.number, episode.name.unwrap_or_default());
            }
        }
        Command::Voices { id, number } => {
            for voice in core.voices(&id, number).await? {
                println!("{}", voice.name);
            }
        }
        Command::Play { id, number, voice } => {
            let video = core.play(&id, number, voice.as_deref(), None).await?;
            println!("{} · {} · {}p\n{}", video.voice, video.host, video.quality, video.url);
        }
        Command::Download { id, numbers, voice, quality } => {
            core.save_settings(animebox_core::Settings { quality, ..core.settings()? })?;
            let mut events = core.events();
            core.download(&id, &numbers, voice.as_deref()).await?;
            loop {
                let jobs = core.jobs()?;
                if jobs.iter().all(|job| matches!(job.state, JobState::Done | JobState::Failed)) {
                    let failed = jobs.iter().find(|job| job.state == JobState::Failed);
                    if let Some(job) = failed {
                        bail!("серия {}: {}", job.number, job.error.as_deref().unwrap_or("ошибка"));
                    }
                    break;
                }
                if let Event::Job { job } = events.recv().await.context("очередь остановлена")?
                {
                    let share = job.progress.map_or("…".into(), |share| format!("{:.0} %", share * 100.0));
                    println!("серия {}: {:?} {share} {} МБ", job.number, job.state, job.bytes / 1_000_000);
                }
            }
        }
        Command::Import { folder } => {
            let done = core.import_old(&std::path::absolute(folder)?)?;
            println!("серий: {}, история: {}, нет на месте: {}", done.episodes, done.history, done.missing);
        }
        Command::Check { source } => {
            for info in core.sources()? {
                if source.as_deref().map_or(info.enabled, |id| id == info.id) {
                    println!("{}: {:?}", info.label, core.check_source(info.id).await?);
                }
            }
        }
        Command::Diagnostics => print!("{}", core.diagnostics().await?),
        Command::Rescan => {
            let done = core.rescan()?;
            println!("найдено: {}, убрано: {}", done.added, done.removed);
            for folder in done.unknown {
                println!("неизвестный тайтл: {folder}");
            }
        }
        Command::Library => {
            for title in core.library()? {
                println!("{} — {} МБ", title.title, title.size / 1_000_000);
                for episode in title.episodes {
                    println!(
                        "  {} · {} · {}p · на месте: {}",
                        episode.number, episode.voice, episode.quality, episode.available
                    );
                }
            }
        }
    }
    core.shutdown().await;
    Ok(())
}
