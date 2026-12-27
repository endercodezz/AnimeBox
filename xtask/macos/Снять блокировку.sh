#!/bin/bash
# Снимает карантин macOS с AnimeBox. Остальные программы и настройки защиты не меняет.
# Запуск: в Терминале набрать «bash », перетащить этот файл в окно и нажать Enter.

app="/Applications/AnimeBox.app"
if [ ! -d "$app" ] && [ -d "$HOME/Applications/AnimeBox.app" ]; then
  app="$HOME/Applications/AnimeBox.app"
fi

if [ ! -d "$app" ]; then
  image="$(cd "$(dirname "$0")" && pwd)/AnimeBox.app"
  if [ ! -d "$image" ]; then
    echo "Не нашёл AnimeBox. Перетащите её в «Программы» и запустите скрипт ещё раз."
    exit 1
  fi
  echo "Копирую AnimeBox в «Программы»…"
  if ! ditto "$image" "$app"; then
    echo "Не получилось скопировать. Перетащите AnimeBox в «Программы» сами и запустите скрипт ещё раз."
    exit 1
  fi
fi

xattr -dr com.apple.quarantine "$app" 2>/dev/null
if xattr -lr "$app" | grep -q com.apple.quarantine; then
  echo "macOS не дала снять карантин. Разрешите запуск через настройки: это способ 1 в инструкции."
  exit 1
fi
echo "Готово. Теперь AnimeBox открывается как обычно."
