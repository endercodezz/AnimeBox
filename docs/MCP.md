# Управление из ИИ-агента

AnimeBox понимает [MCP](https://modelcontextprotocol.io) — протокол, по которому ИИ-агенты работают с программами. Агент
умеет всё, что и вы в окне: «подбери что-нибудь спокойное и скачай три серии», «включи дальше с того же места», «удали
просмотренное».

## Как подключить

1. Включите **Настройки → Приложение → Управление из ИИ-агента**. Подключение скопируется.
2. Вставьте его агенту. Для Claude Code там же есть готовая команда для терминала.

Агент работает, пока открыт AnimeBox. Потеряли подключение — выключите и включите тумблер, оно скопируется снова.

Другим агентам нужны тип `http`, адрес `http://127.0.0.1:7737/mcp` и заголовок `Authorization: Bearer <ключ>`.

## Что агент может

| Раздел | Инструменты |
|---|---|
| Поиск | `search`, `discover`, `title`, `voices` |
| Просмотр | `play`, `player`, `pause`, `seek`, `stop`, `set_volume`, `set_speed`, `set_quality`, `set_audio_track`, `set_subtitles`, `set_fullscreen`, `open_page` |
| Загрузки и диск | `download`, `downloads`, `control_download`, `library`, `rescan_library`, `delete_episodes` |
| Списки и история | `lists`, `set_list`, `mark_watched`, `history`, `forget_history` |
| Вместе | `lobby`, `lobbies`, `connect_server`, `join_lobby`, `nearby_lobbies`, `host_nearby`, `enter_nearby`, `answer_guest`, `say`, `gather`, `lobby_episodes`, `save_from_host`, `leave_lobby` |
| Программа | `settings`, `change_settings`, `sources`, `check_source`, `diagnostics`, `update_state`, `check_update`, `restart_to_update`, `import_old`, `open_website` |

## Безопасность

- По умолчанию выключено. Подключиться можно только с этого компьютера и только с ключом, страницам в браузере программа
  не отвечает.
- Списки, историю и чат лобби увидит ИИ, которым вы пользуетесь.
- Пропуск на сервер, пароль прокси и сам ключ программа агенту не показывает.
- Опасные действия, например удаление серий, помечены: агент может спросить разрешение. Спрашивать ли, решают его
  настройки, а не AnimeBox.
- Никому не отдавайте скопированное подключение: в нём ключ.
