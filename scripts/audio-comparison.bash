# Shared by compare-noise-suppression and compare-room-echo.
audio_python() {
  nix shell --impure --expr "(builtins.getFlake \"path:$PWD/nix\").inputs.nixpkgs.legacyPackages.\${builtins.currentSystem}.python3.withPackages (ps: [ps.numpy ps.scipy ps.pesq])" \
    -c python3 -I "$@"
}

audio_tests() {
  cargo test --profile fast --locked -p yapfast-core --lib --no-run --message-format json |
    jq -er 'select(.profile.test == true and .target.name == "yapfast_core") | .executable // empty'
}

process_recording() {
  local input=$1 prefix=$2
  YAPFAST_AUDIO_IN="$input" YAPFAST_AUDIO_OUT="$prefix.s16" \
    "$tests" --exact discord_audio::processes_a_recording --ignored --nocapture >"$prefix.log"
  # An unmatched libtest filter exits successfully and leaves any previous audio in place.
  if ! grep -q 'test result: ok. 1 passed;' "$prefix.log" || [[ ! -s "$prefix.s16" ]]; then
    echo "No recording produced for $input; see $prefix.log" >&2
    return 1
  fi
}

block_time() {
  grep -oE '[0-9.]+(ns|µs|ms|s) a block' "$1"
}
