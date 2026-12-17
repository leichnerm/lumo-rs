{ lib, rustPlatform, buildNpmPackage, importNpmLock, pkg-config, opencv4, openssl, curl }:
let
  frontend = buildNpmPackage {
    pname = "lumo-web";
    version = "0.1.0";
    src = ../frontend;
    npmDeps = importNpmLock { npmRoot = ../frontend; };
    npmConfigHook = importNpmLock.npmConfigHook;
    installPhase = "cp -r dist $out";
  };
in rustPlatform.buildRustPackage {
  pname = "lumo";
  version = "0.1.0";
  src = ../.;
  cargoLock.lockFile = ../Cargo.lock;
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ opencv4 openssl curl ];
  preBuild = ''
    cp -r ${frontend} frontend/dist
  '';
  meta = {
    mainProgram = "lumo";
    platforms = lib.platforms.linux;
  };
}
