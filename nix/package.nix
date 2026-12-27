# Готовый AppImage из релиза: на компьютере пользователя ничего не компилируется.
{
  lib,
  appimageTools,
  fetchurl,
  release,
}:

let
  pname = "animebox";
  inherit (release) version;
  src = fetchurl {
    url = "https://github.com/endercodezz/AnimeBox/releases/download/v${version}/AnimeBox-${version}-Linux-x64.AppImage";
    inherit (release) sha256;
  };
  contents = appimageTools.extract { inherit pname version src; };
in
appimageTools.wrapType2 {
  inherit pname version src;

  extraInstallCommands = ''
    install -D ${contents}/usr/share/applications/AnimeBox.desktop $out/share/applications/AnimeBox.desktop
    cp -r ${contents}/usr/share/icons $out/share/icons
  '';

  meta = {
    description = "Аниме: поиск, просмотр и загрузка серий";
    homepage = "https://github.com/endercodezz/AnimeBox";
    license = lib.licenses.mit;
    mainProgram = pname;
    platforms = [ "x86_64-linux" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
