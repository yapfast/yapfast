//! Whether the desktop asks for light or dark, for a theme's Auto choice. On
//! Linux, the desktop portal's `org.freedesktop.appearance` `color-scheme`,
//! read at the start, each time the portal says it changed and whenever a
//! portal takes its name: winit gives no theme on X11, and on Wayland only
//! the one the app set, so iced's own reading always gives no preference
//! there.

use std::{future::Future, pin::Pin, task::Poll, time::Duration};

use futures_util::{
    Stream, StreamExt,
    future::{self, Either},
    stream,
};
use yapfast_core::themes::Mode;
use yapfast_iced::ColorSchemes;
use zbus::{
    Connection, MatchRule, MessageStream,
    message::{Message, Type},
    zvariant::{OwnedValue, Value},
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
/// How long each call of a read waits for its answer, as libdbus's default:
/// the bus itself may never answer for a portal that hangs. zbus only stops
/// the waiting, once the call has been sent whole.
const ANSWER: Duration = Duration::from_secs(25);

/// The desktop's light or dark, as it is now and then as it changes; nothing
/// where the session bus can't be listened to, or until a portal answers.
pub fn changes() -> ColorSchemes {
    stream::once(listen())
        .filter_map(|listening| async {
            listening
                .inspect_err(|error| {
                    tracing::debug!(%error, "the desktop's colour scheme can't be followed");
                })
                .ok()
        })
        .flatten()
        .boxed()
}

async fn listen() -> zbus::Result<impl Stream<Item = Mode> + Send> {
    let connection = zbus::connection::Builder::session()?
        .method_timeout(ANSWER)
        .build()
        .await?;
    let changed = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(PORTAL)?
        .path(PATH)?
        .interface(SETTINGS)?
        .member("SettingChanged")?
        .arg(0, NAMESPACE)?
        .arg(1, KEY)?
        .build();
    let owner = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BUS)?
        .path(BUS_PATH)?
        .interface(BUS)?
        .member("NameOwnerChanged")?
        .arg(0, PORTAL)?
        .build();
    // Both are listened to before the first read, so nothing between them
    // and it is missed. What the first hears while the second is set up is
    // only taken: that read comes after it.
    let mut changed = MessageStream::for_match_rule(changed, &connection, Some(4)).await?;
    let owners = draining(
        &mut changed,
        MessageStream::for_match_rule(owner, &connection, Some(4)),
    )
    .await?;
    let changed = changed.map(|message| broadcast(message).is_some());
    let appeared = owners.map(|message| broadcast(message).and_then(appearance).is_some());
    Ok(follow(stream::select(changed, appeared), move || {
        read(connection.clone())
    }))
}

/// The setting as each read of it answers: one at the start, and one more
/// after each signal `asked` gives that counts. A `SettingChanged` carries
/// the new value, but Yapfast hears it and a portal's change of owner
/// through zbus streams of their own, merged without the order the bus sent
/// them in. So neither is trusted for more than that something changed.
///
/// A read is never dropped half done, as zbus may have sent only part of
/// its call: a signal heard while it waits makes its answer old, and one
/// more read follows it for all that was heard meanwhile. So the last
/// answer given is of a read begun after the last signal that counted, if
/// that read answers; if it doesn't, the mode before it stays. The read is
/// polled before each signal is taken, and the stream yields after each
/// one, counted or not, so signals that keep coming can't keep the read, or
/// its timeout, waiting, nor hold the executor's thread. An answer ready
/// together with a signal may be given, and the read that signal starts
/// then gives a newer one.
fn follow<A, F, R>(asked: A, read: F) -> impl Stream<Item = Mode> + Send
where
    A: Stream<Item = bool> + Unpin + Send,
    F: FnMut() -> R + Send,
    R: Future<Output = Option<Mode>> + Send,
{
    struct Following<A, F, R> {
        asked: A,
        read: F,
        reading: Option<Pin<Box<R>>>,
        old: bool,
    }
    let mut following = Following {
        asked,
        read,
        reading: None,
        old: false,
    };
    following.reading = Some(Box::pin((following.read)()));
    stream::unfold(following, |mut following| async move {
        loop {
            let answer = match &mut following.reading {
                Some(waiting) => match future::select(waiting, following.asked.next()).await {
                    Either::Left((mode, _)) => Ok(mode),
                    Either::Right((heard, _)) => Err(heard),
                },
                None => Err(following.asked.next().await),
            };
            match answer {
                Ok(_) if std::mem::take(&mut following.old) => {
                    following.reading = Some(Box::pin((following.read)()));
                }
                Ok(mode) => {
                    following.reading = None;
                    if let Some(mode) = mode {
                        return Some((mode, following));
                    }
                }
                Err(Some(true)) if following.reading.is_some() => {
                    following.old = true;
                    yielding().await;
                }
                Err(Some(true)) => {
                    following.reading = Some(Box::pin((following.read)()));
                    yielding().await;
                }
                Err(Some(false)) => yielding().await,
                // The connection is gone, and a read in flight with it.
                Err(None) => return None,
            }
        }
    })
}

/// Waits for `ready` while taking what `stream` gives, so a queue the bus
/// fills meanwhile can't hold up the answer `ready` waits for.
async fn draining<S, F>(stream: &mut S, ready: F) -> F::Output
where
    S: Stream + Unpin,
    F: Future,
{
    let mut ready = std::pin::pin!(ready);
    loop {
        match future::select(ready, stream.next()).await {
            Either::Left((output, _)) => return output,
            Either::Right((Some(_), waiting)) => {
                ready = waiting;
                yielding().await;
            }
            Either::Right((None, waiting)) => return waiting.await,
        }
    }
}

/// The setting from the portal: `ReadOne`, or `Read` on portals older than
/// its version 2, which don't know `ReadOne` and wrap the value once more.
/// None where no portal answers.
async fn read(connection: Connection) -> Option<Mode> {
    for method in ["ReadOne", "Read"] {
        let call = connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SETTINGS),
            method,
            &(NAMESPACE, KEY),
        );
        match call.await {
            Ok(reply) => {
                let value: OwnedValue = reply.body().deserialize().ok()?;
                return mode(&value);
            }
            Err(zbus::Error::MethodError(name, ..)) if name == UNKNOWN_METHOD => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Lets the executor run something else once, so signals that keep coming
/// don't hold its thread.
fn yielding() -> impl Future<Output = ()> {
    let mut yielded = false;
    future::poll_fn(move |cx| {
        if std::mem::replace(&mut yielded, true) {
            Poll::Ready(())
        } else {
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    })
}

/// A signal sent to all who listen. One sent to Yapfast alone reaches it
/// whatever its rules ask, and zbus can't tell a well-known sender's name
/// from another's, so it may not come from the portal or the bus.
fn broadcast(message: zbus::Result<Message>) -> Option<Message> {
    message
        .ok()
        .filter(|message| message.header().destination().is_none())
}

/// A `NameOwnerChanged` that gives the portal's name an owner: a portal
/// that started after Yapfast, or one that replaced another. One that only
/// went is not asked, which would start it again.
fn appearance(message: Message) -> Option<()> {
    let body = message.body();
    let (_, _, new): (&str, &str, &str) = body.deserialize().ok()?;
    (!new.is_empty()).then_some(())
}

/// 1 asks for dark and 2 for light; 0, no preference, is dark, as iced's
/// none is.
fn mode(value: &Value<'_>) -> Option<Mode> {
    match value {
        Value::U32(2) => Some(Mode::Light),
        Value::U32(_) => Some(Mode::Dark),
        Value::Value(inner) => mode(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use zbus::block_on;

    use super::*;

    /// Ready on its second poll, as a portal that takes a moment.
    fn slow<T: Copy + Send>(answer: T) -> impl Future<Output = T> + Send {
        let mut asked = false;
        future::poll_fn(move |cx| {
            if std::mem::replace(&mut asked, true) {
                Poll::Ready(answer)
            } else {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        })
    }

    /// The next few polls of the stream give nothing.
    fn quiet(modes: &mut Pin<Box<impl Stream<Item = Mode>>>) -> bool {
        let mut polls = 0;
        block_on(future::poll_fn(|cx| {
            polls += 1;
            match modes.as_mut().poll_next(cx) {
                Poll::Pending if polls <= 3 => {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
                Poll::Pending => Poll::Ready(true),
                Poll::Ready(_) => Poll::Ready(false),
            }
        }))
    }

    /// What the stream gives within a few polls.
    fn soon(modes: &mut Pin<Box<impl Stream<Item = Mode>>>) -> Option<Mode> {
        let mut polls = 0;
        block_on(future::poll_fn(|cx| {
            polls += 1;
            match modes.as_mut().poll_next(cx) {
                Poll::Pending if polls <= 20 => {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
                Poll::Pending => Poll::Ready(None),
                Poll::Ready(mode) => Poll::Ready(mode),
            }
        }))
    }

    /// What the stream gives until it goes quiet.
    fn given(modes: &mut Pin<Box<impl Stream<Item = Mode>>>) -> Vec<Mode> {
        std::iter::from_fn(|| soon(modes)).collect()
    }

    /// Counts the reads begun, and those dropped before they answered.
    #[derive(Clone, Default)]
    struct Reads {
        begun: Arc<AtomicUsize>,
        dropped: Arc<AtomicUsize>,
    }

    impl Reads {
        /// A read that answers on its second poll.
        fn read(&self, answer: Option<Mode>) -> impl Future<Output = Option<Mode>> + Send + use<> {
            struct Unanswered(Arc<AtomicUsize>, bool);
            impl Unanswered {
                fn answered(&mut self) {
                    self.1 = true;
                }
            }
            impl Drop for Unanswered {
                fn drop(&mut self) {
                    if !self.1 {
                        self.0.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            self.begun.fetch_add(1, Ordering::SeqCst);
            let mut unanswered = Unanswered(self.dropped.clone(), false);
            let mut asked = false;
            future::poll_fn(move |cx| {
                if std::mem::replace(&mut asked, true) {
                    unanswered.answered();
                    Poll::Ready(answer)
                } else {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            })
        }

        fn begun(&self) -> usize {
            self.begun.load(Ordering::SeqCst)
        }

        fn dropped(&self) -> usize {
            self.dropped.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn reads_the_portals_colour_scheme() {
        assert_eq!(mode(&Value::U32(1)), Some(Mode::Dark));
        assert_eq!(mode(&Value::U32(2)), Some(Mode::Light));
        assert_eq!(mode(&Value::U32(0)), Some(Mode::Dark), "no preference");
        assert_eq!(
            mode(&Value::Value(Box::new(Value::U32(2)))),
            Some(Mode::Light),
            "as the older Read wraps it"
        );
        assert_eq!(mode(&Value::Str("light".into())), None);
    }

    #[test]
    fn hears_a_portal_taking_its_name_but_not_leaving_it() {
        let owner = |old: &str, new: &str| {
            Message::signal("/org/freedesktop/DBus", BUS, "NameOwnerChanged")
                .unwrap()
                .build(&(PORTAL, old, new))
                .unwrap()
        };
        assert_eq!(appearance(owner("", ":1.42")), Some(()));
        assert_eq!(appearance(owner(":1.42", ":1.43")), Some(()), "replaced");
        assert_eq!(appearance(owner(":1.43", "")), None);
    }

    #[test]
    fn reads_at_the_start_and_each_time_it_is_asked() {
        let mut answers = vec![Some(Mode::Dark), Some(Mode::Light)];
        // Asked once the first read has answered.
        let asked = stream::once(slow(true)).chain(stream::pending());
        let modes = follow(Box::pin(asked), move || {
            future::ready(answers.pop().flatten())
        });
        let mut modes = Box::pin(modes);
        assert_eq!(block_on(modes.next()), Some(Mode::Light));
        assert_eq!(block_on(modes.next()), Some(Mode::Dark));
        assert!(quiet(&mut modes));
    }

    #[test]
    fn what_is_heard_during_a_read_is_read_once_after_it() {
        // Three are heard while the first read waits, as a portal's last
        // changes and the portal replacing it come in one burst, in either
        // order: the first read answers only once all three are taken. A
        // read answers light only if it began after all three, so a dark
        // answer given, or none, means an old read had the last word, and
        // the three share the one read after it.
        let reads = Reads::default();
        let counted = reads.clone();
        let heard = Arc::new(AtomicUsize::new(0));
        let hearing = heard.clone();
        let asked = stream::iter([true, true, true])
            .inspect(move |_| {
                hearing.fetch_add(1, Ordering::SeqCst);
            })
            .chain(stream::pending());
        let modes = follow(Box::pin(asked), move || {
            let heard = heard.clone();
            let after_all = heard.load(Ordering::SeqCst) == 3;
            let read = counted.read(Some(if after_all { Mode::Light } else { Mode::Dark }));
            async move {
                future::poll_fn(|cx| {
                    if heard.load(Ordering::SeqCst) == 3 {
                        Poll::Ready(())
                    } else {
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    }
                })
                .await;
                read.await
            }
        });
        assert_eq!(given(&mut Box::pin(modes)), [Mode::Light]);
        assert_eq!(reads.begun(), 2, "one read for the three");
        assert_eq!(reads.dropped(), 0, "no read is dropped half done");
    }

    #[test]
    fn a_read_that_fails_is_still_followed_by_one_more() {
        // Something is heard while the first read waits, and that read then
        // fails: the read after it answers.
        let reads = Reads::default();
        let counted = reads.clone();
        let mut answers = vec![Some(Mode::Light), None];
        let asked = stream::iter([true]).chain(stream::pending());
        let modes = follow(Box::pin(asked), move || {
            counted.read(answers.pop().unwrap_or(Some(Mode::Light)))
        });
        assert_eq!(soon(&mut Box::pin(modes)), Some(Mode::Light));
        assert_eq!(reads.begun(), 2);
    }

    #[test]
    fn signals_without_end_neither_hold_the_thread_nor_starve_the_read() {
        // Always ready, as a portal that floods its signal, or another peer
        // that floods Yapfast with signals that don't count.
        for counts in [true, false] {
            let polled = Arc::new(AtomicUsize::new(0));
            let count = polled.clone();
            let asked = stream::repeat(counts).take(10_000);
            let modes = follow(asked, move || {
                let count = count.clone();
                future::poll_fn(move |_| {
                    count.fetch_add(1, Ordering::SeqCst);
                    Poll::<Option<Mode>>::Pending
                })
            });
            let mut modes = std::pin::pin!(modes);
            let waker = futures_util::task::noop_waker();
            let mut cx = std::task::Context::from_waker(&waker);
            for _ in 0..5 {
                assert!(modes.as_mut().poll_next(&mut cx).is_pending(), "it yields");
            }
            assert!(
                polled.load(Ordering::SeqCst) >= 5,
                "the read is polled between them"
            );
        }
    }

    #[test]
    fn hears_only_signals_sent_to_all() {
        let signal = |to: Option<&str>| {
            let mut signal = Message::signal(PATH, SETTINGS, "SettingChanged").unwrap();
            if let Some(to) = to {
                signal = signal.destination(to).unwrap();
            }
            signal.build(&(NAMESPACE, KEY, Value::U32(2))).unwrap()
        };
        assert!(broadcast(Ok(signal(None))).is_some());
        assert!(
            broadcast(Ok(signal(Some(":1.7")))).is_none(),
            "sent to Yapfast alone"
        );
    }

    #[test]
    fn an_answer_ready_with_a_signal_is_followed_by_a_newer_one() {
        // The first read's answer and a change are ready at the same poll.
        let reads = Reads::default();
        let counted = reads.clone();
        let mut answers = vec![Some(Mode::Light), Some(Mode::Dark)];
        let asked = stream::once(slow(true)).chain(stream::pending());
        let modes = follow(Box::pin(asked), move || {
            counted.read(answers.pop().unwrap_or(Some(Mode::Light)))
        });
        let given = given(&mut Box::pin(modes));
        assert_eq!(
            given.last(),
            Some(&Mode::Light),
            "the newer read has the last word"
        );
        assert_eq!(reads.begun(), 2);
        assert_eq!(reads.dropped(), 0);
    }

    #[test]
    fn a_portal_that_starts_late_is_read() {
        // None at the start, with no portal; light once one has its name.
        let mut answers = vec![Some(Mode::Light), None];
        let asked = stream::once(slow(true)).chain(stream::pending());
        let modes = follow(Box::pin(asked), move || {
            future::ready(answers.pop().flatten())
        });
        assert_eq!(block_on(Box::pin(modes).next()), Some(Mode::Light));
    }

    #[test]
    fn ends_with_the_connection() {
        // The signals end only with the connection, which a read can't
        // answer on.
        let modes = follow(stream::empty(), || slow(Some(Mode::Light)));
        assert_eq!(block_on(modes.collect::<Vec<_>>()), []);
    }

    #[test]
    fn draining_takes_what_fills_a_queue_meanwhile() {
        let mut queue = stream::iter(0..5);
        assert_eq!(block_on(draining(&mut queue, slow(7))), 7);
        assert_eq!(
            block_on(queue.next()),
            Some(1),
            "one was taken while it waited"
        );
        let mut ended = stream::empty::<()>();
        assert_eq!(
            block_on(draining(&mut ended, slow(7))),
            7,
            "a queue that ended is left"
        );
    }
}
