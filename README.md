## نسخة غير رسمية من Yapfast

هذه نسخة متفرعة من [yapfast/yapfast](https://github.com/yapfast/yapfast) تضيف دعم العربية والنصوص ثنائية الاتجاه، وهو الفرق الوحيد عن الأصلية. التعديل نفسه مقترح على المطوّر في [طلب السحب #607](https://github.com/yapfast/yapfast/pull/607)، وما زال مفتوحًا.

ليست هذه إصدارًا رسميًا من Discord ولا من مطوّر Yapfast، والمشروع الأصلي له. إصدارات ويندوز هنا برقم الإصدار الرسمي مع لاحقة `-ar`، وتُبنى من فرع `feat/arabic-bidi-support`.

Unofficial fork of Yapfast. The only change is Arabic and bidirectional text support, proposed upstream in [yapfast/yapfast#607](https://github.com/yapfast/yapfast/pull/607). Not an official Discord or Yapfast release.

---

<p align="center">
  <img src="assets/icons/app/icon.svg" width="96" height="96" alt="">
</p>

<h1 align="center">Yapfast</h1>

<p align="center">
  <a href="https://github.com/yapfast/yapfast/releases/latest"><img src="https://img.shields.io/github/v/release/yapfast/yapfast?label=beta&color=f0b232" alt="The latest release, a beta"></a>
  <a href="#get-started"><img src="https://img.shields.io/badge/Windows%20%7C%20Linux%20%7C%20macOS-0078D4" alt="Windows, Linux and macOS"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/yapfast/yapfast?color=blue" alt="License: GPL 3.0"></a>
  <a href="https://yapfast.com/discord-invite"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Yapfast Discord server"></a>
  <a href="https://github.com/sponsors/yapfast"><img src="https://img.shields.io/badge/Sponsor-db61a2?logo=githubsponsors&logoColor=white" alt="Sponsor Yapfast on GitHub"></a>
</p>

<p align="center">
  <b>A Discord client without the web browser.</b><br>
  About 30 MB of RAM idle, where Discord's app takes 720 MB (<a href="#measured-against-discord">measured as Vesktop</a>).
</p>

<p align="center">
  Native app written in Rust · Voice, video and screen sharing
</p>

<p align="center">
  <a href="#windows-10-and-11"><b>Download for Windows</b></a>
  &nbsp;·&nbsp;
  <a href="#linux"><b>Download for Linux</b></a>
  &nbsp;·&nbsp;
  <a href="#macos"><b>Download for macOS</b></a>
  &nbsp;·&nbsp;
  <a href="https://yapfast.com">yapfast.com</a>
</p>

<p align="center">
  <img src="assets/images/yapfast.png" alt="Yapfast showing a group DM, with the server list on the left, the conversation in the middle and its members on the right"><br>
  <sub>A test account on a fake Discord server. Nobody in there said any of this, or endorses Yapfast (sadly).</sub>
</p>

## Why?

Discord's desktop app is a whole ass Chromium running Discord's website, and it
sits at about 720 MB of RAM doing nothing (insane, I know right?!?). That
annoyed me enough to write my own in Rust.

Yapfast does the same job (doing nothing) in about 30 MB. There's no browser
engine anywhere in it or near it: it talks to Discord's API itself and draws its
own window with [iced](https://iced.rs), like a game would. Your
servers, DMs, friends, voice and GIFs are all there, and if you know Discord,
you already know where everything is.

It opens fast af, too. I timed both, from clicking the icon to reading my
messages: Discord took 8 seconds on my Windows PC, Yapfast took 0.22 seconds,
because it shows the messages it saved last time and catches up while you read.

## Measured against Discord

<table>
  <tr><th></th><th>Vesktop memory</th><th>Yapfast memory</th><th>Vesktop CPU</th><th>Yapfast CPU</th></tr>
  <tr><td>Idle</td><td>724 MB</td><td>30 MB (−96%)</td><td>0.11%</td><td>0.015% (−86%)</td></tr>
  <tr><td>Image-heavy channel</td><td>706 MB</td><td>41 MB (−94%)</td><td>0.17%</td><td>0.008% (−95%)</td></tr>
  <tr><td>In a call</td><td>888 MB</td><td>44 MB (−95%)</td><td>0.46%</td><td>0.33% (−28%)</td></tr>
  <tr><td>Sharing your screen¹</td><td>1,013 MB</td><td>113 MB (−89%)</td><td>2.15%</td><td>1.1% (−48%)</td></tr>
  <tr><th></th><th colspan="2">Discord</th><th colspan="2">Yapfast</th></tr>
  <tr><td>Opening the app²</td><td colspan="2" align="center">8 s</td><td colspan="2" align="center">0.22 s (36× faster)</td></tr>
</table>

<details>
<summary><b>About these numbers</b></summary>

<br>

Vesktop is basically Discord's own app: the same Discord web app, in the same
Electron, with Vencord on top. So its numbers stand in for Discord's. CPU counts
the whole processor as 100%.

¹ Sharing a 1920×1080 monitor at 30 frames a second, while in the call.
Yapfast encodes on the graphics card when it has an encoder, here an NVIDIA
RTX 3090 sending H264. Encoding on the processor with x264 instead, it takes
2.5%, a little more than Vesktop.

² From clicking the icon to reading your messages, against Discord's own app
rather than Vesktop, timed on my Windows PC. Yapfast shows the messages it saved
last time and catches up while you read.

Memory and CPU measured on 25 October 2026, and screen sharing on 27 October,
all on the same PC. The machine, what "memory" counts and how each scenario ran
are in [the measurements](docs/measurements/README.md). Your numbers will depend
on how many servers and DMs you have.

</details>

## Features

### Favorites

Discord's saved Favorites appear behind the star in the server rail, with their
categories and order. Right-click a channel, DM or group DM to add or remove it;
the change syncs to the same Discord account list. See [Favorites](docs/discord/favorites.md).

### The GIF picker

My favorite part :p Your favorites live on disk as 40 KB clips, so they're
there the moment it opens, and you're done sitting there cringing while the
GOATed GIF loads.

<img src="assets/images/features/gif-picker.webp" alt="The GIF picker opening on its favorites over #general, and one of them sent to the channel.">

### Voice, cameras and Go Live

Voice channels and DM calls, with mute, deafen, a volume for each person,
noise suppression, echo removal, and a voice gate you can tune, or
push-to-talk on any key or combination, held in any app. Keybinds mute,
deafen or push to mute from any app too ([keybinds](docs/keybinds.md)). Go
Live, watch other people's streams, as many at once as you like, turn on
your camera and play the soundboard. The call stays up while you read other
channels, busy voice channels say how long their call has gone on, and
pointing at a Discord voice channel shows who is in it, who is live and
whose camera is on.

The noise suppression could be better, though. Know an open source one that
does a better job? PLEASE tell me.

<img src="assets/images/features/voice.webp" alt="A voice channel of seven people, two with their cameras on. One person's stream opens large, then the grid comes back.">

### Forums and polls

Browse a forum's posts as cards, with their tags, first message, top reaction
and thumbnail, search them, post in them, and read one beside the forum. Vote
in polls, watch the votes come in, make your own and end them early.

<img src="assets/images/features/forum.webp" alt="A help forum's posts as cards; one opens beside the list with its replies, then closes.">

<p align="center">
  <img src="assets/images/features/poll.webp" width="640" alt="A movie night poll: an answer is picked and voted for, and the results fill in.">
</p>

### Themes

Twenty-one of them, Catppuccin, Solarized and Tokyo Night among them, and
Bonfire, which is Discord's own colors. **Settings → Themes** installs more
from the [themes catalog](https://github.com/yapfast/themes) or a GitHub link,
or make your own in the theme creator and watch the window change as you type
each color.

<img src="assets/images/features/themes.webp" alt="The same channel in ten of the built-in themes, one after another.">

### Games on your profile

On Linux, Windows and macOS, Yapfast detects running games and shows the Rich
Presence that games and other apps send, with details, elapsed time, images
and buttons. Game detection includes Steam and Wine.

**Settings → Game activity** turns sharing on and off as Discord's own setting
does, names games Yapfast doesn't know, and lists programs it never shows as a
game. See
[game detection](docs/discord/people.md#game-detection) and
[Rich Presence](docs/discord/people.md#rich-presence).

What your linked Spotify account plays shows as "Listening to Spotify" with only
Yapfast open, from any player, as Discord's own "Display Spotify as your status"
setting says. See [Spotify](docs/discord/people.md#listening-to-spotify).

**Settings → Connected Apps** lists the accounts linked to yours, links more
through your browser, shows them on your profile or as your status, and lists
the apps you authorized, to see what each may do or deauthorize it. See
[Connected Apps](docs/discord/people.md#connected-apps).

<p align="center">
  <img src="assets/images/features/playing.webp" width="260" alt="A profile card saying Playing Deadlock, with the game's icon.">
</p>

### Running a server

Server Settings with roles, emoji, stickers, bans, the audit log and the rest of
the pages your roles let you use, and channel settings with their permissions.
Make and edit channels and categories, invite people, hand out roles, change
nicknames, time out, kick and ban. In voice, server mute, deafen and move people
to another channel, from their menu or by dragging them there. Edit your server
profile, and leave. Join a server by invite, from the + under your servers or a
link in chat: the invite opens in Discord in your browser for now, and Yapfast
takes over once you're in, with the server's onboarding and rules. Open a scheduled event from its link to mark yourself
interested. Folders show up as they do in Discord: drag a server onto another
to make one, and rename, recolour or delete a folder from Folder settings in
its menu.

<p align="center">
  <img src="assets/images/features/server-settings.webp" width="640" alt="Server Settings on a role's Display page: its name, a gold color picked, and its icon.">
</p>

### Everything else

- **Servers, channels, DMs and group DMs**, all live, with member lists. Pin,
  mute or close a DM from its menu, leave a group DM, and accept or ignore
  message requests.
- **Messages** you can send, reply to, edit, react to, pin, forward, mark
  unread, copy a link to and attach files to, with Markdown, embeds, custom
  emoji, stickers and spoilers. Voice messages play, with their speed and
  volume. Bots' buttons, dropdown menus and forms work too, radio buttons,
  checkboxes and file uploads included, and so do apps' slash commands: type
  `/`, pick one and fill in its options, files and autocomplete included; an
  app's answer says who used which command. Apps' message and user commands
  are under Apps in a message's or a person's menu. Discord's own links to servers, channels, messages and profiles open in
  Yapfast, including one handed to it by the desktop.
- **Threads**: start one from a message, browse a channel's threads, join or
  leave one, and read it beside its channel.
- **Search** a whole server with Discord's filters, and browse a channel's pins.
- **Profiles** as Discord draws them: badges, server tags, avatar decorations,
  nameplates, name styles, profile effects and frames, what others are doing
  with their Rich Presence buttons, and the full profile's Board, Wishlist and
  recent activity. Edit Profile changes your own theme, name style and server
  tag.
- **Friends**: requests, adding by username, nicknames, notes, profile cards,
  your status and custom status (custom emoji included). Block and ignore
  people from their menu, block and unblock them from their profile, hide what
  blocked people write, and unblock them from a list in Settings. Active Now
  sits beside the friends list.
- **Several accounts**: link as many as you like, and switch between them from your
  account card or manage them in a dialog, as Discord's own apps do.
- **Notifications** that follow your Discord settings, muting for channels,
  categories and servers, and unread markers. The inbox lists unread channels
  and your recent mentions, filtered by ping, jumping to their messages.
- **Soft sounds** for joining, leaving, muting and messages, in six sets.

### Not there yet

- Activities.
- Captchas, sort of. If Discord asks for one while you link or join a server,
  Yapfast opens it in your browser, but I haven't hit one against real
  Discord yet, so who knows..

Use Discord in a browser for these until then; it has all of it, and you have a
browser open anyway. [The Discord plan](docs/discord/README.md) has the rest, in the
order I'm working on it.

It's a beta, and it's what I use for Discord every day, so it had better
be usable. Still, there are rough edges; when you hit one,
[open an issue](https://github.com/yapfast/yapfast/issues) and I'll fix it, or
come hang out on the [Yapfast Discord server](https://yapfast.com/discord-invite)
and tell me there.

### Not for you?

- [Vesktop](https://vesktop.dev) if you want Vencord's plugin set as it is.
  Yapfast's plugins are its own: JavaScript bundles installed from a git URL,
  each with a permission list you agree to at install. See
  [plugins](docs/plugins/README.md).
- [Ripcord](https://cancel.fm/ripcord/) if you want something even plainer.
  It's native too, but closed source, and it does Slack on the side.

## Will Discord ban me?

> [!WARNING]
> Probably not, but I can't promise it. Third-party clients, Yapfast included,
> are against Discord's Terms of Service. In practice Discord rarely bans anyone
> for using one; the accounts that get banned are almost always spamming or
> running automation. Yapfast only does what you click, and keeps to the same
> limits Discord's own app does.
>
> If losing your account would be a disaster, don't use any third-party client,
> this one or another. And don't post screenshots of it in a server whose
> moderators might ban you for it. Yapfast tells you all this again before it
> shows the sign-in code.

## Where your messages go

Straight from your PC to Discord, or to your Matrix server. I don't run a
Yapfast server, so nothing in between could keep a copy (I'd have to pay for
servers just to snoop on your DMs, and no thanks :D).

- You link your account by scanning a QR code with Discord's phone app, so
  Yapfast never sees your password.
- The login token stays in your system's credential store, and only ever goes
  to Discord. Unlinking deletes it, and signs out the session the QR code
  made. You can also paste a token. QR sign-in is safer because reusing a
  token can sign you out of the original app. Unlinking a pasted login
  only forgets it locally.
- It sends no analytics or crash reports. It looks for updates only if you
  turn on **Check for updates** in **Settings → About**, with one request to
  GitHub that says nothing about you.
- Pictures and GIFs load from wherever they're hosted, such as Discord or
  Tenor.

Don't want to take my word for it? Fair, the code's all right here.

## Get started

### Windows 10 and 11

1. Download `Yapfast-…-windows-x64-setup.exe` from the
   [latest release](https://github.com/yapfast/yapfast/releases/latest).
2. Run it. It installs just for you, with no administrator prompt. The
   installer isn't signed yet, so SmartScreen may get nervous: choose **More
   info**, then **Run anyway**.
3. Yapfast shows a QR code. On your phone, open Discord, go to **Settings →
   Scan QR Code**, and point the camera at it.

Rather skip the installer? The release has a portable ZIP too: extract it and
double-click `yapfast.exe`. On an ARM64 PC, such as a Snapdragon laptop, the
portable ZIP for ARM64 is in the nightly builds for now; releases are x64 only.

Yapfast starts with Windows and waits in the tray, so messages and calls still
reach you. Untick that in the installer, or turn it off later in **Settings →
Advanced**.

### Linux

It runs great on both X11 and Wayland, screen sharing too (Hyprland here).
Every release has two packages, on the
[latest release](https://github.com/yapfast/yapfast/releases/latest):

- **AppImage**, `Yapfast-…-x86_64.AppImage`, for any distro with glibc 2.39
  or newer, like Ubuntu 24.04, Fedora 40 or Debian 13. Make it executable
  (`chmod +x`, or "Allow executing" in its properties) and run it. It adds
  itself to your app menu, and uses your own graphics driver, Mesa or NVIDIA.
  The aarch64 AppImage, for ARM64, is in the nightly builds for now.
- **Arch package**, `yapfast-…-x86_64.pkg.tar.zst`. Install it with
  `sudo pacman -U` and the file or its link. Rather build it yourself? The
  [PKGBUILD](packaging/arch/PKGBUILD) builds the release's tag from source.

Then link your account with the QR code, as on Windows.

On Arch Linux, you can also install a community-maintained package from the AUR:

| Package | Install | Maintainer |
| --- | --- | --- |
| [yapfast](https://aur.archlinux.org/packages/yapfast) (builds from source) | `yay -S yapfast` | `lapsus` |
| [yapfast-bin](https://aur.archlinux.org/packages/yapfast-bin) (stable binary) | `yay -S yapfast-bin` | `land_lmao` |
| [yapfast-nightly-bin](https://aur.archlinux.org/packages/yapfast-nightly-bin) (nightly binary) | `yay -S yapfast-nightly-bin` | `land_lmao` |

The [WinGet submission](https://github.com/microsoft/winget-pkgs/pull/489033)
is under review. Follow the [package distribution issue](https://github.com/yapfast/yapfast/issues/427)
for WinGet and Flathub availability.

<details>
<summary><b>With Nix</b></summary>

<br>

It's one command (pretty sure, anyway :D), and you get the same Discord-only
app the releases ship, in your launcher:

```sh
nix profile add github:yapfast/yapfast#yapfast
```

It compiles from source, so give it a few minutes. An older glibc and no Nix?
Then [build it yourself](#build-it-yourself).

</details>

### Updates

Turn on **Check for updates** in **Settings → About**, and Yapfast tells you
when a new release is out. The Windows installer's copy, the AppImage and
a macOS app bundle in a writable folder can update themselves with
**Update and restart**. They install only releases verified with Yapfast's
key. Update the Windows portable ZIP and the Arch package the way you
installed them.

### macOS

macOS support is new and has had less testing than Windows and Linux. It
needs macOS 15 Sequoia or later, on an Intel or Apple Silicon Mac.

If your chosen release includes macOS packages, download `macos-arm64` for Apple Silicon (M-series) or
`macos-x86_64` for Intel. Extract the ZIP, move `Yapfast.app` to
Applications and open it. [GitHub Releases](https://github.com/yapfast/yapfast/releases)

The app uses ad-hoc signing. If Gatekeeper blocks the first launch, verify
the download against the release's signed checksums. If you trust the
download, you can use **Open Anyway** in **System Settings → Privacy &
Security**. [Apple's instructions](https://support.apple.com/guide/mac-help/mh40617/mac)

Allow Microphone and Camera access for calls, Screen & System Audio
Recording for Go Live, and Input Monitoring for global keybinds. The
packaged app asks for notification permission when it has an alert to show.

Yapfast isn't signed with an Apple developer certificate, so after an update
macOS can ask for your Keychain password and these permissions again. If Go
Live or global keybinds stop working, remove Yapfast from their lists in
**Privacy & Security** and add it again.

See [the macOS build and test guide](docs/building.md#macos),
[keybinds](docs/keybinds.md) and [the tray and links](docs/tray.md).

<details>
<summary><b>Nightly builds</b></summary>

<br>

Want what's on `main` right now, without waiting for a release or building it
yourself? Every now and then I put out a nightly build of the Discord-only app.
They're on the [releases page](https://github.com/yapfast/yapfast/releases),
marked **Pre-release**, newest first, each with a list of what changed:

- **Windows:** the installer, or the portable ZIP for x64 or ARM64. Extract
  the ZIP and double-click `yapfast.exe`.
- **Linux:** the AppImage for x86_64 or aarch64. `chmod +x` it and run it.
- **macOS:** the Apple Silicon or Intel ZIP. Extract it and open `Yapfast.app`.
- **Arch Linux:** the `.pkg.tar.zst`. Install it with `sudo pacman -U` and the
  file or its link.

They're untested between releases, so expect the odd rough edge.

</details>

## Other questions

<details>
<summary><b>What about Matrix?</b></summary>

<br>

Yapfast started as a [Matrix](https://matrix.org) client, and Matrix still
works: encrypted rooms, Spaces as servers, and voice channels over MatrixRTC, in
the same window as Discord. The release is Discord-only for now, so
[build it yourself](#build-it-yourself) to get both.

After that I'd like Telegram, Signal, WhatsApp, Instagram and Messenger in there
too. No clue when, but hopefully at some point :p

</details>

<details>
<summary><b>Why not Tauri?</b></summary>

<br>

Tauri apps run a website too; they just borrow your system's web view instead
of shipping their own Chromium. The browser is the exact thing I wanted gone, so
hell no.

</details>

<details>
<summary><b>Why draw on the processor?</b></summary>

<br>

It already keeps a 180 Hz monitor fed, and it takes less memory. There's a GPU
renderer too, behind **Render with the GPU** in Settings, if you'd rather use
that.

</details>

<details>
<summary><b>Can I use my Vencord plugins?</b></summary>

<br>

Nope. They need a JavaScript runtime, and Yapfast's insides look nothing like
what they expect. Yapfast's own plugins are JavaScript bundles installed from a
git URL, with a small JSON API and a permission list shown at install; see
[plugins](docs/plugins/README.md). An open source Vencord plugin could be ported
to one.

</details>

<details>
<summary><b>How is it different from Serein?</b></summary>

<br>

Serein draws with wgpu, which costs more memory before you've opened a single
channel. Yapfast draws with iced, on the processor by default (WAY lighter) or
the GPU if you ask. It also does Matrix (from source, for now), DeepFilterNet
noise suppression on top of RNNoise, voice gates, and the cached GIF picker.
It's still missing a few things, like activities.

</details>

<details>
<summary><b>Did you use AI to write it?</b></summary>

<br>

Yep. Opus 5.5 wrote most of the code, and 6.1 Sol and 6 Astra did adversarial
review and helped with the nastiest bugs (networking protocols mixed with VP8 is
a bit much for a side project :D). It wasn't one prompt and done, though. I've
used it every day for weeks, profiled it with perf, read the code, and bent the
UX to my muscle memory, so switching over hurts as little as it can.

</details>

## Build it yourself

On macOS, develop and run locally with native Cargo, Xcode and Homebrew.
See [Building on macOS](docs/building.md#macos).

On Windows, develop, build and test directly with Cargo. Install Visual
Studio Build Tools with C++ and a Windows SDK, LLVM/Clang (including
`clang-cl` and `libclang`) and NASM as described in the
[native prerequisites](docs/building.md#windows), then run from the project
folder in Developer PowerShell for VS:

```powershell
cargo build --locked --profile fast
cargo run --locked --profile fast -- --preview
cargo test --locked --profile fast --workspace
```

On Linux, use the pinned [Nix](https://nixos.org) environment, which brings
the right Rust, Clang and native libraries. From the project folder:

```sh
# Try the UI without an account
nix develop path:./nix --command cargo run --locked --profile fast -- --preview

# Run it for real: Discord only, like the release
nix develop path:./nix --command cargo run --locked --profile fast

# With Matrix too
nix develop path:./nix --command cargo run --locked --profile fast --features matrix

# Windows installer and ZIP, cross-built from Linux, into target/dist
nix develop path:./nix#windows --command scripts/build-windows
# The ARM64 ZIP, the same way
nix develop path:./nix#windows-arm64 --command scripts/build-windows

# Format, lint and test everything
scripts/check --fast
```

The Windows commands use the Rust version pinned in `rust-toolchain.toml`.
See [Contributing](CONTRIBUTING.md#build-and-test) for the complete checks
on each system and for running against the fake Discord server.

### Without Nix

On Linux, `cargo run --locked` works without Nix too, with rustup, which
installs Rust 1.100.1 from `rust-toolchain.toml`, and the tools and libraries
the Arch package builds with, in `packaging/arch/PKGBUILD`. Cargo downloads
the same libwebrtc archive the Nix shell pins.

| Read this | For |
| --- | --- |
| [Contributing](CONTRIBUTING.md) | Planning a change, preparing a pull request, and reporting checks |
| [Code style](docs/code-style.md) | Rust design principles and formatting tools |
| [Development](docs/development.md) | Day-to-day work: the preview, local Matrix and LiveKit servers, voice tests |
| [Architecture](docs/architecture.md) | How `yapfast-core` and the window fit together |
| [Building](docs/building.md) | Toolchain, Cargo features, checks, releases |
| [Discord](docs/discord/README.md) | What's done, what's next, and the fake server the tests use |
| [Voice](docs/voice.md) | Calls, devices and audio processing |
| [Languages](docs/i18n.md) | How texts are translated, adding a language, what stays English |
| [Windows](docs/windows-beta.md) | Packaging, the installer and Windows checks |
| [Measurements](docs/measurements/README.md) | How memory and CPU are measured |

## License

Yapfast is free software under the [GNU General Public License](LICENSE),
version 3 or later. Builds with Matrix also include MatrixRTC libraries under
the AGPL. Every release carries its dependencies' own licenses. Take it, I
don't even care, baka.

## Thanks

Yapfast speaks to Discord the way its own apps do, as documented by
[Discord Userdoccers](https://docs.discord.food), a community effort to
document the user side of Discord's API. Thanks to everyone who writes it <3

It stands on [iced](https://iced.rs), [LiveKit](https://livekit.io) and WebRTC,
[matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk) and
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet). My patches to
iced live in [`vendor/`](vendor), with the rest of the code.

<sub>Yapfast isn't affiliated with or endorsed by Discord Inc. Discord is a
trademark of Discord Inc.</sub>
