# Keep the dev shell's test tools at the versions used by CI until nixpkgs
# catches up. The release archives are pinned for both Linux architectures.
{ pkgs }:
{
  bun = pkgs.bun.overrideAttrs (old: rec {
    version = "1.5.0";
    src = passthru.sources.${pkgs.stdenv.hostPlatform.system};
    passthru = old.passthru // {
      sources = {
        x86_64-linux = pkgs.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${version}/bun-linux-x64-baseline.zip";
          hash = "sha256-leV+7L4V1FcLA1O60Onu4zZWyKTlM67oZ3ga2+LacB0=";
        };
        aarch64-linux = pkgs.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${version}/bun-linux-aarch64.zip";
          hash = "sha256-JPAjC8twdHz0iSAZeiK6TgV9Z2NjgaOnZLanf3Bi8Vk=";
        };
      };
    };
  });

  cargo-nextest = pkgs.stdenvNoCC.mkDerivation rec {
    pname = "cargo-nextest";
    version = "0.9.154";
    src = pkgs.fetchurl {
      url = "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${version}/cargo-nextest-${version}-${pkgs.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl.tar.gz";
      hash = {
        x86_64-linux = "sha256-IOiBHM615IqtrsY1tfhCmTPTWKtwGJHy7rsxqOHAgKE=";
        aarch64-linux = "sha256-F1z6J2waXxPibqRf91/tfpfiKzjQa80d0GRdnEIMY1g=";
      }.${pkgs.stdenv.hostPlatform.system};
    };
    sourceRoot = ".";
    dontConfigure = true;
    dontBuild = true;
    installPhase = ''
      runHook preInstall
      install -Dm755 cargo-nextest "$out/bin/cargo-nextest"
      runHook postInstall
    '';
  };
}
