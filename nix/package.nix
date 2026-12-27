{ lib
, stdenv
, rustPlatform
, pkg-config
, makeWrapper
, alsa-lib
, fontconfig
, gtk3
, libGL
, libx11
, libxcursor
, libxi
, libxinerama
, libxkbcommon
, libxrandr
, wayland
, webkitgtk_4_1
}:

let
  cargoToml = builtins.fromTOML (builtins.readFile ../Cargo.toml);
  version = cargoToml.workspace.package.version;
  runtimeLibs = [
    alsa-lib
    fontconfig
    gtk3
    libGL
    libx11
    libxcursor
    libxi
    libxinerama
    libxkbcommon
    libxrandr
    wayland
    webkitgtk_4_1
  ];
  libraryPath = lib.makeLibraryPath runtimeLibs;
in
rustPlatform.buildRustPackage {
  pname = "terminator-workspace";
  inherit version;

  src = lib.cleanSource ../.;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "--locked"
    "-p" "terminator"
    "-p" "terminator-daemon"
    "-p" "terminator-hook"
  ];

  nativeBuildInputs = [ pkg-config makeWrapper wayland ];
  buildInputs = runtimeLibs;

  doCheck = false;

  installPhase = ''
    runHook preInstall
    install -Dm755 target/release/terminator $out/libexec/terminator-workspace/terminator
    install -Dm755 target/release/terminator-daemon $out/libexec/terminator-workspace/terminator-daemon
    install -Dm755 target/release/terminator-hook $out/libexec/terminator-workspace/terminator-hook
    makeWrapper $out/libexec/terminator-workspace/terminator $out/bin/terminator-workspace \
      --prefix LD_LIBRARY_PATH : "${libraryPath}" \
      --prefix XDG_DATA_DIRS : "${gtk3}/share/gsettings-schemas/${gtk3.name}:$out/share"
    ln -s $out/libexec/terminator-workspace/terminator-hook $out/bin/terminator-workspace-hook
    install -Dm644 crates/app/assets/branding/terminator-512.png \
      $out/share/icons/hicolor/512x512/apps/terminator-workspace.png
    install -Dm644 packaging/linux/terminator-workspace.desktop.in \
      $out/share/applications/terminator-workspace.desktop
    runHook postInstall
  '';

  meta = {
    description = "Native terminal workspace with persistent sessions and agent hooks";
    homepage = "https://github.com/aiman2039/terminator";
    license = lib.licenses.mit;
    mainProgram = "terminator-workspace";
    platforms = lib.platforms.linux;
  };
}
