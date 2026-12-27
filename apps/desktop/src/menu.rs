//! Меню macOS. Без него не работают вставка и копирование с клавиатуры.

use tauri::{
    AppHandle, Runtime,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem as Item, Submenu},
};

const QUIT: &str = "quit";

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let name = &app.package_info().name;
    let separator = Item::separator(app)?;
    // Готовый пункт выхода обрывает программу без ExitRequested, и обновление не встаёт.
    let quit = MenuItem::with_id(app, QUIT, format!("Завершить {name}"), true, Some("Cmd+Q"))?;
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                name,
                true,
                &[
                    &Item::about(app, Some(&format!("О программе {name}")), None)?,
                    &separator,
                    &Item::hide(app, Some(&format!("Скрыть {name}")))?,
                    &Item::hide_others(app, Some("Скрыть остальные"))?,
                    &separator,
                    &quit,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Правка",
                true,
                &[
                    &Item::undo(app, Some("Отменить"))?,
                    &Item::redo(app, Some("Повторить"))?,
                    &separator,
                    &Item::cut(app, Some("Вырезать"))?,
                    &Item::copy(app, Some("Скопировать"))?,
                    &Item::paste(app, Some("Вставить"))?,
                    &Item::select_all(app, Some("Выбрать все"))?,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Окно",
                true,
                &[
                    &Item::minimize(app, Some("Свернуть"))?,
                    &Item::fullscreen(app, Some("Полный экран"))?,
                    &separator,
                    &Item::close_window(app, Some("Закрыть"))?,
                ],
            )?,
        ],
    )
}

pub fn on_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    if event.id() == QUIT {
        app.exit(0);
    }
}
