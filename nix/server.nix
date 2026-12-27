# Сервер совместного просмотра: готовый Docker-образ той же версии, что и программа.
release:
{ config, lib, ... }:

let
  cfg = config.services.animebox-server;
in
{
  options.services.animebox-server = {
    enable = lib.mkEnableOption "сервер совместного просмотра AnimeBox";

    address = lib.mkOption {
      type = lib.types.str;
      example = "203.0.113.5";
      description = "IP или домен для пропуска, с портом, если он не 7733: `203.0.113.5:9000`. Нужен только при первом запуске.";
    };

    listen = lib.mkOption {
      type = lib.types.str;
      default = "0.0.0.0";
      example = "127.0.0.1";
      description = "На каком адресе слушать. За nginx или Caddy — `127.0.0.1`.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 7733;
      description = "Порт сервера.";
    };

    openFirewall = lib.mkEnableOption "доступ к порту снаружи";

    extraOptions = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [
        "--rooms"
        "50"
      ];
      description = "Остальные настройки сервера, см. docs/SERVER.md.";
    };
  };

  config = lib.mkIf cfg.enable {
    virtualisation.oci-containers.containers.animebox-server = {
      image = "ghcr.io/endercodezz/animebox-server:${release.version}";
      # Без своей сети у контейнера сервер видит настоящие адреса и считает соединения с каждого.
      extraOptions = [ "--network=host" ];
      volumes = [ "animebox:/data" ];
      cmd = [
        "--address"
        cfg.address
        "--listen"
        "${cfg.listen}:${toString cfg.port}"
      ]
      ++ cfg.extraOptions;
    };

    networking.firewall.allowedTCPPorts = lib.mkIf cfg.openFirewall [ cfg.port ];
  };
}
