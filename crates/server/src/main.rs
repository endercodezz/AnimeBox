use std::{
    fs,
    io::{ErrorKind, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use animebox_server::{Limits, router};
use animebox_together::{Address, EXTENSION, MIN_PASSWORD, PORT, Pass, is_entry, new_password};
use anyhow::{Context, bail};
use tokio::net::TcpListener;

/// Свой пароль к пропуску. В аргументах он остался бы в истории команд.
const PASSWORD: &str = "ANIMEBOX_PASSWORD";

const HELP: &str = "\
Сервер совместного просмотра AnimeBox: общее время и чат. Видео через него не идёт.

Первый запуск создаёт пропуск — файл .animebox для друзей — и показывает пароль к нему:
  animebox-server --address anime.example.org

  --address  домен или IP, по которому сервер видят друзья. Нужен, только чтобы создать пропуск
  --listen   где ждать участников, обычно 0.0.0.0:7733
  --rooms    сколько лобби держать, обычно 200
  --people   сколько человек пускать в лобби, обычно 12
  --per-address сколько соединений держать с одного IP, обычно 24
  --key-file файл с ключом входа, обычно animebox-server.key. Пропуск появляется рядом с ним

Свой пароль к пропуску можно задать в переменной ANIMEBOX_PASSWORD.
Чтобы отозвать старый пропуск, удалите файл с ключом и запустите сервер с --address.";

/// Одного потока хватает: сервер только пересылает короткие сообщения.
#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let mut listen = SocketAddr::from(([0, 0, 0, 0], PORT));
    let mut limits = Limits::default();
    let mut key_file = PathBuf::from("animebox-server.key");
    let mut address = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(name) = arguments.next() {
        if matches!(name.as_str(), "--help" | "-h") {
            println!("{HELP}");
            return Ok(());
        }
        let value = arguments.next().with_context(|| format!("{name}: нет значения"))?;
        let wrong = || format!("{name}: не подходит «{value}»");
        match name.as_str() {
            "--address" => address = Some(Address::parse(&value).with_context(wrong)?),
            "--listen" => listen = value.parse().with_context(wrong)?,
            "--rooms" => limits.rooms = value.parse().with_context(wrong)?,
            "--people" => limits.people = value.parse().with_context(wrong)?,
            "--per-address" => limits.per_address = value.parse().with_context(wrong)?,
            "--key-file" => key_file = value.into(),
            _ => bail!("нет настройки {name}\n\n{HELP}"),
        }
    }
    let key = key(&key_file, address)?;
    let listener = TcpListener::bind(listen).await.with_context(|| format!("{listen} занят"))?;
    println!("Жду участников на {}", listener.local_addr()?);
    let service = router(limits, key).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(stopped()).await?;
    Ok(())
}

/// Ключ входа. Если его ещё нет, создаёт вместе с пропуском.
fn key(file: &Path, address: Option<Address>) -> anyhow::Result<String> {
    let key = match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let address = address.context(
                "ключа ещё нет. Укажите адрес, по которому сервер видят друзья: --address anime.example.org",
            )?;
            return create_key(file, address);
        }
        read => read.with_context(|| format!("не читается {}", file.display()))?,
    };
    let key = key.trim();
    if !is_entry(key) {
        bail!("{} испорчен: удалите его и создайте новый пропуск", file.display());
    }
    if address.is_some() {
        println!("Пропуск уже создан раньше. Чтобы сделать новый, удалите {}", file.display());
    }
    Ok(key.to_owned())
}

fn create_key(file: &Path, address: Address) -> anyhow::Result<String> {
    let password = match std::env::var(PASSWORD) {
        Ok(password) if password.trim().chars().count() < MIN_PASSWORD => {
            bail!("{PASSWORD}: пароль слишком короткий, нужно хотя бы {MIN_PASSWORD} знаков")
        }
        Ok(password) => password.trim().to_owned(),
        Err(_) => new_password().context("система не дала случайных чисел")?,
    };
    let pass = Pass::random(address).context("система не дала случайных чисел")?;
    // В адресе IPv6 и порта есть двоеточия, а Windows не разрешает их в именах файлов.
    let host = pass.address.host.replace(|c: char| !c.is_alphanumeric() && c != '.' && c != '-', "-");
    let friends = file.with_file_name(format!("{host}.{EXTENSION}"));
    let locked = pass.lock(&password).context("не хватило памяти, чтобы зашифровать пропуск")?;
    write_private(&friends, &locked)?;
    write_private(file, &pass.entry())?;
    println!("Создан пропуск: {}", friends.display());
    println!("Пароль к нему: {password}");
    println!("Пароль нигде не сохраняется. Передайте его друзьям отдельно от файла");
    println!(
        "Отправьте его друзьям и удалите с сервера: сам сервер обходится без него и не может прочитать чат"
    );
    Ok(pass.entry())
}

/// Файл читает только его владелец.
fn write_private(file: &Path, text: &str) -> anyhow::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(file).and_then(|mut created| writeln!(created, "{text}"));
    written.with_context(|| format!("не записывается {}", file.display()))
}

async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminated) = signal(SignalKind::terminate()) {
            tokio::select! { _ = terminated.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
