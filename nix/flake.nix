{
  description = "Yapfast native desktop development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { nixpkgs, ... }: {
    devShells = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system:
    let
      pkgs = import nixpkgs { inherit system; };
      native = import ./native.nix { inherit pkgs; };
      inherit (native) webrtc libraries runtimeLibraries;
      llvmPackages = pkgs.llvmPackages_23;
      testingTools = import ./testing-tools.nix { inherit pkgs; };
      windowsShell = arch:
        let
          sha256 = {
            x64 = "0a56a5c91b3b7b4222082b8a09388d16a802cde22d67295beb24c55700755b30";
            arm64 = "929bd9e5682549eb3d43104e59c6c561f3d429f29caefea1c227b94839e7c5b7";
          }.${arch};
          archive = pkgs.fetchurl {
            url = "https://github.com/livekit/rust-sdks/releases/download/webrtc-51ef663/webrtc-win-${arch}-release.zip";
            inherit sha256;
          };
          webrtc = pkgs.runCommand "talk-libwebrtc-windows-${arch}-51ef663" {
            nativeBuildInputs = [ pkgs.unzip ];
          } ''
            unzip -q ${archive} -d unpacked
            mv unpacked/win-${arch}-release "$out"
          '';
        in pkgs.mkShell ({
          nativeBuildInputs = with pkgs; [
            rustup cargo-xwin cmake ninja protobuf python3 curl jq zip
            llvmPackages.clang llvmPackages.lld llvmPackages.llvm llvmPackages.libclang
            nasm
          ] ++ pkgs.lib.optionals (arch == "x64") [ pkgs.wineWow64Packages.stable pkgs.xvfb-run ];
          CC = "clang";
          CXX = "clang++";
          PROTOC = "${pkgs.protobuf}/bin/protoc";
          LK_CUSTOM_WEBRTC = "${webrtc}";
          YAPFAST_WINDOWS_ARCH = arch;
          YAPFAST_WEBRTC_ARCHIVE_HASH = sha256;
          LIBCLANG_PATH = "${llvmPackages.libclang.lib}/lib";
        } // pkgs.lib.optionalAttrs (arch == "arm64") {
          # ring calls clang directly for Windows ARM64. The Nix compiler
          # wrapper adds Linux flags that the MSVC target cannot use.
          YAPFAST_XWIN_CLANG_BIN = "${llvmPackages.clang-unwrapped}/bin";
          HOST_CC = "${llvmPackages.clang}/bin/clang";
          HOST_CXX = "${llvmPackages.clang}/bin/clang++";
        });
    in {
      default = pkgs.mkShell ({
        nativeBuildInputs = with pkgs; [
          rustup pkg-config cmake ninja llvmPackages.clang llvmPackages.libclang
          protobuf curl jq docker-compose python3 llvmPackages.llvm
          # pasta, nftables and iproute2 isolate one voice test participant's network.
          passt nftables iproute2
          # Runs testing/fake_discord.ts, and its tests side by side.
          testingTools.bun testingTools.cargo-nextest
          # Reads and converts a fake environment's pictures and videos
          # (testing/fake_discord_env.ts). A host's own ffprobe can fail under
          # this shell's LD_LIBRARY_PATH, as Ubuntu's does.
          ffmpeg-headless
          # Commits, and fetches back, the repositories the plugin tests
          # install from: those tests run it, they don't link it.
          git
          # Assembles x264's x86-64 code (vendor/x264-src).
          nasm
        ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isAarch64 [ llvmPackages.lld ];
        buildInputs = libraries;
        # The libraries Yapfast opens at run time, such as the Vulkan loader,
        # which no runpath names.
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibraries ++ [ pkgs.stdenv.cc.cc.lib ]);
        CC = "clang";
        CXX = "clang++";
        LIBCLANG_PATH = "${llvmPackages.libclang.lib}/lib";
        PROTOC = "${pkgs.protobuf}/bin/protoc";
        # webrtc-sys must not download binaries from inside a Nix build sandbox.
        LK_CUSTOM_WEBRTC = "${webrtc}";
        shellHook = ''
          export LD_LIBRARY_PATH="/run/opengl-driver/lib:$LD_LIBRARY_PATH"
          # Only people see the greeting; commands run through the shell don't.
          [ -t 1 ] && echo "Yapfast dev shell. Run scripts/check --fast or cargo run --profile fast."
        '';
      } // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
        # The Nix ld wrapper adds the libraries' runpath for builds run outside the shell.
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = pkgs.writeShellScript "yapfast-linker" ''
          exec ${llvmPackages.clang}/bin/clang --ld-path=${pkgs.mold}/bin/ld.mold "$@"
        '';
      });
    } // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
      windows = windowsShell "x64";
      windows-arm64 = windowsShell "arm64";
    });
  };
}
