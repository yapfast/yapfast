# The helper

Plugins run in `yapfast-plugins`, a process of its own. Yapfast starts it the
first time a plugin has something to do, and the process ends with the last
instance, so a Yapfast whose plugins are all idle pays neither its memory nor its
threads. [`crates/yapfast-plugin-host`](../../crates/yapfast-plugin-host) is the
binary; [`crates/yapfast-plugin-api`](../../crates/yapfast-plugin-api) is the
contract it shares with the parent, described in [the ABI](abi.md).

`run` speaks the framed protocol on stdin and stdout,
which is what the parent starts. `fetch` reads a plugin out of its git
repository, for seconds, and exits, taking `gix` with it. `catalog` reads a
marketplace registry the same way, and `verify-entry` checks one of its entries
against the repository it pins, which is what a registry's CI runs
([`marketplace.md`](marketplace.md)). The SDK uses `check-manifest` to validate
a local project before activating it in the worker.

Each active plugin owns a QuickJS runtime, context and heap. The parent
starts the worker with a cleared environment, owns credentials
and authorizes requests. A crash ends the worker and its runtimes together.
No plugin can import native bindings, read the environment or open a socket.
The worker links the engine statically. Authors may use Bun to bundle source,
while installed plugins need only Yapfast and its helper.

## Threads

| Thread | Count | Lifetime |
| --- | --- | --- |
| Pipe reader | 1 | The helper |
| Workers | 2, or 1 on a machine with two cores or fewer | The helper |
| Watchdog | 1, asleep unless there is a deadline | The helper |

The scheduler serializes a plugin's callbacks, even when they move between
workers. Each runtime has a separate interrupt flag, so the watchdog can stop
a script without waiting on the lock held by that script. A worker can run
a different plugin while another worker waits for a host reply.

## The two lanes

Work goes into one of two lanes. The interactive lane is what a person is
waiting for: a hook on an outgoing message, a command they typed, a menu row
they clicked. The background lane is everything else: events, timers. Interactive
work goes first, and one worker never takes background work at all, so a slow
event handler can't delay a send no matter how many events arrive. Whichever
worker frees up takes the person's work first, and the runtime behind them holds
one lock per plugin rather than one for the whole thing, so a call on one plugin
never waits for a call on another. That is what makes the lanes more than a queue
order: two plugins run at once.

The worker queues drawing requests as typed records. It serializes a record
only when the plugin implements the requested handler and the job runs.
The reply reuses the original identifiers. For code blocks, the worker
checks each span against the original text before returning any colours.

A plugin's background lane holds at most 1,024 jobs. A slow plugin on a busy
server would otherwise grow it, and the helper's memory, for as long as the
server talks; past the cap the oldest event, decoration, badge, identity or
colouring is answered as if the plugin had said nothing, which is what the row
showed while it waited, and the helper logs it once. A hook is never dropped to
make room, since one that says a message mustn't go without it has to be asked.

The parent answers some calls immediately. A delayed answer reaches the
plugin in a later batch. Answers that arrive while the plugin is busy can
share one event. The worker mirrors confirmed storage writes. After a posted
or pending mutation it asks the parent for reads until the next complete
storage snapshot, so a failed write cannot leave a guessed value in the cache.

A timer holds its instance in memory. Each named tick releases the matching
one-shot before the callback runs, so the callback can rearm it. Repeating
timers hold the instance until cancelled.

## Deadlines

A hook is on the path the person is waiting on, so each has a deadline. The
watchdog holds each running call's deadline and the idle time of every instance,
sleeps until the earliest of them, and fires the cancellation when a call's
deadline passes. With nothing running and nothing to evict, it sleeps with no
timer at all. Changing the idle time wakes it, so a shorter one is measured from
now rather than from the last look.

| Call | Lane | Deadline |
| --- | --- | --- |
| `message_pre_send`, `message_pre_edit` | Interactive | 25 ms per plugin, 100 ms for the chain |
| `typing_pre_send` | Interactive | 10 ms per plugin, 25 ms for the chain |
| `attachment_pre_upload` | Interactive | 50 ms per plugin, 150 ms for the chain |
| `activity_pre_publish` | Background | 25 ms per plugin, 100 ms for the chain |
| `voice_pre_leave` | Interactive | 250 ms per plugin, 500 ms for the chain; the call closes when it ends |
| `notification_pre_show` | Interactive | 50 ms per plugin, 150 ms for the chain |
| `toast_pre_show` | Interactive | 50 ms per plugin, 150 ms for the chain |
| A batch of events | Background | 250 ms |
| Message decorations, member badges, identities and code colours | Background | 16 ms per callback |
| A command | Interactive | 2 s |
| Activation including compilation | Interactive | 2 s |
| `yf_deactivate` | Interactive | 100 ms |

A hook's chain is run one plugin at a time, and each plugin has its own
deadline as well as the chain having one: the plugin gets the smaller of its own
budget and what is left of the chain's. That is what a hung plugin costs — its
own 25 ms, not the chain's 100 and not an activation's two seconds — and a chain
that has spent its budget stops before the plugins whose turn never came. A
plugin that misses its own deadline is thrown away and left out of the answer,
and the chain goes on with the subject as it was. Events have a quarter
of a second. A command has two seconds. While a host
call it made waits for Yapfast's answer, its clock stops, and the deadline moves
later by that wait, so Yapfast being slow to answer never faults a plugin.

The parent waits up to 250 ms for a drawing, including queueing and cold
startup. It leaves the row plain while waiting and can still use a late reply.
Missing this window alone costs no strike. Once the callback starts, the
worker enforces its own 16 ms deadline. Exceeding that deadline discards
the instance and counts as a fault.

The parent holds a hook's whole-chain deadline too, and starts it when the
person pressed send rather than when the helper had the frame: the helper's
start, the hello and a module's first compile all come out of the same 100 ms,
so a slow start can't hold a message either. A chain whose budget is spent
before the helper sees it is answered unchanged rather than given a fresh one.

The watchdog flags the runtime until the call returns. QuickJS checks
that flag during execution. Native compilation and host work may delay an
interrupt. Input sizes, host waits and the parent's worker timeout provide
additional bounds. Each invocation also has a 30 second interrupt backstop.

A missed deadline cancels the call at whatever point it reached, and the
instance is therefore thrown away rather than reused: it stopped in the middle of
something, so it has no state worth keeping. That is a `deadline` fault, and the
plugin is instantiated fresh on its next trigger. The person sees the message go
out as it was.

## Fail-open hooks

A hook fails open. A plugin that traps, runs late or answers something the ABI
doesn't define leaves the message as it was, and the chain moves on: the next
plugin sees the subject as it was before the failure, not the failed plugin's
half-finished change. That is the default, and it is why a plugin can't stop a
message by accident.

An answer over 64 KiB, or over the question when that was larger, is one the
ABI doesn't define: it is refused before it is read, as a `bad_answer`, rather
than cut, because a cut message would go out shorter than the person wrote it.
A real message is far smaller, so only a plugin gone wrong reaches it.

A plugin that must stop one — one that encrypts what leaves, so sending it
anyway would put plain text on the wire — says so in its manifest:

```json
{ "on_failure": "block" }
```

That needs `messages.intercept`, which the consent dialog shows in its bold tone,
one step below the danger tone a send without the person gets: a manifest that
asks for it without the capability is refused outright, so an update can't
quietly turn a filter into something that stops messages. With it, the plugin's
`block` outcome holds the send back and its reason is shown where the person
typed. The helper ignores a block from a plugin without this grant and
continues with the next filter. If a required filter fails, the message stays
back. A trap, a missed deadline, a chain that ran out before its turn, an
instance that couldn't start or a helper that stopped is shown as "*Name*
couldn't check this message", because going on without it would send what it
guards as the person wrote it.

## Faults and strikes

An instance is discarded when it traps, goes past its page limit, misses a
deadline, fails to instantiate, fails or is late in `yf_activate`, or answers
something that isn't the ABI's shape. Each of those is a fault with a kind and a
sentence for a person to read, such as `ran out of its 16 MiB`.

Discarding is one rule for all of them, because the alternative is an instance
nobody can vouch for: one that trapped may have stopped anywhere in its own
state, and memory that reached its page limit can't be given back. The faulted
plugin is instantiated fresh next time, so its memory and its state are both
new.

A fault is a strike. Three strikes within a minute suspend the plugin for the
session: it stays off, its row says why, and it starts again only when the person
enables it. Three is enough for a plugin that dies on one odd message to recover,
and few enough that a plugin that dies on every message stops costing anything
within seconds.

A faulted plugin isn't stuck in that state: it is instantiated again on its next
trigger, and comes back unless it faults again inside the window.

## Eviction and the memory budget

Both numbers come from the person: Settings → Plugins sends them in a `limits`
frame right after the helper's `Ready`, and again whenever one of them changes,
and the helper snaps each to the steps that page offers. They default to 2 GiB
(admission counts each instance at its cap, 16 MiB by default, so that admits a
catalog's worth turned on together) and five minutes, and are kept in `plugins/budget.json`, so what one run chose
is what the next run starts with.

An instance is evicted in three cases:

- after the idle timeout with no calls — five minutes unless the person chose
  another step in Advanced;
- at once when the window closes to the tray, as the rest of Yapfast gives memory
  back there;
- under the memory budget, least recently used first.

A plugin holding a timer or a request in flight isn't idle and isn't evicted
under it, and neither is one whose manifest puts it in a hook chain (any of the
capabilities `message_pre_send`, `typing_pre_send`, `attachment_pre_upload`,
`link_open` or `switcher_rank` run for): a hook has tens of milliseconds, which
a fresh instance, its `yf_activate` and its first reads would spend, so its
instance is kept for as long as it is enabled and only the memory budget, the
window closing to the tray, or turning it off takes it away; one that is busy, waiting on an answer or holding a timer is never the
instance a lowered budget gives up either. Shortening the idle timeout takes
effect at once and wakes the watchdog, so it re-measures against the new one.
Eviction is not a fault, so it costs no strike: the plugin goes back to
`enabled` and is instantiated again on its next trigger.

The budget is admission control rather than polling. Before an instance is
activated the helper adds up the page limits of the live instances, and over the
budget in force it evicts the least recently used idle instance or refuses with a
notice that names that budget. Summing limits is deliberately pessimistic and
costs nothing at run time; adding up what instances actually touch would need a
reading every time, for a number nobody acts on. It counts the page limits of
live instances only. The Plugins page shows the helper's actual total
while it is open.

Each unit of `memory_pages` sets 64 KiB of QuickJS allocator budget.
The default is 16 MiB. The native stack limit for JavaScript is 256 KiB.
The background worker samples QuickJS heap usage between jobs, after
sending replies, at most once per second per plugin. It reserves the slot
during the heap walk so the next callback's deadline starts after sampling.
The watchdog never walks a heap to report usage.
Native IPC buffers, shared code and scheduler overhead are outside that count.
Eviction drops the runtime, including globals and compiled functions.

## The OS sandbox

QuickJS receives no file, module loader, process or networking API. The OS
also confines the worker in case of an engine fault. `run` applies restrictions
before starting any threads so that its children inherit them. The worker
needs read access to the store, development sources and system libraries.

On Linux (the helper confines itself):

- **Landlock** leaves the helper `--store` and the system's library folders
  (`/usr`, `/lib`, `/lib64`, `/nix/store`) to read, along with `/dev/null`
  and `/dev/urandom`. Nothing may be executed. From
  Landlock ABI 4 it refuses TCP bind and connect, and from ABI 6 signals and
  abstract Unix sockets outside the sandbox. The parent passes
  `--store <data>/plugins/store`. If that directory disappears before startup,
  the helper applies Landlock without granting access to the missing path.
  Starting the helper without the `--store` option skips Landlock.
- **seccomp** answers `EPERM` to `socket`, `ptrace`, `process_vm_readv`,
  `process_vm_writev`, `execve`, `execveat` and the io_uring calls, and kills
  the process on a syscall from a foreign architecture (`int 0x80`, x32).

On macOS (the helper confines itself):

- **Seatbelt** (`sandbox_init`) refuses everything but reading `--store`,
  `--dev` and local time: no other file opens, no folder is writable, and there
  is no Mach service, new process or signal to another one. Sockets can be
  created, but connect, bind, listen and send are refused. Another process's
  arguments, environment and details are denied. Names and sizes of other files
  stay visible, as under Landlock. A store path that can't be resolved is left
  out of the profile. macOS sets no memory ceiling on the helper; QuickJS's own
  limit applies. Apple marks the call deprecated, and nothing else lets a
  helper have less access than its app. If macOS refuses it, the report says
  so.

On Windows the strong walls are the parent's, since no call confines the
calling process. `yapfast-plugins`' `spawn` starts the helper created
suspended, puts it in its walls, then resumes it:

- An **AppContainer** token (profile `Yapfast.PluginHelper`, one per Windows
  user). The token reaches only objects whose ACL names its SID or ALL
  APPLICATION PACKAGES: the parent grants the helper's own folder (read,
  execute) and the store (read) to ALL APPLICATION PACKAGES, and the
  container's own cache, `plugins/cache/appcontainer` (read, write, delete;
  also labelled Low so the Low-integrity token may write it), to the helper's
  package alone. An ACE for one specific package SID makes a file unreadable
  to a plain Low token (seen on Windows 10 22H2), so nothing a helper outside
  the container reads carries one. The store and the scratch folder get
  Yapfast's own protected DACL (the person, SYSTEM, Administrators, and the
  grant), so ACEs the folders above hold (another app's package SID) don't
  reach them. The label is Yapfast's to put on, at Medium, before the helper
  starts: a Low process can't label anything, and labelling an existing folder
  takes `WRITE_OWNER`, which a folder under `C:\` doesn't give a person who
  isn't elevated (Authenticated Users have Modify there). So a missing cache
  is made with the label in its security descriptor (no `WRITE_OWNER` needed
  for a label no higher than the maker's), one labelled already is left
  alone, and one that can't be labelled in place is moved aside, made again
  with the label and the old one deleted (it holds only scratch files). The user's profile, Yapfast's token file and the rest of its data
  are unreadable. No network capability is given, so every socket is refused,
  loopback included.
- A **job object** with `KILL_ON_JOB_CLOSE` (Yapfast's handle is the helper's
  lease; a Yapfast that crashes takes its helper with it), one active process,
  `DIE_ON_UNHANDLED_EXCEPTION` (no error dialog holding a dead helper open),
  the eight classic UI restrictions (Windows 10 refuses the newer IME and
  injection bits, error 87), and `JOB_MEMORY`: a commit limit of the plugin budget
  plus 256 MiB for the helper's own code and runtime, moved when the budget
  setting changes. Past it an allocation fails and the helper aborts, which the
  parent treats as any crash (back off, restart, three in a minute and plugins
  go off).
- The helper then does to itself what a process can: **Low integrity** when the
  token isn't an AppContainer's already, every **privilege removed** but bypass
  traverse checking (`SeChangeNotifyPrivilege`, which Chromium keeps too:
  without it every folder of a path is checked for the traverse right and the
  store can't be reached, error 5 even for the file's own security), and the
  **mitigation policies** no child process, no extension points, system and
  Microsoft-signed images only, no win32k system calls and no dynamic
  executable code. QuickJS interprets its own bytecode.
- When the AppContainer can't be made (an older Windows, a folder whose ACL the
  person can't change), the helper is started the ordinary way and still put
  in the job after the fact; its first milliseconds run its own code, before
  any frame and so before any guest.
- The helper loads no window code at start. `shell32`, `ole32`, `crypt32` and
  `userenv` are delay-loaded (`crates/yapfast-plugin-host/build.rs`), as
  Chromium does in its sandboxed processes. Loaded at start, shell32 brings
  user32, whose start-up needs a window station and desktop; in the
  AppContainer and the job that fails and the helper dies with 0xC0000142.
- Before the real start, a start-up self-test runs the helper's `selftest` in
  each way of starting it, strongest first, and keeps the first that still
  reads the plugin store: in the AppContainer; without it at Low integrity
  with privileges removed; without it keeping its token; the job alone. The
  Sandbox check says which one ran (`started:`), the four walls as yes or no
  (`in short:`), what became of the cache's label (`cache:`), and why each
  stronger start was passed over: the AppContainer not made (and why), the
  helper ending before it reported (its exit code, named), or the store
  unreadable (what the helper said).

What is on travels in `Ready` as `sandbox: { applied, missing }`. On Windows the
helper reads the job and the token back from the kernel for it, so the report
is what is really on, not what the parent meant. Each missing part is a warning
in the log, and once such a helper has started, the Plugins page's Advanced tab
says the OS sandbox is unavailable. `yapfast-plugins sandbox-check STORE CACHE
OUTSIDE` applies the helper's own part of the sandbox and prints what the
process can still reach; the tests run it, on Windows through the parent's
launch too (`yapfast-plugins`' `tests/sandbox_windows.rs`, with
`YAPFAST_PLUGINS` naming the built helper; the cases with the data folder
directly under `C:\` are `--ignored`). On Windows `yapfast-plugins
sandbox-diag STORE CACHE` changes nothing and prints the token, the folders'
security, whether this token could label the cache, and whether the store
reads with each token step tried on a copy; `tests/sandbox_check_text.rs`
(`--ignored`, `YAPFAST_TEST_DATA_DIR`) prints the Sandbox check text for a
real start without the app.

## Loading a bundle

Git and local installs check the bundle's size and source encoding. The
worker reports syntax errors at activation. Neither installer invokes QuickJS.

After checking the pinned digest, `verify-entry` pipes those same bytes to a
separate `check-script` process with an empty environment. It has ten seconds
to compile the bundle under its declared memory limit and never executes it.
On Linux it requires Landlock and seccomp, on macOS Seatbelt, and it has no
plugin directories. On
Windows it requires Low integrity or an AppContainer and the privilege
restrictions. The standalone checker lacks the app launcher's job and
AppContainer setup. If confinement fails, the catalog check fails.

On the first activation the parent sends the script path, SHA-256, memory
limit, hook membership and any handoff state in one request. The worker keeps
the package details across eviction. Each time it creates a runtime, it
checks the bytes against the digest, compiles once and runs the result with
the frozen SDK object under the activation deadline. There is no on-disk
code cache. Windows uses a private scratch directory for sandbox setup.
Opening the store removes obsolete Wasmtime cache entries and the API 1
marketplace index. It keeps plugin packages, settings and storage.

## When it crashes, or isn't there

A helper that exits on its own is a crash; one that exits because nothing is left
to run is doing its job. Crashes are counted inside a minute, and the wait before
the next start grows with each one: 1 second, then 5, then 30. Three crashes
inside that minute stop the retries, so the third wait is never reached in
practice: the helper stays off, the Plugins page says how many times it stopped,
and the rest of Yapfast carries on without plugins. The growing wait is there so
a helper that dies on every input can't spin the disk and the CPU with respawns.

The helper is looked for beside the running Yapfast, which is where a package
puts it, and keeps it the same version as the window it talks to.
`YAPFAST_PLUGINS` names a file outright, which is how a build of the helper in a
target directory is tried without installing it. If neither is there, the
Plugins page says that the helper isn't installed and that plugins can't run;
everything else in Yapfast works, and installing a plugin is still possible
because `fetch` is the same binary's other subcommand.

If the helper fails to start or exits before it answers the handshake, the
composer still gets a result for each waiting send. A required filter keeps
the message back. Otherwise the message goes out as written. The same rules
apply to sends waiting for a plugin update. A replacement helper reads its
plugins from the store.

## Installing one plugin, and the JSON it prints

`yapfast-plugins fetch <URL>` runs for seconds in a process of its own, so the
git machinery leaves with it. It fetches one commit of the repository, shallowly
and without a checkout, into a temporary bare repository that is deleted before
it exits; it then reads `yapfast-plugin.json` at the folder the URL names, the
module that manifest names, and its icon, straight from the tree objects. Every
one of those is measured from its git object header before its bytes are
decoded, so a file over its cap is refused without ever being held whole.

What it found comes back as **one JSON object on stdout**, tagged by `kind`:

```json
{"kind":"plugin","source":"https://codeberg.org/ada/word-filter","path":"",
 "reference":"main","rev":"051b765b…","manifest":"{…}",
 "script":"/tmp/.yapfast-plugin-1-0/plugin.js","icon":null}
{"kind":"index","source":"https://codeberg.org/ada/plugins","paths":["plugins/word-filter"]}
{"kind":"error","error":"That repository has no yapfast-plugin.json at its root."}
```

An error is an object like any other and comes with a non-zero exit status. The
module and the icon are written to a temporary directory whose path the object
carries; the parent copies them into the store and deletes the directory, so a
fetch that prints nothing successful leaves nothing behind, and one that does
leaves exactly the files it named. That directory is left in place only once the
object naming it has been written, because a report the parent never read would
leave files nothing would remove.

The caps are a 64 MiB repository, 120 seconds, an 8 MiB module and a 64 KiB
icon, all from [`limits`](../../crates/yapfast-plugin-api/src/limits.rs). A
symbolic link, a submodule, a path that climbs out of the plugin's folder and a
blob that is a Git LFS pointer are refused by name: LFS keeps the bytes on
another server, so the message says to check the file in instead.

## Updating a plugin another one needs

An update, a roll back and a development reload all happen with the helper
running, and none of them leaves a plugin that depends on the one being replaced
running against nothing. `Bridge::refresh` works out the dependents from the
registry that is running now, reads the store again, and sends one `Swap`:

1. every dependent is stopped, outermost first;
2. the plugin's own `yf_deactivate` says what it hands on, and its module is
   forgotten;
3. the new module is loaded and activated with that hand-off, so a plugin's
   state crosses the version change as it crosses an eviction;
4. the dependents are started again, innermost first.

Each step is a request whose answer moves the sequence on, so the helper has
confirmed a dependent is gone before the swap begins and confirmed the swap is
done before a dependent comes back. Until the sequence ends, the parent holds
the work addressed to those plugins — events, hooks, commands — rather than
sending it to instances that are mid-swap, and a `plugin.call` into or out of a
plugin in the sequence waits for it: a dependent that calls its dependency
during an update is answered by it afterwards, never with "not installed".

A plugin whose module is gone from the store, as after an uninstall, is the one
case with nothing to swap in: the plugins that needed it are turned off first,
and the helper stops and starts again from what the store holds.

Stopping the helper never holds the window. Turning the last plugin off or
removing one asks the helper to stop and leaves the waiting to the application's
runtime: up to three seconds for its plugins to save, then the store's flush. A
helper the next plugin needs starts only after that, so two never run at once,
and only the application's exit waits for it on its own thread.

A picked local file is installed disabled, even when it replaces an enabled
version. Its data and settings stay in place. A reviewed repository update
preserves the switch. Updating a suspended API 1 package to API 2 restores its
startup triggers, gateway subscriptions and declared network hosts immediately.

## Development reload

A plugin can be loaded from a folder on this computer instead of a repository:
`Request::LoadFolder` reads the folder's `yapfast-plugin.json` and the module it
names into the store, turns the plugin on, and remembers the folder. The folder
is what the lock file records as its `source`, so a folder plugin and a
repository plugin can't take each other's place. Its storage and settings live
under `data/<id>/` and survive every reload.

A save in that folder reloads it, through the swap above, so its state crosses
too. There is **no watcher crate and no thread for it**: the session looks at the
folder's manifest and module once a second — two `stat` calls — on the clock it
already runs timers and coalescing windows on, and only while a folder plugin is
loaded. A crate like `notify` would be a thread and an inotify watch per editor,
which is more than one person's development loop needs; a second is also the
debounce, since a manifest caught half-written is read again a moment later
rather than unloading a plugin that runs.

The helper still takes `--dev DIR`, which resolves a relative module path inside
that folder rather than in the directory Yapfast was started in; the swap above
doesn't need it, since the store's own paths are what an activation carries.
