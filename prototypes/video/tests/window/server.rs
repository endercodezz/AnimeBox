//! Сервер для проверки: отдаёт ролики, только если есть нужные Referer и User-Agent, иначе 403.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
};

const USER_AGENT: &str = "AnimeBox-prototype";

/// Работает до конца тестов. Возвращает адрес.
pub fn start(referrer: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // Плеер закрывает соединения, когда захочет: это не ошибка.
            thread::spawn(move || answer(stream, referrer));
        }
    });
    address
}

fn answer(mut stream: TcpStream, referrer: &str) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let mut headers = Vec::new();
    while let Some(line) = lines.next().transpose()?.filter(|line| !line.is_empty()) {
        headers.push(line);
    }
    let sent = |name: &str, value: &str| {
        headers.iter().any(|line| {
            line.split_once(": ").is_some_and(|(n, v)| n.eq_ignore_ascii_case(name) && v == value)
        })
    };
    let path = request.split(' ').nth(1).unwrap_or_default();
    let (status, body) = if !sent("Referer", referrer) || !sent("User-Agent", USER_AGENT) {
        ("403 Forbidden", Vec::new())
    } else {
        match fs::read(super::media(path.trim_start_matches('/'))) {
            Ok(body) => ("200 OK", body),
            Err(_) => ("404 Not Found", Vec::new()),
        }
    };
    let length = body.len();
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")?;
    stream.write_all(&body)
}
