;; Split: a sample of round 14's host calls, through the real helper.
;;
;;   activate      `ui.mark_row` on one channel's row: a SPLIT badge, a
;;                 tooltip and a Join button
;;   row_click     a Ctrl-click or middle click its manifest takes:
;;                 `ui.open_beside` with the clicked room
;;   channel.rows  its row's Join button: `voice.join` with the row's room
;;
;; Every literal lives in this module's memory and is copied into the
;; kernel's one byte at a time, as `controls/plugin.wat` does.
(module
  (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
  (import "extism:host/env" "store_u8" (func $store_u8 (param i64 i32)))
  (import "extism:host/env" "input_length" (func $input_length (result i64)))
  (import "extism:host/env" "input_load_u8" (func $input_load_u8 (param i64) (result i32)))
  (import "extism:host/user" "yf_call" (func $yf_call (param i64) (result i64)))

  (memory 1)
  ;; mark: 195 bytes
  (data (i32.const 256) "{\"method\":\"ui.mark_row\",\"payload\":{\"room\":\"discord:1:2\",\"badges\":[{\"text\":\"SPLIT\",\"tone\":\"accent\"}],\"tooltip\":\"Ctrl-click opens it beside\",\"buttons\":[{\"id\":\"join\",\"icon\":\"play\",\"label\":\"Join\"}]}}")
  ;; beside_head: 46 bytes
  (data (i32.const 480) "{\"method\":\"ui.open_beside\",\"payload\":{\"room\":\"")
  ;; join_head: 42 bytes
  (data (i32.const 544) "{\"method\":\"voice.join\",\"payload\":{\"room\":\"")
  ;; tail: 3 bytes
  (data (i32.const 608) "\"}}")
  ;; pat_row_click: 18 bytes
  (data (i32.const 640) "\"kind\":\"row_click\"")
  ;; pat_room: 8 bytes
  (data (i32.const 688) "\"room\":\"")
  ;; pat_rows_slot: 21 bytes
  (data (i32.const 720) "\"slot\":\"channel.rows\"")
  ;; pat_subject: 11 bytes
  (data (i32.const 768) "\"subject\":\"")

  (func $copy_out (param $from i32) (param $length i64) (result i64)
    (local $buffer i64)
    (local $at i64)
    (local.set $buffer (call $alloc (local.get $length)))
    (block $done
      (loop $copy
        (br_if $done (i64.ge_u (local.get $at) (local.get $length)))
        (call $store_u8
          (i64.add (local.get $buffer) (local.get $at))
          (i32.load8_u (i32.add (local.get $from) (i32.wrap_i64 (local.get $at)))))
        (local.set $at (i64.add (local.get $at) (i64.const 1)))
        (br $copy)))
    (local.get $buffer))

  (func $ask (param $from i32) (param $length i32) (result i64)
    (call $yf_call (call $copy_out (local.get $from) (i64.extend_i32_u (local.get $length)))))

  ;; Where the input has the literal at `pattern`, the offset just past it, or -1.
  (func $find (param $pattern i32) (param $length i32) (result i64)
    (local $at i64)
    (local $i i32)
    (local $end i64)
    (local.set $end (i64.sub (call $input_length) (i64.extend_i32_u (local.get $length))))
    (block $none
      (loop $next
        (br_if $none (i64.gt_s (local.get $at) (local.get $end)))
        (local.set $i (i32.const 0))
        (block $differs
          (loop $compare
            (if (i32.ge_u (local.get $i) (local.get $length))
              (then (return (i64.add (local.get $at) (i64.extend_i32_u (local.get $length))))))
            (br_if $differs
              (i32.ne
                (call $input_load_u8 (i64.add (local.get $at) (i64.extend_i32_u (local.get $i))))
                (i32.load8_u (i32.add (local.get $pattern) (local.get $i)))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $compare)))
        (local.set $at (i64.add (local.get $at) (i64.const 1)))
        (br $next)))
    (i64.const -1))

  ;; Calls the host with the literal at `head`, the input's words from `at` up
  ;; to the next quote, and `"}}`.
  (func $call_with (param $head i32) (param $head_length i32) (param $at i64)
    (local $out i32)
    (local $byte i32)
    (memory.copy (i32.const 8192) (local.get $head) (local.get $head_length))
    (local.set $out (i32.add (i32.const 8192) (local.get $head_length)))
    (block $done
      (loop $copy
        (local.set $byte (call $input_load_u8 (local.get $at)))
        (br_if $done (i32.eq (local.get $byte) (i32.const 34)))
        (br_if $done (i32.ge_u (local.get $out) (i32.const 16000)))
        (i32.store8 (local.get $out) (local.get $byte))
        (local.set $out (i32.add (local.get $out) (i32.const 1)))
        (local.set $at (i64.add (local.get $at) (i64.const 1)))
        (br $copy)))
    (memory.copy (local.get $out) (i32.const 608) (i32.const 3))
    (drop (call $ask (i32.const 8192)
      (i32.sub (i32.add (local.get $out) (i32.const 3)) (i32.const 8192)))))

  (func (export "yf_activate") (result i32)
    (drop (call $ask (i32.const 256) (i32.const 195)))
    (i32.const 0))
  (func (export "yf_deactivate") (result i32) (i32.const 0))
  (func (export "yf_event") (result i32) (i32.const 0))
  (func (export "yf_hook") (result i32) (i32.const 0))
  (func (export "yf_decorate") (result i32) (i32.const 0))
  (func (export "yf_command") (result i32) (i32.const 0))
  (func (export "yf_input") (result i32)
    (local $at i64)
    (if (i64.ge_s (call $find (i32.const 640) (i32.const 18)) (i64.const 0))
      (then
        (local.set $at (call $find (i32.const 688) (i32.const 8)))
        (if (i64.ge_s (local.get $at) (i64.const 0))
          (then (call $call_with (i32.const 480) (i32.const 46) (local.get $at))))
        (return (i32.const 0))))
    (if (i64.ge_s (call $find (i32.const 720) (i32.const 21)) (i64.const 0))
      (then
        (local.set $at (call $find (i32.const 768) (i32.const 11)))
        (if (i64.ge_s (local.get $at) (i64.const 0))
          (then (call $call_with (i32.const 544) (i32.const 42) (local.get $at))))))
    (i32.const 0))
)
