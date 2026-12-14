;; A plugin whose input handler starts a share, for the path where Yapfast's
;; answer is late. `yf_input` calls `yf_call` with a `voice.go_live`, a call the
;; guest waits for, and the end-to-end test answers it only after the input's
;; deadline: the wait gives up and the guest is told `pending`. Then the guest
;; does a little work of its own, a loop of ten million steps (about 10 ms),
;; which is how late it is back in its own code when the host's wait wakes a
;; timer tick late, as a waiting thread on Windows does (15.6 ms).
;;
;; That is Limitless Screenshare's Go live on test12: the helper charged the
;; guest for the time Yapfast took to answer and cancelled it as it came back,
;; "yf_input: timeout". The test checks the instance is never faulted for the
;; host's lateness and still runs.
(module
  (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
  (import "extism:host/env" "store_u8" (func $store_u8 (param i64 i32)))
  (import "extism:host/user" "yf_call" (func $yf_call (param i64) (result i64)))

  (memory 1)
  ;; The 68 bytes of `{"method":"voice.go_live","payload":{"resolution":"1080","fps":120}}`.
  (data (i32.const 0) "{\"method\":\"voice.go_live\",\"payload\":{\"resolution\":\"1080\",\"fps\":120}}")

  (func (export "yf_activate") (result i32) (i32.const 0))
  (func (export "yf_deactivate") (result i32) (i32.const 0))
  (func (export "yf_event") (result i32) (i32.const 0))
  (func (export "yf_input")
    (result i32)
    (local $buffer i64)
    (local $at i64)
    (local $steps i64)
    (local.set $buffer (call $alloc (i64.const 68)))
    (block $done
      (loop $copy
        (br_if $done (i64.ge_u (local.get $at) (i64.const 68)))
        (call $store_u8
          (i64.add (local.get $buffer) (local.get $at))
          (i32.load8_u (i32.wrap_i64 (local.get $at))))
        (local.set $at (i64.add (local.get $at) (i64.const 1)))
        (br $copy)))
    (drop (call $yf_call (local.get $buffer)))
    ;; The guest's own work once the answer is in.
    (local.set $steps (i64.const 10000000))
    (block $worked
      (loop $work
        (br_if $worked (i64.eqz (local.get $steps)))
        (local.set $steps (i64.sub (local.get $steps) (i64.const 1)))
        (br $work)))
    (i32.const 0))
  (func (export "yf_hook") (result i32) (i32.const 0))
  (func (export "yf_command") (result i32) (i32.const 0))
  (func (export "yf_decorate") (result i32) (i32.const 0))
)
