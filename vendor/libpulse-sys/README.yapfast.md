# Yapfast's PulseAudio bindings patch

Upstream: https://github.com/jnqnfe/pulse-binding-rust, crate libpulse-sys 1.23.0.
The original C ABI declarations are retained as input to a macro. The macro
loads the system soname at runtime and caches each resolved function pointer.
The link and pkg-config build script are removed, so an ALSA-only system can
start Yapfast. The unused variadic pa_proplist_setf declaration is omitted.
The application checks availability before using any PulseAudio functions.
