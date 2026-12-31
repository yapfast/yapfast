//! Discord RPC over local IPC, for games and tools using discord-rpc/arRPC.
//! Protocol: https://docs.discord.food/topics/rpc#ipc-transport.
//! Any program of this user may show Rich Presence; reading and controlling
//! the account needs a token the person authorized (`rpc/control.rs`).

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
    task::JoinSet,
};

use crate::{api::Api, rpc_client::Host, service::Status};

mod control;
mod grant;
mod shapes;
mod topics;
use control::{Control, Frame};

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "rpc/unix.rs"]
mod transport;
#[cfg(windows)]
#[path = "rpc/windows.rs"]
mod transport;
use transport::{Socket, Stream, runtime_directory};

const MAX_PACKET: usize = 64 * 1024;
/// The most image addresses a client's images are kept for: a music player
/// shows a new cover with each song.
const KEPT_IMAGES: usize = 32;
const MAX_CLIENTS: usize = 16;
const WAIT: Duration = Duration::from_secs(15);
/// The next client's number, unique through the run: another account's
/// listener mustn't reuse a number whose last asks may be on their way.
static NEXT_CLIENT: AtomicU64 = AtomicU64::new(1);

enum Update {
    Activity(Option<Arc<Value>>),
    Images(Arc<Value>),
}

/// Serves RPC until the receiver of the clients' activity goes or the account
/// stops; `shown` says whether the account shares its game.
pub(crate) fn start(
    host: Arc<Host>,
    shown: watch::Receiver<bool>,
) -> watch::Receiver<Option<Arc<Value>>> {
    let (activity, receiver) = watch::channel(None);
    tokio::spawn(async move {
        // Tests must opt in to avoid advertising their fixture account on
        // the desktop. An explicit directory also helps Wine/sandbox bridges.
        let directory = std::env::var_os("YAPFAST_DISCORD_RPC_DIR").map(PathBuf::from);
        let disabled = std::env::var_os("YAPFAST_DISCORD_RPC").is_some_and(|v| v == "0")
            || (crate::client::test_server().is_some() && directory.is_none());
        if !disabled {
            let directory = directory.unwrap_or_else(runtime_directory);
            match Socket::bind(&directory).await {
                Ok(socket) => {
                    tracing::info!(path = %socket.path.display(), "Discord RPC listening");
                    serve(socket, host, shown, &activity).await;
                    activity.send_replace(None);
                }
                Err(error) => tracing::warn!(
                    directory = %directory.display(),
                    error = %format_args!("{error:#}"),
                    "Discord RPC could not bind"
                ),
            }
        }
        // Keep the sender alive without work until the service drops its
        // receiver. No retry timer or extra thread when RPC is off or ended.
        activity.closed().await;
    });
    receiver
}

async fn serve(
    mut socket: Socket,
    host: Arc<Host>,
    shown: watch::Receiver<bool>,
    activity: &watch::Sender<Option<Arc<Value>>>,
) {
    let (updates, mut incoming) = mpsc::channel(MAX_CLIENTS);
    let mut clients = JoinSet::new();
    let mut connected = HashSet::new();
    let mut active = Vec::<(u64, Arc<Value>)>::new();
    let mut stopped = host.stopped.subscribe();
    loop {
        let removed = tokio::select! {
            biased;
            () = activity.closed() => break,
            // Its guard mustn't outlive the wait, as the task moves between threads.
            () = async { drop(stopped.wait_for(|stopped| *stopped).await) } => break,
            Some(done) = clients.join_next(), if !clients.is_empty() => done.ok(),
            accepted = socket.accept(), if clients.len() < MAX_CLIENTS => {
                let Ok(stream) = accepted else {
                    // Out of descriptors, say: wait rather than end RPC for good.
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                };
                let id = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed);
                connected.insert(id);
                let host = host.clone();
                let shown = shown.clone();
                let updates = updates.clone();
                clients.spawn(async move {
                    if let Err(error) = connection(stream, host, shown, updates, id).await {
                        tracing::debug!(%error, "Discord RPC client ended");
                    }
                    id
                });
                continue;
            }
            Some((id, update)) = incoming.recv() => {
                // A client may finish between polling this queue and polling
                // JoinSet. Its queued final update must not resurrect a game.
                if !connected.contains(&id) {
                    continue;
                }
                match update {
                    Update::Activity(value) => {
                        active.retain(|(other, _)| *other != id);
                        if let Some(value) = value {
                            active.push((id, value));
                        }
                    }
                    Update::Images(value) => {
                        if let Some((_, previous)) = active.iter_mut().find(|(other, _)| *other == id) {
                            *previous = value;
                        }
                    }
                }
                None
            }
        };
        if let Some(id) = removed {
            connected.remove(&id);
            active.retain(|(other, _)| *other != id);
        }
        activity.send_if_modified(|shown| {
            let next = active.last().map(|(_, value)| value);
            if shown.as_ref() == next {
                false
            } else {
                *shown = next.cloned();
                true
            }
        });
    }
    // Dropping JoinSet aborts clients; Socket releases the listener.
}

/// Keeps partial framing across select! cancellations while an HTTP lookup
/// finishes. No extra reader task or polling timer per connected app.
#[derive(Default)]
struct Packets {
    header: [u8; 8],
    header_read: usize,
    payload: Vec<u8>,
    payload_read: usize,
}

impl Packets {
    async fn read(&mut self, stream: &mut (impl AsyncRead + Unpin)) -> Result<(u32, Vec<u8>)> {
        while self.header_read < self.header.len() {
            let read = stream.read(&mut self.header[self.header_read..]).await?;
            ensure!(read > 0, "RPC client disconnected");
            self.header_read += read;
        }
        let opcode = u32::from_le_bytes(self.header[..4].try_into()?);
        let size = u32::from_le_bytes(self.header[4..].try_into()?) as usize;
        ensure!(size <= MAX_PACKET, "RPC packet too large");
        self.payload.resize(size, 0);
        while self.payload_read < size {
            let read = stream.read(&mut self.payload[self.payload_read..]).await?;
            ensure!(read > 0, "RPC client disconnected");
            self.payload_read += read;
        }
        self.header_read = 0;
        self.payload_read = 0;
        Ok((opcode, std::mem::take(&mut self.payload)))
    }
}

#[cfg(test)]
async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Result<(u32, Vec<u8>)> {
    Packets::default().read(stream).await
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), opcode: u32, payload: &[u8]) -> Result<()> {
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    tokio::time::timeout(WAIT, stream.write_all(&frame)).await??;
    Ok(())
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), value: Value) -> Result<()> {
    // Some Windows clients parse each pipe read as a complete frame.
    let mut frame = vec![0; 8];
    serde_json::to_writer(&mut frame, &value)?;
    let payload_len = (frame.len() - 8) as u32;
    frame[..4].copy_from_slice(&1u32.to_le_bytes());
    frame[4..8].copy_from_slice(&payload_len.to_le_bytes());
    tokio::time::timeout(WAIT, stream.write_all(&frame)).await??;
    Ok(())
}

async fn connection(
    mut stream: Stream,
    host: Arc<Host>,
    mut shown: watch::Receiver<bool>,
    updates: mpsc::Sender<(u64, Update)>,
    id: u64,
) -> Result<()> {
    let mut packets = Packets::default();
    let (opcode, payload) = tokio::time::timeout(WAIT, packets.read(&mut stream)).await??;
    let handshake: Value = serde_json::from_slice(&payload)?;
    let client = handshake["client_id"].as_str().unwrap_or_default();
    let version = &handshake["v"];
    if opcode != 0 || (version != 1 && version != "1") || !snowflake(client) {
        write(
            &mut stream,
            2,
            br#"{"code":4000,"message":"Invalid RPC handshake"}"#,
        )
        .await?;
        return Ok(());
    }
    let client = client.to_owned();
    // A connected, idle game must not retain its handshake JSON/packet buffer.
    drop(handshake);
    drop(payload);
    // A game that retries while Discord is offline must not cost an API call each time.
    ensure!(
        host.snapshots.borrow().status == Status::Online,
        "Discord is not connected"
    );
    // Discord learns which application connects only once the account shares
    // its game.
    let mut name = if *shown.borrow() {
        Some(registered_name(&host.api, &client).await?)
    } else {
        None
    };
    let user = {
        let snapshot = host.snapshots.borrow();
        ensure!(
            snapshot.status == Status::Online,
            "Discord is not connected"
        );
        shapes::own_user(&snapshot)
    };
    send(&mut stream, json!({"cmd":"DISPATCH", "evt":"READY", "nonce":null,
        "data":{"v":1,"config":{"cdn_host":"cdn.discordapp.com","api_endpoint":"//discord.com/api","environment":"production"},"user":user}})).await?;
    let mut assets = None;
    let mut images = Assets::new();
    let (mut input, mut output) = tokio::io::split(stream);
    let mut loading: Option<BoxFuture<'_, LoadedImages>> = None;
    let mut naming: Option<BoxFuture<'_, Result<String>>> = None;
    // An activity came while the name was looked up: a failed lookup is
    // asked again for it.
    let mut newer = false;
    // The activity and its pictures while its name or images aren't found
    // yet. Discord is asked for them only while the account shares its game.
    let mut waiting: Option<(Arc<Value>, Value)> = None;
    let mut control = Control::new(id, client.clone(), host.clone());
    loop {
        let (opcode, payload) = tokio::select! {
            received = packets.read(&mut input) => received?,
            frame = control.next() => {
                match frame {
                    Frame::Answer(value) => send(&mut output, value).await?,
                    Frame::Close(reason) => {
                        write(&mut output, 2, &serde_json::to_vec(&reason)?).await?;
                        return Ok(());
                    }
                }
                continue;
            }
            Ok(()) = shown.changed(), if waiting.is_some() => {
                if !*shown.borrow_and_update() {
                    naming = None;
                    newer = false;
                    loading = None;
                } else if name.is_none() {
                    if naming.is_none() {
                        naming = Some(Box::pin(registered_name(&host.api, &client)));
                    }
                } else if loading.is_none() {
                    loading = look_up_images(&host.api, &client, &mut waiting, assets.as_ref(), &images);
                }
                continue;
            }
            Some(named) = async {
                Some(naming.as_mut()?.as_mut().await)
            }, if naming.is_some() => {
                naming = None;
                let registered = match named {
                    Ok(registered) => registered,
                    Err(error) => {
                        // Not shown, it's asked for again with the next activity.
                        tracing::debug!(%error, "Discord RPC application unavailable");
                        if std::mem::take(&mut newer) {
                            naming = Some(Box::pin(registered_name(&host.api, &client)));
                        } else {
                            waiting = None;
                        }
                        continue;
                    }
                };
                newer = false;
                if let Some((base, _)) = &mut waiting {
                    if base["name"] == "" {
                        Arc::make_mut(base)["name"] = json!(registered.as_str());
                    }
                    updates.send((id, Update::Activity(Some(base.clone())))).await?;
                    if *shown.borrow() {
                        loading = look_up_images(&host.api, &client, &mut waiting, assets.as_ref(), &images);
                    }
                }
                name = Some(registered);
                continue;
            }
            Some(LoadedImages { named, external }) = async {
                Some(loading.as_mut()?.as_mut().await)
            }, if loading.is_some() => {
                loading = None;
                if let Some(named) = named {
                    assets = Some(named);
                }
                let Some((base, pictures)) = waiting.take() else {
                    continue;
                };
                if let Some(external) = external {
                    remember_images(&mut images, external, &pictures);
                }
                let resolved = normalize_images(&pictures, assets.as_ref(), &images)?;
                if let Some(resolved) = resolved.filter(|resolved| base.get("assets") != Some(resolved)) {
                    let mut value = Arc::unwrap_or_clone(base);
                    value["assets"] = resolved;
                    updates.send((id, Update::Images(Arc::new(value)))).await?;
                }
                continue;
            }
        };
        match opcode {
            2 => return Ok(()),
            3 => {
                write(&mut output, 4, &payload).await?;
                continue;
            }
            4 => continue,
            1 => {}
            _ => bail!("invalid RPC opcode"),
        }
        let mut packet: Value = serde_json::from_slice(&payload)?;
        drop(payload);
        let cmd = packet["cmd"].as_str().unwrap_or_default();
        let nonce = &packet["nonce"];
        if cmd != "SET_ACTIVITY" {
            control.command(cmd, &packet);
            continue;
        }
        let result = (|| {
            let args = &packet["args"];
            ensure!(
                args["pid"].as_u64().is_some_and(|pid| pid > 0),
                "pid must be a positive integer"
            );
            let activity = args
                .get("activity")
                .context("activity is required (null clears it)")?;
            if activity.is_null() {
                return Ok(None);
            }
            // Until Discord names the application, an activity without a
            // name of its own has an empty one.
            normalize(
                activity,
                &client,
                name.as_deref().unwrap_or_default(),
                assets.as_ref(),
                &images,
            )
            .map(|value| Some(Arc::new(value)))
        })();
        match result {
            Ok(value) => {
                // Dropping the old future cancels its HTTP work and discards any late result.
                loading = None;
                waiting = None;
                control.activity(value.as_deref());
                // Nothing shows before Discord names the application.
                if name.is_some() {
                    updates.send((id, Update::Activity(value.clone()))).await?;
                }
                send(
                    &mut output,
                    json!({"cmd":cmd,"nonce":nonce,"evt":null,"data":value}),
                )
                .await?;
                if let Some(base) = value {
                    waiting = Some((base, packet["args"]["activity"]["assets"].take()));
                    if *shown.borrow_and_update() {
                        if name.is_some() {
                            loading = look_up_images(
                                &host.api,
                                &client,
                                &mut waiting,
                                assets.as_ref(),
                                &images,
                            );
                        } else if naming.is_some() {
                            // The lookup under way serves the newest activity.
                            newer = true;
                        } else {
                            naming = Some(Box::pin(registered_name(&host.api, &client)));
                        }
                    } else {
                        naming = None;
                        newer = false;
                    }
                } else {
                    naming = None;
                    newer = false;
                }
            }
            Err(error) => {
                send(
                    &mut output,
                    json!({"cmd":cmd,"nonce":nonce,"evt":"ERROR",
                    "data":{"code":4000,"message":error.to_string()}}),
                )
                .await?;
            }
        }
    }
}

/// The name Discord has for an application, which shows for an activity
/// without one of its own.
async fn registered_name(api: &Api, client: &str) -> Result<String> {
    let application = tokio::time::timeout(WAIT, api.rpc_application(client)).await??;
    application["name"]
        .as_str()
        .map(str::to_owned)
        .context("RPC application has no name")
}

fn missing_images(
    pictures: &Value,
    assets: Option<&Assets>,
    images: &Assets,
) -> (bool, Vec<String>) {
    let mut named = false;
    let mut addresses = Vec::new();
    for image in ["large_image", "small_image"]
        .iter()
        .filter_map(|key| pictures[key].as_str())
        .filter(|image| !image.is_empty())
    {
        if web_address(image, usize::MAX) {
            if image.len() <= 512
                && !images.contains_key(image)
                && !addresses.iter().any(|url| url == image)
            {
                addresses.push(image.to_owned());
            }
        } else {
            named |= assets.is_none() && !snowflake(image);
        }
    }
    (named, addresses)
}

struct LoadedImages {
    named: Option<Assets>,
    external: Option<Assets>,
}

/// Looks up the images the waiting activity names that aren't known yet;
/// with none, it waits no more.
fn look_up_images<'a>(
    api: &'a Api,
    client: &'a str,
    waiting: &mut Option<(Arc<Value>, Value)>,
    assets: Option<&Assets>,
    images: &Assets,
) -> Option<BoxFuture<'a, LoadedImages>> {
    let (named, addresses) = missing_images(&waiting.as_ref()?.1, assets, images);
    if !named && addresses.is_empty() {
        *waiting = None;
        return None;
    }
    Some(Box::pin(load_images(api, client, named, addresses)) as BoxFuture<'a, _>)
}

async fn load_images(api: &Api, client: &str, named: bool, addresses: Vec<String>) -> LoadedImages {
    let application = async {
        if !named {
            return Ok(None);
        }
        let response = tokio::time::timeout(WAIT, api.rpc_assets(client)).await??;
        asset_lookup(&response).map(Some)
    };
    let external = async {
        if addresses.is_empty() {
            return Ok(None);
        }
        let addresses: Vec<_> = addresses.iter().map(String::as_str).collect();
        let response =
            tokio::time::timeout(WAIT, api.rpc_external_assets(client, &addresses)).await??;
        external_lookup(&response).map(Some)
    };
    let (application, external) = tokio::join!(application, external);
    let log_failure = |result: Result<Option<Assets>>| {
        result
            .inspect_err(|error| tracing::debug!(%error, "Discord RPC images unavailable"))
            .ok()
            .flatten()
    };
    LoadedImages {
        named: log_failure(application),
        external: log_failure(external),
    }
}

fn snowflake(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 20
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u64>().is_ok_and(|id| id > 0)
}

type Assets = HashMap<String, String>;

/// Evict older covers without evicting a cached image this very activity
/// still uses, such as the artist badge beside a new album cover.
fn remember_images(images: &mut Assets, new: Assets, pictures: &Value) {
    if images.len() + new.len() > KEPT_IMAGES {
        images.retain(|url, _| {
            ["large_image", "small_image"]
                .iter()
                .any(|key| pictures[key].as_str() == Some(url))
        });
    }
    images.extend(new);
}

fn web_address(text: &str, longest: usize) -> bool {
    text.len() <= longest && (text.starts_with("https://") || text.starts_with("http://"))
}

/// The media proxy's names for image addresses, as `mp:` asset keys.
fn external_lookup(response: &Value) -> Result<Assets> {
    Ok(response
        .as_array()
        .context("invalid external assets")?
        .iter()
        .filter_map(|asset| {
            Some((
                asset["url"].as_str()?.to_owned(),
                format!("mp:{}", asset["external_asset_path"].as_str()?),
            ))
        })
        .collect())
}

fn asset_lookup(response: &Value) -> Result<Assets> {
    Ok(response
        .as_array()
        .context("invalid application assets")?
        .iter()
        .filter_map(|asset| {
            Some((
                asset["name"].as_str()?.to_owned(),
                asset["id"].as_str()?.to_owned(),
            ))
        })
        .collect())
}

fn normalize_images(
    images: &Value,
    assets: Option<&Assets>,
    addresses: &Assets,
) -> Result<Option<Value>> {
    ensure!(images.is_object(), "invalid assets");
    let mut converted = serde_json::Map::new();
    for (image_key, text_key) in [("large_image", "large_text"), ("small_image", "small_text")] {
        if let Some(value) = images.get(image_key).filter(|v| !v.is_null()) {
            let text = value.as_str().context("asset must be text")?;
            let resolved = if web_address(text, usize::MAX) {
                addresses.get(text).map(String::as_str)
            } else if !text.is_empty() {
                assets
                    .and_then(|lookup| lookup.get(text))
                    .map(String::as_str)
                    .or_else(|| snowflake(text).then_some(text))
            } else {
                None
            };
            if let Some(resolved) = resolved {
                converted.insert(image_key.into(), json!(resolved));
            }
        }
        // As Discord's client does, an unresolved image keeps its hover text.
        if let Some(hover) = images.get(text_key).filter(|v| !v.is_null()) {
            let hover = hover.as_str().context("asset must be text")?;
            converted.insert(text_key.into(), json!(hover));
        }
    }
    Ok((!converted.is_empty()).then_some(Value::Object(converted)))
}

/// RPC uses seconds for timestamps and asset names; the Gateway needs
/// milliseconds and asset ids. Select fields so callers cannot inject a
/// custom status, another application id, or internal gateway metadata.
fn normalize(
    input: &Value,
    client: &str,
    registered_name: &str,
    assets: Option<&Assets>,
    addresses: &Assets,
) -> Result<Value> {
    ensure!(input.is_object(), "activity must be an object");
    let kind = match input.get("type") {
        None => 0,
        Some(value) => value.as_u64().context("invalid activity type")?,
    };
    ensure!(matches!(kind, 0 | 2 | 3 | 5), "unsupported activity type");
    // As Discord's client does: the game's own name, else the registered
    // one; a name that isn't 1 to 128 characters is refused.
    let name = match input.get("name").filter(|v| !v.is_null()) {
        None => registered_name,
        Some(value) => value
            .as_str()
            .filter(|name| !name.is_empty() && name.chars().count() <= 128)
            .context("invalid name")?,
    };
    let mut output = json!({"name":name,"type":kind,"application_id":client});
    for key in [
        "state",
        "details",
        "state_url",
        "details_url",
        "party",
        "secrets",
        "instance",
        "status_display_type",
    ] {
        if let Some(value) = input.get(key).filter(|v| !v.is_null()) {
            output[key] = value.clone();
        }
    }
    for key in ["state", "details"] {
        if let Some(value) = output.get(key) {
            ensure!(
                value.as_str().is_some_and(|s| s.chars().count() <= 128),
                "invalid {key}"
            );
        }
    }
    for key in ["state_url", "details_url"] {
        if let Some(value) = output.get(key) {
            ensure!(
                value
                    .as_str()
                    .is_some_and(|s| s.len() <= 256
                        && (s.starts_with("https://") || s.starts_with("http://"))),
                "invalid {key}"
            );
        }
    }
    if let Some(value) = output.get("instance") {
        ensure!(value.is_boolean(), "instance must be a boolean");
    }
    if let Some(value) = output.get("status_display_type") {
        ensure!(
            value.as_u64().is_some_and(|n| n <= 2),
            "invalid status_display_type"
        );
    }
    if let Some(party) = output.get("party") {
        ensure!(party.is_object(), "party must be an object");
        if let Some(id) = party.get("id") {
            ensure!(
                id.as_str().is_some_and(|s| s.chars().count() <= 128),
                "invalid party id"
            );
        }
        if let Some(size) = party.get("size") {
            ensure!(
                size.as_array().is_some_and(|s| s.len() == 2
                    && s[0]
                        .as_u64()
                        .zip(s[1].as_u64())
                        .is_some_and(|(current, max)| max > 0 && current <= max)),
                "invalid party size"
            );
        }
    }
    if let Some(secrets) = output.get("secrets") {
        ensure!(secrets.is_object(), "secrets must be an object");
        for key in ["join", "spectate", "match"] {
            if let Some(value) = secrets.get(key) {
                ensure!(
                    value.as_str().is_some_and(|s| s.chars().count() <= 128),
                    "invalid {key} secret"
                );
            }
        }
    }
    if let Some(timestamps) = input.get("timestamps").filter(|v| !v.is_null()) {
        ensure!(timestamps.is_object(), "invalid timestamps");
        let mut converted = json!({});
        for key in ["start", "end"] {
            if let Some(value) = timestamps.get(key) {
                let seconds = value
                    .as_u64()
                    .context("timestamp must be a positive integer")?;
                // Some modern SDKs already send milliseconds.
                converted[key] = json!(if seconds < 1_000_000_000_000 {
                    seconds.checked_mul(1000).context("timestamp overflow")?
                } else {
                    seconds
                });
            }
        }
        output["timestamps"] = converted;
    }
    if let Some(images) = input.get("assets").filter(|value| !value.is_null())
        && let Some(resolved) = normalize_images(images, assets, addresses)?
    {
        output["assets"] = resolved;
    }
    if let Some(buttons) = input.get("buttons").filter(|v| !v.is_null()) {
        let buttons = buttons.as_array().context("buttons must be an array")?;
        ensure!(buttons.len() <= 2, "at most two buttons");
        let mut labels = Vec::new();
        let mut urls = Vec::new();
        for button in buttons {
            let label = button["label"].as_str().context("button needs a label")?;
            let url = button["url"].as_str().context("button needs a URL")?;
            ensure!(
                !label.is_empty() && label.chars().count() <= 32,
                "invalid button label"
            );
            ensure!(
                url.len() <= 512 && (url.starts_with("https://") || url.starts_with("http://")),
                "invalid button URL"
            );
            labels.push(label);
            urls.push(url);
        }
        output["buttons"] = json!(labels);
        output["metadata"] = json!({"button_urls":urls});
    }
    // Leave room for a custom status and the rest of the Gateway envelope.
    ensure!(
        serde_json::to_vec(&output)?.len() <= 3072,
        "activity is too large"
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own_activity::merge;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    use {crate::service::Snapshot, std::os::unix::fs::PermissionsExt, tokio::net::UnixListener};

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn directory() -> tempfile::TempDir {
        // Keep the full socket path below Darwin's sockaddr_un limit.
        tempfile::Builder::new()
            .prefix("yapfast-rpc")
            .tempdir_in("/tmp")
            .unwrap()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    /// Reads an HTTP request and gives its head. Closing the connection with
    /// the body unread would reset it, and the answer could be lost.
    async fn request(stream: &mut tokio::net::TcpStream) -> String {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map_or(0, |(_, length)| length.trim().parse().unwrap());
        stream.read_exact(&mut vec![0; length]).await.unwrap();
        head
    }

    #[test]
    fn converts_sdk_fields_and_uses_the_handshakes_application() {
        let title = "Resident Evil 2: DualShock Ver.";
        let assets = asset_lookup(&json!([{"name":"cover","id":"1234"}])).unwrap();
        let shown = normalize(
            &json!({"name":title,"application_id":"999","state":"In game",
            "timestamps":{"start":1700000000_u64,"end":1700000123000_u64},
            "assets":{"large_image":"cover","small_image":"5678","large_text":"Hover"},
            "buttons":[{"label":"Website","url":"https://example.com"}],
            "metadata":{"injected":true},"id":"spoof"}),
            "42",
            "CheevoPresence",
            Some(&assets),
            &Assets::new(),
        )
        .unwrap();
        assert_eq!(shown["type"], 0);
        assert_eq!(shown["name"], title);
        assert_eq!(shown["application_id"], "42");
        assert_eq!(
            shown["timestamps"],
            json!({"start":1700000000000_u64,"end":1700000123000_u64})
        );
        assert_eq!(shown["assets"]["large_image"], "1234");
        assert_eq!(shown["assets"]["small_image"], "5678");
        assert_eq!(shown["buttons"], json!(["Website"]));
        assert_eq!(
            shown["metadata"],
            json!({"button_urls":["https://example.com"]})
        );
        assert!(shown.get("id").is_none());
    }

    #[test]
    fn uses_the_games_name_or_else_the_registered_one() {
        let registered = "Game";
        let longest = "é".repeat(128);
        let assets = Assets::new();
        for (activity, expected) in [
            (json!({}), registered),
            (json!({"name":null}), registered),
            (json!({"name":" "}), " "),
            (json!({"name":"X"}), "X"),
            (json!({"name":longest}), longest.as_str()),
        ] {
            let shown = normalize(&activity, "42", registered, None, &assets).unwrap();
            assert_eq!(shown["name"], expected, "{activity}");
        }
        for activity in [
            json!({"name":42}),
            json!({"name":""}),
            json!({"name":"é".repeat(129)}),
        ] {
            assert!(
                normalize(&activity, "42", registered, None, &assets).is_err(),
                "{activity}"
            );
        }
    }

    #[test]
    fn shows_images_given_by_address_through_the_media_proxy() {
        let images = external_lookup(&json!([{"url":"https://example.com/cover.png",
            "external_asset_path":"external/abc/https/example.com/cover.png"}]))
        .unwrap();
        let activity = json!({"assets":{"large_image":"https://example.com/cover.png"}});
        let shown = normalize(&activity, "42", "Game", None, &images).unwrap();
        assert_eq!(
            shown["assets"]["large_image"],
            "mp:external/abc/https/example.com/cover.png"
        );
    }

    #[test]
    fn unavailable_images_preserve_activity_and_other_assets() {
        for image in ["unknown", "", "https://example.com/missing.png"] {
            let activity = json!({
                "details":"Project", "state":"Editing", "timestamps":{"start":1700000000_u64},
                "assets":{"large_image":image,"large_text":"Missing","small_image":"42","small_text":"DAW"}
            });
            let shown = normalize(&activity, "11", "Game", None, &Assets::new()).unwrap();
            assert_eq!(shown["details"], "Project");
            assert_eq!(shown["state"], "Editing");
            assert_eq!(shown["timestamps"]["start"], 1700000000000_u64);
            assert_eq!(
                shown["assets"],
                json!({"large_text":"Missing","small_image":"42","small_text":"DAW"})
            );
        }
    }

    #[test]
    fn keeps_a_music_players_track_and_display_preference() {
        // The wire fields used by Liner's @xhayper/discord-rpc client.
        let shown = normalize(
            &json!({
                "name":"Artist", "type":2, "details":"Track", "state":"Artist",
                "status_display_type":1,
                "timestamps":{"start":1700000000_u64,"end":1700000180_u64},
                "buttons":[{"label":"Listen on Liner","url":"https://link.tryliner.fun/track?id=1"}]
            }),
            "1561339119617974362",
            "Liner",
            None,
            &Assets::new(),
        )
        .unwrap();
        assert_eq!(shown["type"], 2);
        assert_eq!(shown["name"], "Artist");
        assert_eq!(shown["details"], "Track");
        assert_eq!(shown["state"], "Artist");
        assert_eq!(shown["status_display_type"], 1);
        assert_eq!(shown["timestamps"]["end"], 1700000180000_u64);
        assert_eq!(shown["buttons"][0], "Listen on Liner");
    }

    #[test]
    fn rotating_covers_keeps_the_current_activities_cached_artist_image() {
        let artist = "https://example.com/artist.png";
        let cover = "https://example.com/new-cover.png";
        let mut images = Assets::from([(artist.into(), "mp:artist".into())]);
        for n in 1..KEPT_IMAGES {
            images.insert(
                format!("https://example.com/old-{n}.png"),
                format!("mp:old-{n}"),
            );
        }
        let activity = json!({"type":2,"assets":{"large_image":cover,"small_image":artist}});
        remember_images(
            &mut images,
            Assets::from([(cover.into(), "mp:external/new-cover".into())]),
            &activity["assets"],
        );
        let shown = normalize(&activity, "42", "Liner", None, &images).unwrap();
        assert_eq!(shown["assets"]["small_image"], "mp:artist");
        assert_eq!(shown["assets"]["large_image"], "mp:external/new-cover");
        assert_eq!(images.len(), 2);
    }

    #[test]
    fn rejects_invalid_activity_without_losing_the_previous_one() {
        for value in [
            json!([]),
            json!({"type":4}),
            json!({"type":"0"}),
            json!({"state":42}),
            json!({"details":"a".repeat(129)}),
            json!({"timestamps":{"start":-1}}),
            json!({"assets":{"large_image":42}}),
            json!({"buttons":[{"label":"Click","url":"javascript:alert(1)"}]}),
        ] {
            assert!(
                normalize(&value, "42", "Game", None, &Assets::new()).is_err(),
                "{value}"
            );
        }
        for kind in [0, 2, 3, 5] {
            assert!(normalize(&json!({"type":kind}), "42", "Game", None, &Assets::new()).is_ok());
        }
    }

    #[test]
    fn merging_keeps_custom_status_and_availability_and_replaces_stale_games() {
        let custom = json!({"type":4,"name":"Custom Status","state":"Tea"});
        let mut presence = json!({"status":"dnd","since":123,"afk":true,
            "activities":[custom,{"type":0,"name":"Old game"}]});
        let song = json!({"type":2,"name":"Spotify"});
        merge(
            &mut presence,
            Some(&json!({"type":0,"name":"Game"})),
            Some(&song),
        );
        assert_eq!(presence["activities"].as_array().unwrap().len(), 3);
        assert_eq!(presence["activities"][1]["name"], "Game");
        assert_eq!(presence["activities"][2], song, "the music goes last");
        merge(&mut presence, None, None);
        assert_eq!(
            presence,
            json!({"status":"dnd","since":123,"afk":true,"activities":[custom]})
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn leaves_live_sockets_alone_and_reclaims_stale_ones() {
        let directory = directory();
        let existing = UnixListener::bind(directory.path().join("discord-ipc-0")).unwrap();
        let first = Socket::bind(directory.path()).await.unwrap();
        assert!(first.path.ends_with("discord-ipc-1"));
        let second = Socket::bind(directory.path()).await.unwrap();
        assert!(second.path.ends_with("discord-ipc-2"));
        assert_eq!(
            std::fs::metadata(&first.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(first);
        assert!(!directory.path().join("discord-ipc-1").exists());
        drop(existing);
        let reclaimed = Socket::bind(directory.path()).await.unwrap();
        assert!(reclaimed.path.ends_with("discord-ipc-0"));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn does_not_remove_a_replacement_or_follow_a_lock_symlink() {
        let directory = directory();
        let target = directory.path().join("keep");
        std::fs::write(&target, b"keep me").unwrap();
        std::os::unix::fs::symlink(&target, directory.path().join("yapfast-discord-ipc-0.lock"))
            .unwrap();
        let socket = Socket::bind(directory.path()).await.unwrap();
        assert!(socket.path.ends_with("discord-ipc-1"));
        std::fs::remove_file(&socket.path).unwrap();
        std::fs::write(&socket.path, b"replacement").unwrap();
        let path = socket.path.clone();
        drop(socket);
        assert_eq!(std::fs::read(path).unwrap(), b"replacement");
        assert_eq!(std::fs::read(target).unwrap(), b"keep me");
    }

    #[tokio::test]
    async fn framing_handles_partial_reads_and_rejects_oversize_before_allocating() {
        let (mut client, mut server) = tokio::io::duplex(64);
        let writer = tokio::spawn(async move {
            for byte in [1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}'] {
                client.write_all(&[byte]).await.unwrap();
                tokio::task::yield_now().await;
            }
            client.write_u32_le(1).await.unwrap();
            client.write_u32_le(MAX_PACKET as u32 + 1).await.unwrap();
        });
        assert_eq!(read(&mut server).await.unwrap(), (1, b"{}".to_vec()));
        assert!(
            read(&mut server)
                .await
                .unwrap_err()
                .to_string()
                .contains("too large")
        );
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn framing_keeps_partial_headers_and_payloads_when_a_lookup_finishes() {
        let (mut client, mut stream) = tokio::io::duplex(64);
        let mut packets = Packets::default();
        let frame = [1, 0, 0, 0, 4, 0, 0, 0, b't', b'e', b's', b't'];
        for part in [&frame[..3], &frame[3..10]] {
            client.write_all(part).await.unwrap();
            // The HTTP side wins select! while a partial packet is buffered.
            let reading = packets.read(&mut stream);
            tokio::pin!(reading);
            assert!(futures_util::poll!(&mut reading).is_pending());
        }
        client.write_all(&frame[10..]).await.unwrap();
        assert_eq!(
            packets.read(&mut stream).await.unwrap(),
            (1, b"test".to_vec())
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn newer_activity_supersedes_a_pending_image_lookup() {
        use tokio::net::{TcpListener, UnixStream};

        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());
        let (looking_up, mut lookup_started) = watch::channel(false);
        let (release, released) = watch::channel(false);
        let http_worker = tokio::spawn(async move {
            loop {
                let (mut stream, _) = http.accept().await.unwrap();
                let request = request(&mut stream).await;
                let body = if request.starts_with("POST /applications/22/external-assets ") {
                    // Discord holds the image lookup back, as behind a rate limit.
                    looking_up.send_replace(true);
                    released.clone().wait_for(|go| *go).await.unwrap();
                    r#"[{"url":"https://example.com/cover.png","external_asset_path":"external/cover"}]"#
                } else {
                    r#"{"name":"Fixture"}"#
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                if stream.write_all(head.as_bytes()).await.is_ok() {
                    let _ = stream.write_all(body.as_bytes()).await;
                }
            }
        });
        let (_snapshots, snapshots) = watch::channel(Arc::new(Snapshot {
            status: Status::Online,
            user_id: Some("42".into()),
            ..Default::default()
        }));
        let (updates, mut published) = mpsc::channel(32);
        let (mut app, served) = UnixStream::pair().unwrap();
        let host = Arc::new(Host::fixture(api, snapshots));
        let (share, shown) = watch::channel(false);
        let server = tokio::spawn(connection(served, host, shown, updates, 1));

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        let (_, ready) = read(&mut app).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ready).unwrap()["evt"],
            "READY"
        );
        let set = |nonce: &str, assets: Value| {
            serde_json::to_vec(&json!({"cmd":"SET_ACTIVITY","nonce":nonce,
                "args":{"pid":2,"activity":{"details":nonce,"assets":assets}}}))
            .unwrap()
        };
        write(
            &mut app,
            1,
            &set(
                "cover",
                json!({"large_image":"https://example.com/cover.png"}),
            ),
        )
        .await
        .unwrap();
        // Discord hears nothing of an activity the account doesn't share.
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                lookup_started.wait_for(|started| *started),
            )
            .await
            .is_err()
        );
        share.send_replace(true);
        tokio::time::timeout(
            Duration::from_secs(1),
            lookup_started.wait_for(|started| *started),
        )
        .await
        .unwrap()
        .unwrap();
        // These updates must be acknowledged before the old lookup is released.
        let nonces: Vec<String> = (0..6).map(|n| format!("update-{n}")).collect();
        for nonce in &nonces {
            write(&mut app, 1, &set(nonce, json!({}))).await.unwrap();
        }
        for nonce in std::iter::once("cover").chain(nonces.iter().map(String::as_str)) {
            let (opcode, payload) = tokio::time::timeout(Duration::from_secs(2), read(&mut app))
                .await
                .expect("the app gets an answer")
                .expect("the connection stays open");
            assert_eq!(opcode, 1);
            let answer: Value = serde_json::from_slice(&payload).unwrap();
            assert_eq!(answer["nonce"], nonce);
            assert!(answer["evt"].is_null(), "{answer}");
            assert_eq!(answer["data"]["details"], nonce);
        }
        for nonce in std::iter::once("cover").chain(nonces.iter().map(String::as_str)) {
            let (_, Update::Activity(Some(activity))) = published.try_recv().unwrap() else {
                panic!("expected a text activity");
            };
            assert_eq!(activity["details"], nonce);
            assert!(activity.get("assets").is_none());
        }
        release.send_replace(true);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), published.recv())
                .await
                .is_err()
        );
        drop(app);
        tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .unwrap()
            .unwrap()
            .ok();
        http_worker.abort();
    }

    /// Discord's API, answering each request by its first line with a status
    /// and a body, and the first lines asked.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    async fn fake_api(
        reply: impl Fn(&str) -> (u16, &'static str) + Send + 'static,
    ) -> (
        Api,
        mpsc::UnboundedReceiver<String>,
        tokio::task::JoinHandle<()>,
    ) {
        let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());
        let (asked, asks) = mpsc::unbounded_channel();
        let worker = tokio::spawn(async move {
            loop {
                let (mut stream, _) = http.accept().await.unwrap();
                let request = request(&mut stream).await;
                let line = request.lines().next().unwrap().to_owned();
                let (status, body) = reply(&line);
                asked.send(line).unwrap();
                let head = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                if stream.write_all(head.as_bytes()).await.is_ok() {
                    let _ = stream.write_all(body.as_bytes()).await;
                }
            }
        });
        (api, asks, worker)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn online() -> (watch::Sender<Arc<Snapshot>>, watch::Receiver<Arc<Snapshot>>) {
        watch::channel(Arc::new(Snapshot {
            status: Status::Online,
            user_id: Some("42".into()),
            ..Default::default()
        }))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    async fn answer(app: &mut tokio::net::UnixStream) -> Value {
        let (_, payload) = tokio::time::timeout(Duration::from_secs(2), read(app))
            .await
            .expect("the app gets an answer")
            .expect("the connection stays open");
        serde_json::from_slice(&payload).unwrap()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn set_activity(nonce: &str, activity: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"cmd":"SET_ACTIVITY","nonce":nonce,
            "args":{"pid":2,"activity":activity}}))
        .unwrap()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn a_hidden_game_is_named_to_discord_only_once_it_shows() {
        use tokio::net::UnixStream;

        let (api, mut asked, http_worker) = fake_api(|line| {
            if line.starts_with("POST /applications/22/external-assets ") {
                (
                    200,
                    r#"[{"url":"https://example.com/cover.png","external_asset_path":"external/cover"}]"#,
                )
            } else {
                (200, r#"{"name":"Fixture"}"#)
            }
        })
        .await;
        let (updates, mut published) = mpsc::channel(32);
        let (mut app, served) = UnixStream::pair().unwrap();
        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(api, snapshots));
        let (share, shown) = watch::channel(false);
        let server = tokio::spawn(connection(served, host, shown, updates, 1));

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        assert_eq!(answer(&mut app).await["evt"], "READY");
        let activity = json!({"details":"Level 1",
            "assets":{"large_image":"https://example.com/cover.png"}});
        write(&mut app, 1, &set_activity("hidden", activity))
            .await
            .unwrap();
        assert_eq!(answer(&mut app).await["data"]["details"], "Level 1");
        assert!(asked.try_recv().is_err(), "Discord heard of the game");
        assert!(published.try_recv().is_err());

        share.send_replace(true);
        assert!(
            asked
                .recv()
                .await
                .unwrap()
                .starts_with("GET /oauth2/applications/22/rpc ")
        );
        let Some((_, Update::Activity(Some(activity)))) = published.recv().await else {
            panic!("expected the activity");
        };
        assert_eq!(activity["name"], "Fixture");
        assert_eq!(activity["details"], "Level 1");
        let Some((_, Update::Images(activity))) = published.recv().await else {
            panic!("expected its images");
        };
        assert_eq!(activity["name"], "Fixture");
        assert_eq!(activity["assets"]["large_image"], "mp:external/cover");
        drop(app);
        server.await.unwrap().ok();
        http_worker.abort();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn a_game_discord_cant_name_is_asked_about_again_with_its_next_activity() {
        use tokio::net::UnixStream;

        let lookups = std::sync::atomic::AtomicUsize::new(0);
        let (api, mut asked, http_worker) = fake_api(move |_| {
            // The first lookup fails.
            if lookups.fetch_add(1, Ordering::Relaxed) == 0 {
                (404, r#"{"message":"Unknown Application","code":10002}"#)
            } else {
                (200, r#"{"name":"Fixture"}"#)
            }
        })
        .await;
        let (updates, mut published) = mpsc::channel(32);
        let (mut app, served) = UnixStream::pair().unwrap();
        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(api, snapshots));
        let (share, shown) = watch::channel(false);
        let server = tokio::spawn(connection(served, host, shown, updates, 1));

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        assert_eq!(answer(&mut app).await["evt"], "READY");
        write(
            &mut app,
            1,
            &set_activity("first", json!({"details":"first"})),
        )
        .await
        .unwrap();
        answer(&mut app).await;
        share.send_replace(true);
        assert!(
            asked
                .recv()
                .await
                .unwrap()
                .starts_with("GET /oauth2/applications/22/rpc ")
        );
        // The connection still answers, and nothing shows.
        write(&mut app, 3, b"{}").await.unwrap();
        assert_eq!(read(&mut app).await.unwrap(), (4, b"{}".to_vec()));
        assert!(published.try_recv().is_err());

        // The next activity asks again.
        write(
            &mut app,
            1,
            &set_activity("second", json!({"details":"second"})),
        )
        .await
        .unwrap();
        answer(&mut app).await;
        assert!(
            asked
                .recv()
                .await
                .unwrap()
                .starts_with("GET /oauth2/applications/22/rpc ")
        );
        let Some((_, Update::Activity(Some(activity)))) = published.recv().await else {
            panic!("expected the activity");
        };
        assert_eq!(activity["details"], "second");
        assert_eq!(activity["name"], "Fixture");
        drop(app);
        server.await.unwrap().ok();
        http_worker.abort();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn hiding_the_game_drops_its_lookups_until_it_shows_again() {
        use tokio::net::{TcpListener, UnixStream};

        // Discord holds the first lookup of each kind, as its rate limits may,
        // until Yapfast lets it go, and answers the next at once.
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());
        let (asked, mut asks) = mpsc::unbounded_channel();
        let (dropped, mut drops) = mpsc::unbounded_channel();
        let http_worker = tokio::spawn(async move {
            let mut held = HashSet::new();
            loop {
                let (mut stream, _) = http.accept().await.unwrap();
                let request = request(&mut stream).await;
                let line = request.lines().next().unwrap().to_owned();
                asked.send(line.clone()).unwrap();
                if held.insert(line.clone()) {
                    let dropped = dropped.clone();
                    tokio::spawn(async move {
                        let mut rest = [0; 256];
                        while stream.read(&mut rest).await.is_ok_and(|read| read > 0) {}
                        let _ = dropped.send(line);
                    });
                    continue;
                }
                let body = if line.starts_with("POST /applications/22/external-assets ") {
                    r#"[{"url":"https://example.com/cover.png","external_asset_path":"external/cover"}]"#
                } else {
                    r#"{"name":"Fixture"}"#
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let (updates, mut published) = mpsc::channel(32);
        let (mut app, served) = UnixStream::pair().unwrap();
        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(api, snapshots));
        let (share, shown) = watch::channel(false);
        let server = tokio::spawn(connection(served, host, shown, updates, 1));
        let soon = Duration::from_secs(5);

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        assert_eq!(answer(&mut app).await["evt"], "READY");
        let activity = json!({"details":"Level 1",
            "assets":{"large_image":"https://example.com/cover.png"}});
        write(&mut app, 1, &set_activity("cover", activity))
            .await
            .unwrap();
        answer(&mut app).await;
        share.send_replace(true);
        // The name's lookup, then once Discord names it, the images'.
        for lookup in [
            "GET /oauth2/applications/22/rpc ",
            "POST /applications/22/external-assets ",
        ] {
            assert!(asks.recv().await.unwrap().starts_with(lookup));
            share.send_replace(false);
            let gone = tokio::time::timeout(soon, drops.recv()).await;
            assert!(
                gone.unwrap().unwrap().starts_with(lookup),
                "the lookup goes on"
            );
            write(&mut app, 3, b"{}").await.unwrap();
            assert_eq!(read(&mut app).await.unwrap(), (4, b"{}".to_vec()));
            assert!(asks.try_recv().is_err(), "Discord is asked while hidden");
            share.send_replace(true);
            assert!(asks.recv().await.unwrap().starts_with(lookup));
        }
        let Some((_, Update::Activity(Some(activity)))) = published.recv().await else {
            panic!("expected the activity");
        };
        assert_eq!(activity["name"], "Fixture");
        let Some((_, Update::Images(activity))) = published.recv().await else {
            panic!("expected its images");
        };
        assert_eq!(activity["name"], "Fixture");
        assert_eq!(activity["assets"]["large_image"], "mp:external/cover");
        drop(app);
        server.await.unwrap().ok();
        http_worker.abort();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn a_game_updating_while_discord_names_it_shows_its_newest_activity() {
        use tokio::net::{TcpListener, UnixStream};

        // Discord answers the name's lookup only once let go.
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());
        let (asked, mut asks) = mpsc::unbounded_channel();
        let (release, released) = watch::channel(false);
        let http_worker = tokio::spawn(async move {
            loop {
                let (mut stream, _) = http.accept().await.unwrap();
                let (asked, mut released) = (asked.clone(), released.clone());
                tokio::spawn(async move {
                    let _ = asked.send(request(&mut stream).await);
                    released.wait_for(|go| *go).await.unwrap();
                    let body = r#"{"name":"Fixture"}"#;
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    if stream.write_all(head.as_bytes()).await.is_ok() {
                        let _ = stream.write_all(body.as_bytes()).await;
                    }
                });
            }
        });
        let (updates, mut published) = mpsc::channel(32);
        let (mut app, served) = UnixStream::pair().unwrap();
        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(api, snapshots));
        let (share, shown) = watch::channel(false);
        let server = tokio::spawn(connection(served, host, shown, updates, 1));

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        assert_eq!(answer(&mut app).await["evt"], "READY");
        share.send_replace(true);
        for details in ["first", "second", "third"] {
            write(
                &mut app,
                1,
                &set_activity(details, json!({"details":details})),
            )
            .await
            .unwrap();
            answer(&mut app).await;
        }
        assert!(
            asks.recv()
                .await
                .unwrap()
                .starts_with("GET /oauth2/applications/22/rpc ")
        );
        release.send_replace(true);
        let Some((_, Update::Activity(Some(activity)))) = published.recv().await else {
            panic!("expected the activity");
        };
        assert_eq!(activity["details"], "third");
        assert_eq!(activity["name"], "Fixture");
        assert!(asks.try_recv().is_err(), "the name was asked for again");
        drop(app);
        server.await.unwrap().ok();
        http_worker.abort();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn a_stopped_account_ends_its_server_while_the_host_lives() {
        use tokio::net::UnixStream;

        let directory = directory();
        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(Api::anonymous().unwrap(), snapshots));
        let (_share, shown) = watch::channel(false);
        let socket = Socket::bind(directory.path()).await.unwrap();
        let path = socket.path.clone();
        let listener = tokio::spawn({
            let host = host.clone();
            async move {
                let (activity, _shown) = watch::channel(None);
                serve(socket, host, shown, &activity).await;
            }
        });
        let mut app = UnixStream::connect(&path).await.unwrap();
        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        assert_eq!(answer(&mut app).await["evt"], "READY");

        host.stopped.send_replace(true);
        let ended = tokio::time::timeout(Duration::from_secs(2), read(&mut app))
            .await
            .expect("the server ends the connection");
        assert!(ended.is_err());
        tokio::time::timeout(Duration::from_secs(2), listener)
            .await
            .expect("the server ends")
            .unwrap();
        // The next account's server takes the same place.
        let next = Socket::bind(directory.path()).await.unwrap();
        assert_eq!(next.path, path);
    }

    /// The clients of the voice settings' asks.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[derive(Default)]
    struct Asks(std::sync::Mutex<Vec<u64>>);

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    impl crate::rpc_client::Application for Asks {
        fn voice(&self) -> crate::rpc_client::Voice {
            crate::rpc_client::Voice::default()
        }

        fn person(&self, _: &str) -> crate::rpc_client::Person {
            crate::rpc_client::Person {
                volume: 100.0,
                muted: false,
                pan: [1.0, 1.0],
            }
        }

        fn pings(&self) -> Vec<u16> {
            Vec::new()
        }

        fn devices(&self) -> BoxFuture<'static, crate::rpc_client::Devices> {
            Box::pin(async { crate::rpc_client::Devices::default() })
        }

        fn changes(&self) -> futures_util::stream::BoxStream<'static, ()> {
            Box::pin(futures_util::stream::pending())
        }

        fn authorize(&self, _: String) -> BoxFuture<'static, Result<String, String>> {
            Box::pin(async { Err("not in this test".into()) })
        }

        fn ask(&self, ask: crate::rpc_client::Ask) -> BoxFuture<'static, Result<(), String>> {
            if let crate::rpc_client::Ask::Certified { client, .. } = ask {
                self.0.lock().unwrap().push(client);
            }
            Box::pin(async { Ok(()) })
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn another_listener_numbers_its_clients_apart() {
        use tokio::net::UnixStream;

        let (_snapshots, snapshots) = online();
        let host = Arc::new(Host::fixture(Api::anonymous().unwrap(), snapshots));
        let asks = Arc::new(Asks::default());
        let _ = host.application.set(asks.clone());
        let (_share, shown) = watch::channel(false);
        let directories = [directory(), directory()];
        let mut listeners = Vec::new();
        for directory in &directories {
            let socket = Socket::bind(directory.path()).await.unwrap();
            let path = socket.path.clone();
            let (host, shown) = (host.clone(), shown.clone());
            let listener = tokio::spawn(async move {
                let (activity, _shown) = watch::channel(None);
                serve(socket, host, shown, &activity).await;
            });
            let mut app = UnixStream::connect(path).await.unwrap();
            let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
            write(&mut app, 0, &handshake).await.unwrap();
            assert_eq!(answer(&mut app).await["evt"], "READY");
            let certify = json!({"cmd":"SET_CERTIFIED_DEVICES","nonce":"1","args":{"devices":[]}});
            write(&mut app, 1, &serde_json::to_vec(&certify).unwrap())
                .await
                .unwrap();
            assert!(answer(&mut app).await["evt"].is_null());
            listeners.push(listener);
        }
        let clients = asks.0.lock().unwrap().clone();
        assert_eq!(clients.len(), 2);
        assert_ne!(clients[0], clients[1]);
        for listener in listeners {
            listener.abort();
        }
    }
}
