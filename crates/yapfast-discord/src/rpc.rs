//! Discord RPC over local IPC, for games and tools using discord-rpc/arRPC.
//! Protocol: https://docs.discord.food/topics/rpc#ipc-transport.
//! Only local Rich Presence is exposed; account/voice control needs OAuth2
//! and is deliberately unsupported here.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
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

use crate::{
    api::Api,
    service::{Snapshot, Status},
};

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

enum Update {
    Activity(Option<Arc<Value>>),
    Images(Arc<Value>),
}

pub(crate) fn start(
    api: Arc<Api>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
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
                    serve(socket, api, snapshots, &activity).await;
                    activity.send_replace(None);
                    return;
                }
                Err(error) => tracing::warn!(
                    directory = %directory.display(),
                    error = %format_args!("{error:#}"),
                    "Discord RPC could not bind"
                ),
            }
        }
        // Keep the sender alive without work until the service drops its
        // receiver. No retry timer or extra thread when RPC is disabled.
        activity.closed().await;
    });
    receiver
}

async fn serve(
    mut socket: Socket,
    api: Arc<Api>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
    activity: &watch::Sender<Option<Arc<Value>>>,
) {
    let (updates, mut incoming) = mpsc::channel(MAX_CLIENTS);
    let mut clients = JoinSet::new();
    let mut connected = HashSet::new();
    let mut next = 0_u64;
    let mut active = Vec::<(u64, Arc<Value>)>::new();
    loop {
        let removed = tokio::select! {
            biased;
            () = activity.closed() => break,
            Some(done) = clients.join_next(), if !clients.is_empty() => done.ok(),
            accepted = socket.accept(), if clients.len() < MAX_CLIENTS => {
                let Ok(stream) = accepted else {
                    // Out of descriptors, say: wait rather than end RPC for good.
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                };
                next += 1;
                let id = next;
                connected.insert(id);
                let api = api.clone();
                let snapshots = snapshots.clone();
                let updates = updates.clone();
                clients.spawn(async move {
                    if let Err(error) = connection(stream, api, snapshots, updates, id).await {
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
    api: Arc<Api>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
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
        snapshots.borrow().status == Status::Online,
        "Discord is not connected"
    );
    let application = tokio::time::timeout(WAIT, api.rpc_application(&client)).await??;
    let name = application["name"]
        .as_str()
        .context("RPC application has no name")?
        .to_owned();
    drop(application);
    let user = {
        let snapshot = snapshots.borrow();
        ensure!(
            snapshot.status == Status::Online,
            "Discord is not connected"
        );
        json!({"id": snapshot.user_id, "username": snapshot.account.as_ref().map(|a| a.name.as_str()),
            "discriminator": "0", "avatar": null, "bot": false})
    };
    send(&mut stream, json!({"cmd":"DISPATCH", "evt":"READY", "nonce":null,
        "data":{"v":1,"config":{"cdn_host":"cdn.discordapp.com","api_endpoint":"//discord.com/api","environment":"production"},"user":user}})).await?;
    let mut assets = None;
    let mut images = Assets::new();
    let (mut input, mut output) = tokio::io::split(stream);
    let mut loading: Option<BoxFuture<'_, LoadedImages>> = None;
    loop {
        let (opcode, payload) = tokio::select! {
            received = packets.read(&mut input) => received?,
            Some(LoadedImages { base, pictures, named, external }) = async {
                Some(loading.as_mut()?.as_mut().await)
            }, if loading.is_some() => {
                loading = None;
                if let Some(named) = named {
                    assets = Some(named);
                }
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
        // Yapfast sends no events, but games treat a refused subscription as an error.
        if matches!(cmd, "SUBSCRIBE" | "UNSUBSCRIBE") {
            send(
                &mut output,
                json!({"cmd":cmd,"nonce":nonce,"evt":null,"data":{"evt":packet["evt"]}}),
            )
            .await?;
            continue;
        }
        if cmd != "SET_ACTIVITY" {
            send(
                &mut output,
                json!({"cmd":cmd,"nonce":nonce,"evt":"ERROR",
                "data":{"code":4002,"message":"Only SET_ACTIVITY is supported"}}),
            )
            .await?;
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
            normalize(activity, &client, &name, assets.as_ref(), &images)
                .map(|value| Some(Arc::new(value)))
        })();
        match result {
            Ok(value) => {
                // Dropping the old future cancels its HTTP work and discards any late result.
                loading = None;
                updates.send((id, Update::Activity(value.clone()))).await?;
                send(
                    &mut output,
                    json!({"cmd":cmd,"nonce":nonce,"evt":null,"data":value}),
                )
                .await?;
                if let Some(base) = value {
                    let pictures = packet["args"]["activity"]["assets"].take();
                    let (named, addresses) = missing_images(&pictures, assets.as_ref(), &images);
                    if named || !addresses.is_empty() {
                        loading = Some(Box::pin(load_images(
                            &api, &client, base, pictures, named, addresses,
                        )));
                    }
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
    base: Arc<Value>,
    pictures: Value,
    named: Option<Assets>,
    external: Option<Assets>,
}

async fn load_images(
    api: &Api,
    client: &str,
    base: Arc<Value>,
    pictures: Value,
    named: bool,
    addresses: Vec<String>,
) -> LoadedImages {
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
        base,
        pictures,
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
    use {std::os::unix::fs::PermissionsExt, tokio::net::UnixListener};

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn directory() -> tempfile::TempDir {
        // Keep the full socket path below Darwin's sockaddr_un limit.
        tempfile::Builder::new()
            .prefix("yapfast-rpc")
            .tempdir_in("/tmp")
            .unwrap()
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
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                let body = if request.starts_with(b"POST /applications/22/external-assets ") {
                    // Drain the request before replying so closing the socket
                    // cannot reset the connection with unread data.
                    let length = std::str::from_utf8(&request)
                        .unwrap()
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .unwrap()
                        .1
                        .trim()
                        .parse()
                        .unwrap();
                    let mut payload = vec![0; length];
                    stream.read_exact(&mut payload).await.unwrap();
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
        let server = tokio::spawn(connection(served, Arc::new(api), snapshots, updates, 1));

        let handshake = serde_json::to_vec(&json!({"v":1,"client_id":"22"})).unwrap();
        write(&mut app, 0, &handshake).await.unwrap();
        let (_, ready) = read(&mut app).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ready).unwrap()["evt"],
            "READY"
        );
        for cmd in ["SUBSCRIBE", "UNSUBSCRIBE"] {
            let request = json!({"cmd":cmd,"nonce":cmd,"evt":"ACTIVITY_JOIN","args":{}});
            write(&mut app, 1, &serde_json::to_vec(&request).unwrap())
                .await
                .unwrap();
            let (_, payload) = read(&mut app).await.unwrap();
            let answer: Value = serde_json::from_slice(&payload).unwrap();
            assert_eq!(answer["nonce"], cmd);
            assert!(answer["evt"].is_null(), "{answer}");
            assert_eq!(answer["data"]["evt"], "ACTIVITY_JOIN");
        }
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
}
