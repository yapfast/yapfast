// A controllable Fluxer instance, for tests that must not touch a real one.
//
// Two independent origins run at once, on any host and port, each with its own
// discovery document, its own accounts, its own Gateway and its own rate limits,
// so a test can prove that one account's failure, 429 or sign-out leaves the
// other exactly where it was.
//
// Run it with bun, as testing/fake_discord.ts runs:
//   bun testing/fake_fluxer.ts --port 8080
// It answers `GET /_control/health` once it is listening, and everything under
// `/_control/` is a test's to shape the instance with:
//   POST /_control/discovery   what the next discovery document says
//   POST /_control/users       an account to sign in as
//   POST /_control/rate-limit  make a bucket, or the whole instance, 429
//   POST /_control/gateway     dispatch an event to every identified connection
//   GET  /_control/frames      the ops clients sent over the Gateway
//   POST /_control/close       close every connection with a code
//   GET  /_control/requests    every request this instance has seen
//
// The Gateway is a WebSocket speaking Fluxer's framing: a JSON envelope with
// `op`, `d`, `s` and `t`, compressed for the connection's lifetime when the
// client asked for `compress=zstd-stream`. A frame is written in pieces when a
// test asked for fragmentation, so a client's decoder is exercised.

import zlib from "node:zlib";

type Method = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

/** One Gateway connection: its instance, the account it identified as, and
 * for a `zstd-stream` connection, its two halves of the stream. */
interface Connection {
  instance: string;
  zstd: boolean;
  account?: string;
  compress?: zlib.ZstdCompress;
  decompress?: zlib.ZstdDecompress;
}

/** A message as Fluxer sends it: ISO 8601 times, its author whole. */
interface Message {
  id: string;
  channel_id: string;
  author: { id: string; username: string; global_name: string | null };
  content: string;
  timestamp: string;
  edited_timestamp: string | null;
  attachments: unknown[];
  reactions: { emoji: { id: string | null; name: string }; count: number; me: boolean }[];
}

interface RecordedRequest {
  method: string;
  path: string;
  query: string;
  headers: Record<string, string>;
  body: string;
  account: string | null;
}

interface Bucket {
  route: string;
  remaining: number;
  reset_in_ms: number;
  global: boolean;
}

interface InstanceState {
  /** What the discovery document says. */
  discovery: Record<string, unknown>;
  /** Accounts that may sign in, by their typed identity. */
  users: Map<string, { id: string; username: string; password: string; token: string }>;
  /** Tokens that are signed in. */
  sessions: Map<string, string>;
  /** Buckets over their limit. */
  buckets: Bucket[];
  /** Every request, in order. */
  requests: RecordedRequest[];
  /** Gateway connections, with the session each identified as. */
  sockets: Set<ServerWebSocket<Connection>>;
  /** Frames of the replay buffer, by session. */
  replay: Map<string, string[]>;
  /** Whether frames are written in pieces. */
  fragment: boolean;
  /** MFA codes this instance accepts. */
  mfa: Map<string, string>;
  /** MFA tickets a password answered with, and whose token each is. */
  tickets: Map<string, string>;
  /** Each channel's messages, oldest first. */
  messages: Map<string, Message[]>;
  /** Guilds an account joined from discovery, by account. */
  joined: Map<string, string[]>;
  /** The last snowflake handed out. */
  snowflake: number;
  /** The ops clients sent over the Gateway, in order. */
  frames: number[];
  /** The last dispatch's sequence. */
  sequence?: number;
}

const instances = new Map<string, InstanceState>();

function emptyState(origin: string, name: string): InstanceState {
  return {
    discovery: {
      version: 1,
      endpoints: {
        api_public: `${origin}/api`,
        api_client: `${origin}/app-api`,
        api_transport: `${origin}/desktop-api`,
        gateway: `ws://${origin.replace(/^https?:\/\//, "")}/gateway?instance=${name}`,
        media: `${origin}/media`,
        upload_relay: `${origin}/relay`,
        static_cdn: `${origin}/static`,
        marketing: origin,
        admin: `${origin}/admin`,
        invite: `${origin}/invite`,
      },
      features: {
        registration: "invite",
        account_identity: "username_or_email",
        sso: false,
        captcha: "altcha",
        age: "declared",
        voice: true,
        gifs: true,
        stickers: true,
        premium: false,
        experiments: false,
        admin: true,
        notices: [],
      },
      limits: {
        message_length: 4000,
        attachment_count: 10,
        attachment_bytes: 8 * 1024 * 1024,
        upload_bytes: 25 * 1024 * 1024,
        username_length: 32,
        nickname_length: 32,
        guild_count: 100,
        rate_limit_retry_cap_ms: 60_000,
      },
    },
    users: new Map(),
    sessions: new Map(),
    buckets: [],
    requests: [],
    sockets: new Set(),
    replay: new Map(),
    fragment: false,
    mfa: new Map(),
    tickets: new Map(),
    messages: new Map(),
    joined: new Map(),
    snowflake: 1000,
    frames: [],
  };
}

function stateFor(name: string, origin: string): InstanceState {
  let state = instances.get(name);
  if (!state) {
    state = emptyState(origin, name);
    instances.set(name, state);
  }
  return state;
}

/** The instance a request is for, from the port it came in on. */
function instanceOf(request: Request): { name: string; state: InstanceState } {
  const url = new URL(request.url);
  const name = url.port || "0";
  return { name, state: stateFor(name, `${url.protocol}//${url.host}`) };
}

function json(value: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });
}

function record(state: InstanceState, request: Request, body: string): RecordedRequest {
  const url = new URL(request.url);
  const headers: Record<string, string> = {};
  request.headers.forEach((value, name) => {
    headers[name.toLowerCase()] = value;
  });
  const recorded: RecordedRequest = {
    method: request.method,
    path: url.pathname,
    query: url.search,
    headers,
    body,
    account: state.sessions.get(headers["authorization"] ?? "") ?? null,
  };
  state.requests.push(recorded);
  return recorded;
}

/** The bucket a request counts against, as Fluxer keys them. */
function bucketFor(state: InstanceState, path: string): Bucket | undefined {
  const route = decodeURIComponent(path);
  return state.buckets.find((bucket) => {
    if (bucket.global) return true;
    return route.includes(bucket.route);
  });
}

function rateLimited(state: InstanceState, path: string): Response | null {
  const bucket = bucketFor(state, path);
  if (!bucket) return null;
  if (bucket.remaining > 0) {
    bucket.remaining -= 1;
    return null;
  }
  return json(
    { code: "RATE_LIMITED", message: "slow down", retry_after: bucket.reset_in_ms / 1000 },
    429,
    {
      "retry-after": String(Math.ceil(bucket.reset_in_ms / 1000)),
      "x-ratelimit-global": bucket.global ? "true" : "false",
      "x-ratelimit-remaining": "0",
      "x-ratelimit-reset-after": String(bucket.reset_in_ms / 1000),
    },
  );
}

async function control(request: Request, url: URL): Promise<Response> {
  const { state } = instanceOf(request);
  switch (url.pathname) {
    case "/_control/health":
      return json({ ok: true });
    case "/_control/discovery": {
      const body = await request.json();
      state.discovery = { ...state.discovery, ...body };
      return json({ ok: true });
    }
    case "/_control/users": {
      const body = (await request.json()) as { id: string; username: string; password: string; token: string };
      state.users.set(body.username, body);
      state.users.set(body.id, body);
      // Its token is a session already, as one signed in before the fake
      // restarted.
      state.sessions.set(body.token, body.id);
      return json({ ok: true, token: body.token });
    }
    case "/_control/mfa": {
      const body = (await request.json()) as { token: string; code: string };
      state.mfa.set(body.token, body.code);
      return json({ ok: true });
    }
    case "/_control/rate-limit": {
      const body = (await request.json()) as Bucket;
      state.buckets.push({
        route: body.route ?? "",
        remaining: body.remaining ?? 0,
        reset_in_ms: body.reset_in_ms ?? 1000,
        global: body.global ?? false,
      });
      return json({ ok: true });
    }
    case "/_control/rate-limit/clear":
      state.buckets = [];
      return json({ ok: true });
    case "/_control/fragment": {
      const body = (await request.json()) as { fragment: boolean };
      state.fragment = body.fragment;
      return json({ ok: true });
    }
    case "/_control/requests":
      return json({ requests: state.requests, sessions: [...state.sessions.values()] });
    case "/_control/requests/clear":
      state.requests = [];
      return json({ ok: true });
    case "/_control/logout": {
      const body = (await request.json()) as { token: string };
      state.sessions.delete(body.token);
      return json({ ok: true });
    }
    case "/_control/gateway": {
      const body = (await request.json()) as { t: string; d: unknown; s?: number };
      const sent = dispatch(state, body.t, body.d, body.s);
      return json({ ok: true, sent });
    }
    case "/_control/frames":
      // The ops the clients sent, in order, so a test can see an identify.
      return json({ frames: state.frames });
    case "/_control/close": {
      // Closes every connection with a code, as an instance ending sessions.
      const body = (await request.json()) as { code: number };
      for (const socket of state.sockets) socket.close(body.code, "closed by the test");
      return json({ ok: true });
    }
    default:
      return json({ code: "UNKNOWN_CONTROL", message: url.pathname }, 404);
  }
}

/** Sends one dispatch to every connection that identified, as Fluxer sends
 * an account's events only to its own sessions. */
function dispatch(state: InstanceState, name: string, payload: unknown, sequence?: number): number {
  const envelope = JSON.stringify({ op: 0, t: name, d: payload, s: sequence ?? nextSequence(state) });
  let sent = 0;
  for (const socket of state.sockets) {
    if (!socket.data.account) continue;
    write(socket, envelope, state);
    sent += 1;
  }
  return sent;
}

function nextSequence(state: InstanceState): number {
  state.sequence = (state.sequence ?? 0) + 1;
  return state.sequence;
}

/** Writes a frame: through the connection's zstd stream when it asked for
 * one, else in pieces when the test asked for fragmentation. */
function write(socket: ServerWebSocket<Connection>, frame: string, state: InstanceState): void {
  const { compress } = socket.data;
  if (compress) {
    compress.write(frame);
    compress.flush();
    return;
  }
  const encoded = new TextEncoder().encode(frame);
  if (!state.fragment || encoded.length < 8) {
    socket.send(encoded);
    return;
  }
  // A frame split into two pieces, which a decoder must join.
  const cut = Math.floor(encoded.length / 2);
  socket.send(encoded.subarray(0, cut));
  socket.send(encoded.subarray(cut));
}

/** A new snowflake, larger than every one before it. */
function snowflake(state: InstanceState): string {
  state.snowflake += 1;
  return `${state.snowflake}`;
}

/** The user an account is, as a message's author names it. */
function author(id: string) {
  return { id, username: `user${id}`, global_name: `User ${id}` };
}

/** A channel's messages, made the first time it is read: one by someone else
 * and one by the account reading, a minute apart. A guild's second channel
 * has seventy, more than one page holds. */
function channelMessages(state: InstanceState, channel: string, account: string): Message[] {
  let kept = state.messages.get(channel);
  if (!kept) {
    const at = Date.parse("2026-08-31T09:14:02.000Z");
    const written = channel.endsWith("1")
      ? Array.from({ length: 70 }, (_, index) => ["99", `number ${index + 1}`])
      : [
          ["99", `first in ${channel}`],
          [account, `read by ${account}`],
        ];
    kept = written.map(([by, content], index) => ({
      id: `${100 + index}`,
      channel_id: channel,
      author: author(by),
      content,
      timestamp: new Date(at + index * 60_000).toISOString(),
      edited_timestamp: null,
      attachments: [],
      reactions: [],
    }));
    state.messages.set(channel, kept);
  }
  return kept;
}

/** The guilds an account is in. */
function guildsOf(state: InstanceState, account: string) {
  return [
    { id: "1", name: `guild of ${account}` },
    { id: "2", name: `second guild of ${account}` },
    ...(state.joined.get(account) ?? []).map((id) => ({ id, name: "Open guild" })),
  ];
}

/** The routes the API answers, by template. */
async function api(request: Request, url: URL, state: InstanceState): Promise<Response> {
  const body = request.method === "GET" ? "" : await request.text();
  const recorded = record(state, request, body);
  const limited = rateLimited(state, url.pathname);
  if (limited) return limited;

  // `@me` and an emoji's own name arrive percent-encoded; a route does not
  // care which way it was spelled.
  const path = decodeURIComponent(url.pathname).replace(/^\/api\/v1/, "");
  const method = request.method as Method;
  const token = recorded.headers["authorization"] ?? "";
  const account = state.sessions.get(token);

  if (path === "/auth/login" && method === "POST") {
    const parsed = JSON.parse(body) as { login: string; password: string };
    const user = state.users.get(parsed.login);
    if (!user || user.password !== parsed.password) {
      return json({ code: "INVALID_CREDENTIALS", message: "the name or password is wrong" }, 401);
    }
    // As Fluxer does: an account with a second factor answers with a ticket,
    // which the code is sent with.
    if (state.mfa.has(user.token)) {
      const ticket = `ticket-${user.token}`;
      state.tickets.set(ticket, user.token);
      return json({ mfa: true, ticket, totp: true, sms: false, webauthn: false });
    }
    state.sessions.set(user.token, user.id);
    return json({ token: user.token, user_id: user.id });
  }
  if (path === "/auth/login/mfa/totp" && method === "POST") {
    const parsed = JSON.parse(body) as { code: string; ticket: string };
    const owner = state.tickets.get(parsed.ticket);
    if (!owner || state.mfa.get(owner) !== parsed.code) {
      return json({ code: "INVALID_FORM_BODY", message: "invalid code" }, 400);
    }
    state.tickets.delete(parsed.ticket);
    const user = [...state.users.values()].find((u) => u.token === owner)!;
    state.sessions.set(user.token, user.id);
    return json({ token: user.token, user_id: user.id });
  }
  if (path === "/auth/logout") {
    state.sessions.delete(token);
    return new Response(null, { status: 204 });
  }
  if (!account) return json({ code: "UNAUTHORIZED", message: "no session" }, 401);
  if (path === "/users/@me") {
    return json(author(account));
  }
  if (path === "/users/@me/guilds") {
    return json(guildsOf(state, account));
  }
  if (path === "/users/@me/channels") {
    return json([]);
  }
  let match = path.match(/^\/guilds\/(\d+)\/channels$/);
  if (match) {
    const guild = match[1];
    return json([
      { id: `${guild}0`, type: 0, guild_id: guild, name: "general" },
      { id: `${guild}1`, type: 0, guild_id: guild, name: "random" },
    ]);
  }
  match = path.match(/^\/guilds\/(\d+)\/members$/);
  if (match) {
    return json([{ user: author(account), roles: [] }, { user: author("99"), roles: [] }]);
  }
  match = path.match(/^\/channels\/(\d+)\/messages\/pins$/);
  if (match) {
    const [first] = channelMessages(state, match[1], account);
    return json({ items: [{ message: first, pinned_at: first.timestamp }], has_more: false });
  }
  match = path.match(/^\/channels\/(\d+)\/messages\/(\d+)\/reactions\/([^/]+)\/@me$/);
  if (match && (method === "PUT" || method === "DELETE")) {
    const message = channelMessages(state, match[1], account).find((kept) => kept.id === match![2]);
    if (!message) return json({ code: "UNKNOWN_MESSAGE", message: "no such message" }, 404);
    const name = decodeURIComponent(match[3]);
    let reaction = message.reactions.find((kept) => kept.emoji.name === name);
    if (method === "PUT" && !reaction?.me) {
      if (!reaction) {
        reaction = { emoji: { id: null, name }, count: 0, me: false };
        message.reactions.push(reaction);
      }
      reaction.count += 1;
      reaction.me = true;
    } else if (method === "DELETE" && reaction?.me) {
      reaction.count -= 1;
      reaction.me = false;
      message.reactions = message.reactions.filter((kept) => kept.count > 0);
    }
    // The session that reacted is not told: it changed its own row.
    return new Response(null, { status: 204 });
  }
  match = path.match(/^\/channels\/(\d+)\/messages\/(\d+)\/ack$/);
  if (match && method === "POST") {
    return new Response(null, { status: 204 });
  }
  match = path.match(/^\/channels\/(\d+)\/messages\/(\d+)$/);
  if (match && (method === "PATCH" || method === "DELETE")) {
    const kept = channelMessages(state, match[1], account);
    const at = kept.findIndex((message) => message.id === match![2]);
    if (at < 0) return json({ code: "UNKNOWN_MESSAGE", message: "no such message" }, 404);
    if (method === "DELETE") {
      kept.splice(at, 1);
      dispatch(state, "MESSAGE_DELETE", { id: match[2], channel_id: match[1] });
      return new Response(null, { status: 204 });
    }
    if (kept[at].author.id !== account) {
      return json({ code: "CANNOT_EDIT_OTHER_USER_MESSAGE", message: "not yours" }, 403);
    }
    kept[at] = { ...kept[at], content: JSON.parse(body).content, edited_timestamp: new Date().toISOString() };
    dispatch(state, "MESSAGE_UPDATE", kept[at]);
    return json(kept[at]);
  }
  if (/^\/channels\/\d+\/typing$/.test(path) && method === "POST") {
    return new Response(null, { status: 204 });
  }
  match = path.match(/^\/channels\/(\d+)\/messages$/);
  if (match && method === "GET") {
    // Newest first, as Fluxer pages a channel: at most `limit`, before a
    // message when one is named.
    const limit = Math.min(Number(url.searchParams.get("limit") ?? 50), 100);
    const before = url.searchParams.get("before");
    const older = channelMessages(state, match[1], account).filter(
      (kept) => !before || BigInt(kept.id) < BigInt(before),
    );
    return json(older.reverse().slice(0, limit));
  }
  if (match && method === "POST") {
    const message: Message = {
      id: snowflake(state),
      channel_id: match[1],
      author: author(account),
      content: JSON.parse(body).content,
      timestamp: new Date().toISOString(),
      edited_timestamp: null,
      attachments: [],
      reactions: [],
    };
    channelMessages(state, match[1], account).push(message);
    dispatch(state, "MESSAGE_CREATE", message);
    return json(message);
  }
  if (path === "/search/messages" && method === "POST") {
    // As Fluxer reads a search: a scope, its context, the words, and a page
    // counted from one.
    const parsed = JSON.parse(body) as {
      context_guild_id?: string;
      context_channel_id?: string;
      content?: string;
      page?: number;
      hits_per_page?: number;
    };
    const place = parsed.context_guild_id ?? parsed.context_channel_id;
    if (!place) {
      return json({ code: "INVALID_FORM_BODY", message: "a context is required" }, 400);
    }
    const page = parsed.page ?? 1;
    const channel = parsed.context_guild_id ? `${parsed.context_guild_id}0` : place;
    const messages = Array.from({ length: 3 }, (_, at) => ({
      ...channelMessages(state, channel, account)[0],
      id: `${(page - 1) * 3 + at + 1}`,
      content: `match for ${parsed.content ?? ""} in ${place}`,
    }));
    return json({ messages, channels: [], total: 3, hits_per_page: parsed.hits_per_page ?? 25, page });
  }
  if (path === "/discovery/guilds" && method === "GET") {
    const limit = Number(url.searchParams.get("limit") ?? 24);
    if (limit > 48) return json({ code: "INVALID_FORM_BODY", message: "limit is at most 48" }, 400);
    const query = url.searchParams.get("query") ?? "";
    const guilds = [
      {
        id: "50",
        name: "Open guild",
        icon: null,
        description: "Anybody may join.",
        member_count: 12,
        online_count: 3,
      },
    ].filter((guild) => guild.name.toLowerCase().includes(query.toLowerCase()));
    return json({ guilds, total: guilds.length, category_counts: [] });
  }
  match = path.match(/^\/discovery\/guilds\/(\d+)\/join$/);
  if (match && method === "POST") {
    const joined = state.joined.get(account) ?? [];
    if (!joined.includes(match[1])) joined.push(match[1]);
    state.joined.set(account, joined);
    return new Response(null, { status: 204 });
  }
  if (path === "/gateway") {
    return json({ url: `${url.origin.replace(/^http/, "ws")}/gateway` });
  }
  return json({ code: "UNKNOWN_ROUTE", message: `${method} ${url.pathname}` }, 404);
}

/** The Gateway: Hello, then whatever a control call dispatches. */
function gateway(request: Request, name: string): Response {
  const { state } = stateFor(name, new URL(request.url).origin);
  const upgraded = server.upgrade(request, { data: { instance: name } });
  if (upgraded) return undefined as unknown as Response;
  return json({ code: "NOT_A_WEBSOCKET", message: "the Gateway is a WebSocket" }, 426);
}

const port = Number(process.argv[process.argv.indexOf("--port") + 1] ?? 0);
const server = Bun.serve<Connection>({
  port: port || undefined,
  fetch(request, serverRef) {
    const url = new URL(request.url);
    if (url.pathname.startsWith("/_control/")) return control(request, url);
    if (url.pathname === "/.well-known/fluxer") {
      const { state } = instanceOf(request);
      record(state, request, "");
      return json(state.discovery);
    }
    if (url.pathname === "/gateway") {
      const name = url.port || "0";
      const zstd = url.searchParams.get("compress") === "zstd-stream";
      const upgraded = serverRef.upgrade(request, { data: { instance: name, zstd } });
      if (upgraded) return undefined as unknown as Response;
      return json({ code: "NOT_A_WEBSOCKET" }, 426);
    }
    if (url.pathname.startsWith("/api/")) {
      const { state } = instanceOf(request);
      return api(request, url, state);
    }
    const { state } = instanceOf(request);
    record(state, request, "");
    return json({ code: "NOT_FOUND", message: url.pathname }, 404);
  },
  websocket: {
    open(socket) {
      const state = instances.get(socket.data.instance);
      if (!state) return;
      state.sockets.add(socket);
      if (socket.data.zstd) {
        // One stream each way for the connection's life, as Fluxer's.
        const compress = zlib.createZstdCompress();
        compress.on("data", (chunk: Buffer) => socket.send(chunk));
        const decompress = zlib.createZstdDecompress();
        decompress.on("data", (chunk: Buffer) => frame(socket, chunk.toString()));
        socket.data.compress = compress;
        socket.data.decompress = decompress;
      }
      // Hello, with the interval the client heartbeats at.
      write(socket, JSON.stringify({ op: 10, d: { heartbeat_interval: 41_250 } }), state);
    },
    message(socket, message) {
      const bytes = typeof message === "string" ? Buffer.from(message) : Buffer.from(message);
      if (socket.data.decompress) {
        socket.data.decompress.write(bytes);
        return;
      }
      frame(socket, bytes.toString());
    },
    close(socket) {
      instances.get(socket.data.instance)?.sockets.delete(socket);
      socket.data.compress?.end();
      socket.data.decompress?.end();
    },
  },
});

/** What one client frame does. */
function frame(socket: ServerWebSocket<Connection>, text: string): void {
  const state = instances.get(socket.data.instance);
  if (!state) return;
  const frame = JSON.parse(text) as {
    op: number;
    d?: { token?: string; session_id?: string; seq?: number };
  };
  state.frames.push(frame.op);
  if (frame.op === 1) {
    // A heartbeat is acknowledged at once, as the instance must.
    write(socket, JSON.stringify({ op: 11 }), state);
    return;
  }
  if (frame.op === 2) {
    const token = frame.d?.token ?? "";
    const account = state.sessions.get(token);
    if (!account) {
      // Fluxer closes a connection whose token it refuses.
      socket.close(4004, "Authentication failed");
      return;
    }
    socket.data.account = account;
    write(
      socket,
      JSON.stringify({
        op: 0,
        t: "READY",
        s: nextSequence(state),
        d: {
          session_id: `session-${account}`,
          user: author(account),
          guilds: guildsOf(state, account).map((guild) => ({
            ...guild,
            channels: [{ id: `${guild.id}0`, type: 0, guild_id: guild.id, name: "general" }],
          })),
          private_channels: [],
        },
      }),
      state,
    );
    return;
  }
  if (frame.op === 6) {
    // A resume replays what the session has not acknowledged, then says so.
    const session = frame.d?.session_id ?? "";
    const account = [...state.sessions.entries()].find(([token]) => token === frame.d?.token)?.[1];
    if (!account) {
      socket.close(4004, "Authentication failed");
      return;
    }
    socket.data.account = account;
    for (const buffered of state.replay.get(session) ?? []) {
      write(socket, buffered, state);
    }
    write(
      socket,
      JSON.stringify({ op: 0, t: "RESUMED", s: nextSequence(state), d: { session_id: session } }),
      state,
    );
  }
}

console.error(`fake Fluxer listening on ${server.url}`);
