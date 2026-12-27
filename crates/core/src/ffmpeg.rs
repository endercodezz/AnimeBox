//! Запуск ffmpeg: сборка HLS и DASH в один файл и проверка результата.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use anicli::{Video, VideoKind};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::Command,
};
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub duration: Option<f64>,
    pub video: bool,
    pub audio: bool,
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.args(["-hide_banner", "-nostdin"]).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Для `run`: ход работы идёт в stdout.
fn converter(program: &Path) -> Command {
    let mut command = command(program);
    command.args(["-nostats", "-loglevel", "info", "-progress", "pipe:1", "-y"]);
    command
}

/// Скачивает поток в `target` без перекодирования. `progress` получает долю и размер файла.
pub async fn download(
    program: &Path,
    video: &Video,
    proxy: Option<&str>,
    target: &Path,
    stop: &CancellationToken,
    progress: impl FnMut(Option<f64>, u64),
) -> Result<Option<f64>> {
    let proxy = proxy.map(str::trim).filter(|proxy| !proxy.is_empty());
    if proxy.is_some_and(|proxy| !proxy.starts_with("http://")) {
        // Иначе он молча пошёл бы напрямую.
        return Err(Error::Download("этот поток качается только через прокси вида http://".into()));
    }
    let mut command = converter(program);
    // Обрыв связи не должен ронять всю серию.
    command.args(["-reconnect", "1", "-reconnect_on_network_error", "1", "-reconnect_delay_max", "15"]);
    command.args(["-rw_timeout", "30000000", "-protocol_whitelist", "http,https,tcp,tls,crypto,httpproxy"]);
    if let Some(proxy) = proxy {
        command.args(["-http_proxy", proxy]);
    }
    let mut headers = String::new();
    for (name, value) in &video.headers {
        if name.eq_ignore_ascii_case("user-agent") {
            command.args(["-user_agent", value]);
        } else {
            headers += &format!("{name}: {value}\r\n");
        }
    }
    if !headers.is_empty() {
        command.args(["-headers", &headers]);
    }
    if video.kind == VideoKind::Hls {
        // Имена сегментов на CDN бывают без привычного расширения.
        command.args(["-allowed_extensions", "ALL", "-extension_picky", "0"]);
    }
    command.args(["-i", &video.url, "-map", "0:v:0", "-map", "0:a:0?", "-c", "copy"]).arg(target);
    run(command, stop, progress).await
}

/// Собирает серию из кусочков, которые скачал `hls`.
pub async fn join(
    program: &Path,
    playlists: &[PathBuf],
    target: &Path,
    stop: &CancellationToken,
) -> Result<()> {
    let mut command = converter(program);
    for playlist in playlists {
        command.args([
            "-protocol_whitelist",
            "file,crypto",
            "-allowed_extensions",
            "ALL",
            "-extension_picky",
            "0",
        ]);
        command.arg("-i").arg(playlist);
    }
    let sound = if playlists.len() > 1 { "1:a:0" } else { "0:a:0?" };
    command.args(["-map", "0:v:0", "-map", sound, "-c", "copy"]).arg(target);
    run(command, stop, |_, _| ()).await.map(|_| ())
}

/// Перекодирует видео в HEVC и уменьшает кадр до `height`. Звук остаётся как есть.
pub async fn compress(
    program: &Path,
    source: &Path,
    target: &Path,
    height: u32,
    crf: u32,
    stop: &CancellationToken,
    progress: impl FnMut(Option<f64>, u64),
) -> Result<Option<f64>> {
    let mut command = converter(program);
    command.arg("-i").arg(source).args(["-map", "0:v:0", "-map", "0:a"]);
    command.args(["-vf", &format!("scale=-2:'min({height},ih)'")]);
    command
        .args(["-c:v", "libx265", "-crf", &crf.to_string(), "-preset", "medium", "-c:a", "copy"])
        .arg(target);
    run(command, stop, progress).await
}

/// Ждёт окончания и сообщает о ходе работы. Возвращает длительность исходного видео.
async fn run(
    mut command: Command,
    stop: &CancellationToken,
    mut progress: impl FnMut(Option<f64>, u64),
) -> Result<Option<f64>> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(not_found)?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Error::Download("нет вывода ffmpeg".into()));
    };
    let mut stdout = BufReader::new(stdout).lines();
    let mut stderr = BufReader::new(stderr).lines();
    let (mut duration, mut seconds, mut size) = (None, 0.0, 0);
    let mut last_error = String::new();
    let mut lost = false;
    let (mut out_open, mut err_open) = (true, true);
    while out_open || err_open {
        tokio::select! {
            () = stop.cancelled() => {
                // Дожидаемся процесса, иначе файл останется занятым.
                let _ = child.kill().await;
                return Err(Error::Stopped);
            }
            line = next(&mut stdout), if out_open => match line {
                None => out_open = false,
                Some(line) => match line.split_once('=') {
                    Some(("out_time_us", value)) => seconds = value.trim().parse::<f64>().map_or(seconds, |us| us / 1e6),
                    Some(("total_size", value)) => size = value.trim().parse().unwrap_or(size),
                    Some(("progress", _)) => progress(duration.map(|total: f64| (seconds / total).clamp(0.0, 1.0)), size),
                    _ => {}
                },
            },
            line = next(&mut stderr), if err_open => match line {
                None => err_open = false,
                Some(line) => {
                    duration = duration.or_else(|| parse_duration(&line));
                    let lower = line.to_lowercase();
                    lost |= skipped_piece(&lower);
                    if lower.contains("error") || lower.contains("failed") || lower.contains("invalid") {
                        last_error = line;
                    }
                }
            },
        }
    }
    let success = child.wait().await?.success();
    if success && lost {
        return Err(Error::Download("в серии не хватает кусочков".into()));
    }
    if success {
        return Ok(duration);
    }
    // Ссылки подписаны: в сообщение об ошибке они не попадают.
    let reason: Vec<_> = last_error.split_whitespace().filter(|word| !word.contains("://")).collect();
    Err(Error::Download(if reason.is_empty() {
        "ffmpeg завершился с ошибкой".into()
    } else {
        reason.join(" ")
    }))
}

pub async fn probe(program: &Path, file: &Path) -> Result<Info> {
    let output = command(program).arg("-i").arg(file).output().await.map_err(not_found)?;
    Ok(parse_info(&String::from_utf8_lossy(&output.stderr)))
}

/// Первая строка `ffmpeg -version`.
pub async fn version(program: &Path) -> Result<String> {
    let output = command(program).arg("-version").output().await.map_err(not_found)?;
    Ok(String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or("неизвестная версия").to_owned())
}

/// Ошибка чтения строки значит то же, что конец вывода.
async fn next<R: AsyncRead + Unpin>(lines: &mut tokio::io::Lines<BufReader<R>>) -> Option<String> {
    lines.next_line().await.ok().flatten()
}

fn not_found(error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::NotFound { Error::NoFfmpeg } else { error.into() }
}

/// Кусочек, который не открылся, ffmpeg пропускает и завершается без ошибки.
fn skipped_piece(line: &str) -> bool {
    line.contains("failed too many times, skipping") || line.contains("failed to open fragment of playlist")
}

fn parse_info(text: &str) -> Info {
    let stream = |kind: &str| text.lines().any(|line| line.contains("Stream #") && line.contains(kind));
    Info { duration: text.lines().find_map(parse_duration), video: stream("Video:"), audio: stream("Audio:") }
}

/// `  Duration: 00:23:40.05, start: …`
fn parse_duration(line: &str) -> Option<f64> {
    let time = line.trim().strip_prefix("Duration: ")?.split(',').next()?;
    let mut total = 0.0;
    for part in time.split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    (total > 0.0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_from_ffmpeg_output() {
        let text = "Input #0, matroska\n  Duration: 01:23:40.50, start: 0.0\n  Stream #0:0: Video: h264\n  Stream #0:1(rus): Audio: aac";
        assert_eq!(parse_info(text), Info { duration: Some(5020.5), video: true, audio: true });
        assert_eq!(parse_info("  Duration: N/A, start: 0"), Info::default());
    }
}
