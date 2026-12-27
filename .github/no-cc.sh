#!/bin/sh
# Вместо компилятора C для macOS: `cargo clippy` не линкует программу, и объектные файлы ему не нужны.
# Так код для macOS проверяется на Linux без SDK от Apple.
for argument; do
  [ "$previous" = -o ] && : > "$argument"
  case "$argument" in *.a) printf '!<arch>\n' > "$argument" ;; esac
  previous=$argument
done
exit 0
