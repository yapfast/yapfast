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
//   POST /_control/gateway     dispatch an event to every connection
//   GET  /_control/requests    every request this instance has seen
//
// The Gateway is a WebSocket speaking Fluxer's framing: a JSON envelope with
// `op`, `d`, `s` and `t`, compressed for the connection's lifetime when the
// client asked for `compress=zstd-stream`. A frame is written in pieces when a
// test asked for fragmentation, so a client's decoder is exercised.

type Method = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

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
  sockets: Set<ServerWebSocket<{ instance: string }>>;
  /** Frames of the replay buffer, by session. */
  replay: Map<string, string[]>;
  /** Whether frames are written in pieces. */
  fragment: boolean;
  /** MFA codes this instance accepts. */
  mfa: Map<string, string>;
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
      dispatch(state, body.t, body.d, body.s);
      return json({ ok: true, sent: state.sockets.size });
    }
    default:
      return json({ code: "UNKNOWN_CONTROL", message: url.pathname }, 404);
  }
}

/** Sends one dispatch to a connection, or to all of them when `session` is none. */
function dispatch(state: InstanceState, name: string, payload: unknown, sequence?: number): void {
  const envelope = JSON.stringify({ op: 0, t: name, d: payload, s: sequence ?? nextSequence(state) });
  state.connections = (state.connections ?? 0) + 1;
  for (const socket of state.sockets) {
    write(socket, envelope, state);
  }
}

function nextSequence(state: InstanceState & { connections?: number }): number {
  state.sequence = (state.sequence ?? 0) + 1;
  return state.sequence;
}

/** Writes a frame, in pieces when the test asked for fragmentation. */
function write(socket: ServerWebSocket<{ instance: string }>, frame: string, state: InstanceState): void {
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
    const parsed = JSON.parse(body) as { login: string; password: string; mfa_code?: string };
    const user = state.users.get(parsed.login);
    if (!user || user.password !== parsed.password) {
      return json({ code: "INVALID_CREDENTIALS", message: "the name or password is wrong" }, 401);
    }
    const code = state.mfa.get(user.token);
    if (code && parsed.mfa_code !== code) {
      return json({ code: "MFA_REQUIRED", message: "a code is needed" }, 401);
    }
    state.sessions.set(user.token, user.id);
    return json({ token: user.token, user: { id: user.id, username: user.username } });
  }
  if (path === "/auth/logout") {
    state.sessions.delete(token);
    return json({});
  }
  if (path === "/users/@me") {
    if (!account) return json({ code: "UNAUTHORIZED", message: "no session" }, 401);
    return json({ id: account, username: `user ${account}` });
  }
  if (path === "/users/@me/guilds") {
    if (!account) return json({ code: "UNAUTHORIZED", message: "no session" }, 401);
    return json([
      { id: "1", name: `guild of ${account}` },
      { id: "2", name: `second guild of ${account}` },
    ]);
  }
  if (path === "/channels/10/messages" && method === "GET") {
    return json([{ id: "100", channel_id: "10", content: `read by ${account ?? "nobody"}` }]);
  }
  if (path === "/channels/10/messages" && method === "POST") {
    return json({ id: "101", channel_id: "10", content: JSON.parse(body).content });
  }
  if (path === "/search/messages" && method === "POST") {
    if (!account) return json({ code: "UNAUTHORIZED", message: "no session" }, 401);
    // A search reads a guild's messages for a term; the fake answers with the
    // term it was given, so a test can tell whether the term arrived.
    const parsed = JSON.parse(body) as { guild_id?: string; content?: string; offset?: number };
    if (!parsed.guild_id) {
      return json({ code: "INVALID_FORM_BODY", message: "guild_id is required" }, 400);
    }
    const offset = parsed.offset ?? 0;
    const found = Array.from({ length: 3 }, (_, at) => ({
      id: `${offset + at + 1}`,
      channel_id: "10",
      content: `match for ${parsed.content ?? ""} in ${parsed.guild_id}`,
    }));
    return json(found);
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
const server = Bun.serve<{ instance: string }>({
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
      const upgraded = serverRef.upgrade(request, { data: { instance: name } });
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
      // Hello, with the interval the client heartbeats at.
      write(socket, JSON.stringify({ op: 10, d: { heartbeat_interval: 41_250 } }), state);
    },
    message(socket, message) {
      const state = instances.get(socket.data.instance);
      if (!state) return;
      const frame = JSON.parse(new TextDecoder().decode(message as Uint8Array)) as {
        op: number;
        d?: { token?: string; session_id?: string; seq?: number };
      };
      if (frame.op === 1) {
        // A heartbeat is acknowledged at once, as the instance must.
        write(socket, JSON.stringify({ op: 11 }), state);
        return;
      }
      if (frame.op === 2) {
        const token = frame.d?.token ?? "";
        const account = state.sessions.get(token);
        if (!account) {
          write(socket, JSON.stringify({ op: 9, d: false }), state);
          return;
        }
        write(
          socket,
          JSON.stringify({
            op: 0,
            t: "READY",
            s: nextSequence(state),
            d: {
              session_id: `session-${account}`,
              user: { id: account, username: `user ${account}` },
              guilds: [{ id: "1", name: `guild of ${account}`, channels: [{ id: "10", type: 0, guild_id: "1" }] }],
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
        for (const buffered of state.replay.get(session) ?? []) {
          write(socket, buffered, state);
        }
        write(
          socket,
          JSON.stringify({ op: 0, t: "RESUMED", s: nextSequence(state), d: { session_id: session } }),
          state,
        );
      }
    },
    close(socket) {
      instances.get(socket.data.instance)?.sockets.delete(socket);
    },
  },
});

console.error(`fake Fluxer listening on ${server.url}`);
