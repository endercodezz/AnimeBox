//! Пропуск `.animebox`, который перетащили в окно. Путь к файлу интерфейсу не отдаём, только содержимое.

use std::path::{Path, PathBuf};

use animebox_together::EXTENSION;
use serde::Serialize;
use tauri::{DragDropEvent, Emitter, Window, WindowEvent, async_runtime};

use crate::commands::read_pass;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Dropped {
    /// Файл держат над окном.
    Over,
    Away,
    File {
        text: String,
    },
    Wrong {
        reason: String,
    },
}

pub fn on_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::DragDrop(event) = event else { return };
    let dropped = match event {
        DragDropEvent::Enter { paths, .. } if pass(paths).is_some() => Dropped::Over,
        DragDropEvent::Leave => Dropped::Away,
        DragDropEvent::Drop { paths, .. } => match pass(paths) {
            Some(file) => return read(window.clone(), file.to_owned()),
            None if paths.is_empty() => Dropped::Away,
            None => Dropped::Wrong {
                reason: format!("сюда можно перетащить только файл .{EXTENSION}")
            },
        },
        _ => return,
    };
    let _ = window.emit("pass", dropped);
}

fn read(window: Window, file: PathBuf) {
    async_runtime::spawn(async move {
        let dropped = match read_pass(&file).await {
            Ok(text) => Dropped::File { text },
            Err(reason) => Dropped::Wrong { reason },
        };
        let _ = window.emit("pass", dropped);
    });
}

fn pass(paths: &[PathBuf]) -> Option<&Path> {
    let fits = |path: &&PathBuf| path.extension().is_some_and(|it| it.eq_ignore_ascii_case(EXTENSION));
    paths.iter().find(fits).map(PathBuf::as_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_pass_among_dropped_files() {
        let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(pass(&files(&["a.png", "друзья.AnimeBox"])), Some(Path::new("друзья.AnimeBox")));
        assert_eq!(pass(&files(&["a.png", "animebox", "a.animebox.txt"])), None);
    }
}
