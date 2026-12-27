{
  description = "AnimeBox: аниме с выбором озвучки, загрузкой серий и совместным просмотром";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux";
      # Версию и сумму AppImage сюда пишет release.yml.
      release = nixpkgs.lib.importJSON ./release.json;
      animebox = nixpkgs.legacyPackages.${system}.callPackage ./package.nix { inherit release; };
    in
    {
      packages.${system} = {
        inherit animebox;
        default = animebox;
      };
      nixosModules.server = import ./server.nix release;
    };
}
