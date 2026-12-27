# AnimeBox в NixOS

Пакет берёт готовый AppImage из релиза, а остальное — из кэша nixpkgs. На вашем компьютере ничего не компилируется.
Нужен процессор x86-64 и включённые flakes.

## Попробовать без установки

```bash
nix run github:endercodezz/AnimeBox/nix
```

## Установить

Добавьте источник и пакет в свой `flake.nix`:

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  inputs.animebox.url = "github:endercodezz/AnimeBox/nix";

  outputs = { nixpkgs, animebox, ... }: {
    nixosConfigurations.имя-компьютера = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ./configuration.nix
        { environment.systemPackages = [ animebox.packages.x86_64-linux.default ]; }
      ];
    };
  };
}
```

Без NixOS, только с Nix: `nix profile install github:endercodezz/AnimeBox/nix`.

## Обновить

Сам себя AnimeBox здесь не обновляет: файлы программы принадлежат системе. Выполните `nix flake update animebox` и
пересоберите систему.

## Сервер совместного просмотра

Тот же flake даёт модуль. Он запускает готовый Docker-образ той же версии:

```nix
{
  imports = [ animebox.nixosModules.server ];
  services.animebox-server = {
    enable = true;
    address = "203.0.113.5"; # IP или домен, по которому сервер видят друзья
    openFirewall = true;
  };
}
```

За nginx или Caddy вместо `openFirewall` укажите `listen = "127.0.0.1"`. Остальные настройки передаются через
`extraOptions`, их список — в [SERVER.md](SERVER.md).

Пропуск и пароль к нему:

```bash
sudo podman logs animebox-server
sudo podman cp animebox-server:/data/203.0.113.5-7733.animebox .
sudo podman exec animebox-server rm /data/203.0.113.5-7733.animebox
```

Файл назван по адресу, точное имя есть в журнале.

## Как это устроено

Описание лежит в папке [`nix/`](../nix). После каждого релиза `release.yml` копирует её в ветку `nix` и дописывает
`release.json` с версией и суммой AppImage, поэтому ставить нужно именно из ветки `nix`.
