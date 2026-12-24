//! Local byte conversions. No host calls, shared buffers or plugin-independent cache.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rquickjs::{Ctx, Exception, Function, IntoJs, Result, TypedArray, Value, convert::List};

// One native call at a time. QuickJS owns the input, encoded bytes, and joined
// output. Only decoding needs a Rust temporary, at most three UTF-8 bytes per
// input byte for replacement characters (plus String capacity).
const CHUNK: usize = 64 * 1024;

/// A plugin that never reads a codec pays only for this factory. Its only
/// source is a compiled-in constant, independent of the guest's data.
pub(super) fn loader<'js>(ctx: &Ctx<'js>, cancelled: Arc<AtomicBool>) -> Result<Function<'js>> {
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, apply: Function<'js>, slice: Function<'js>, code: Function<'js>| {
            check(&ctx, &cancelled)?;
            let create: Function<'js> = ctx.eval(include_str!("utf8.js"))?;
            let (encode, decode) = functions(&ctx, &cancelled)?;
            create.call::<_, Value<'js>>((encode, decode, CHUNK, apply, slice, code))
        },
    )
}

fn functions<'js>(
    ctx: &Ctx<'js>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(Function<'js>, Function<'js>)> {
    let stop = cancelled.clone();
    let encode = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, text: rquickjs::String<'js>| {
            check(&ctx, &stop)?;
            // The bootstrap splits primitive strings before this conversion.
            // QuickJS charges both the C string and the copy to the runtime.
            let text = text.to_cstring()?;
            TypedArray::<u8>::new_copy(ctx, text.as_bytes())
        },
    )?;
    let stop = cancelled.clone();
    let decode = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, input: TypedArray<'js, u8>, lossy: bool, start: usize| {
            check(&ctx, &stop)?;
            decode_part(&ctx, &input, lossy, start)
        },
    )?;
    Ok((encode, decode))
}

fn check(ctx: &Ctx<'_>, cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(Exception::throw_message(ctx, "execution deadline exceeded"));
    }
    Ok(())
}

fn decode_part<'js>(
    ctx: &Ctx<'js>,
    input: &TypedArray<'js, u8>,
    lossy: bool,
    start: usize,
) -> Result<Value<'js>> {
    // SAFETY: the plugin lock gives this thread exclusive use of the runtime.
    // Buffers never cross runtimes. JS_NewStringLen copies the bytes without
    // running JS. Finish that copy before constructing the result array, then
    // borrow the view again on each chunk.
    let Some(bytes) = (unsafe { input.as_bytes() }).and_then(|b| b.get(start..)) else {
        return Err(Exception::throw_type(
            ctx,
            "invalid or detached UTF-8 input",
        ));
    };
    let mut end = bytes.len().min(CHUNK);
    let more = end < bytes.len();
    if more {
        // Leave a possible partial character for the next chunk. Four
        // consecutive continuation bytes cannot belong to one character.
        for back in 0..=3 {
            if bytes[end - back] & 0xc0 != 0x80 {
                end -= back;
                break;
            }
        }
    }
    let text = if lossy {
        String::from_utf8_lossy(&bytes[..end])
    } else if let Ok(valid) = std::str::from_utf8(&bytes[..end]) {
        std::borrow::Cow::Borrowed(valid)
    } else {
        return Ok(Value::new_undefined(ctx.clone()));
    };
    let text = rquickjs::String::from_str(ctx.clone(), &text)?;
    if more {
        List((text, start + end)).into_js(ctx)
    } else {
        Ok(text.into_value())
    }
}
