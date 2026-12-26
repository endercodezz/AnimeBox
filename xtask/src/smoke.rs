//! Запуск собранной программы в пустой папке.

use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};

use crate::root;

const WAIT: Duration = Duration::from_secs(60);
/// Столько программа должна проработать, когда всё уже открылось.
const HOLD: Duration = Duration::from_secs(5);
/// Эти строки пишет в журнал `apps/desktop/src/main.rs`.
const EXPECTED: [&str; 3] = ["видео готово", "интерфейс загружен", "ffmpeg version"];

pub fn run(program: &Path) -> Result<()> {
    let home = root().join("target/smoke");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home)?;
    let mut child = Command::new(fs::canonicalize(program)?)
        .env("ANIMEBOX_HOME", &home)
        .current_dir(&home)
        .spawn()
        .with_context(|| format!("не запустился {}", program.display()))?;
    let started = Instant::now();
    let mut ready: Option<Instant> = None;
    let result = loop {
        thread::sleep(Duration::from_millis(300));
        let log = fs::read_to_string(home.join("data/animebox.log")).unwrap_or_default();
        if let Some(status) = child.try_wait()? {
            break Err(format!("программа завершилась: {status}\n{log}"));
        }
        let missing: Vec<_> = EXPECTED.into_iter().filter(|line| !log.contains(line)).collect();
        if missing.is_empty() && ready.get_or_insert_with(Instant::now).elapsed() > HOLD {
            break Ok(());
        }
        if ready.is_none() && started.elapsed() > WAIT {
            break Err(format!("не дождались: {}\n{log}", missing.join(", ")));
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    match result {
        Ok(()) if home.join("data/animebox.db").is_file() => {
            println!("{}: запускается", program.display());
            Ok(())
        }
        Ok(()) => bail!("база не создана"),
        Err(problem) => bail!("{problem}"),
    }
}
