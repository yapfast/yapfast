import type * as W from "./generated";
import type { Call, Post } from "./methods";

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Fields = Record<string, Json>;
export type Answer<T = Json> = "unsupported" | { ok: T } | { pending: { tag: string } }
    | { denied: { reason: string } } | { error: { message: string } };
export type Activation = { api: 2; plugin: string; state?: string };
export type Capability = typeof W.capabilities[number];
export type EventKind = keyof typeof W.eventPermissions;
export type Truncated = { truncated: true; bytes: number; text: string };
export type MessageEvent = W.MessageView;
export type Reaction = { message: string; emoji: string; key: string; person: string };
export type PersonName = { person: string; name: string };
export type Key = { code: string; key?: string; repeat: boolean };
export type Payloads = {
    message_create: MessageEvent;
    message_update: MessageEvent;
    message_delete: { id: string; message?: W.MessageView };
    reaction_add: Reaction;
    reaction_remove: Reaction;
    room_selected: W.RoomView & { start?: boolean };
    voice_state: W.VoiceView | { room: null; people: [] };
    app_focus: { focused: boolean };
    account_ready: { account: string; trusted: boolean };
    typing: { name: string };
    presence: PersonName & { presence: "online" | "idle" | "dnd" | "offline"; friend?: boolean };
    speaking: { person: string; speaking: boolean };
    member_join: PersonName;
    member_leave: { person: string };
    spotify_state: import("./methods").Song;
    startup_timing: { window_ms: number | null; ready_ms: number | null };
    relationship_add: PersonName;
    relationship_remove: PersonName & { was: "friend" | "request" };
    relationship_request: PersonName & { incoming: boolean };
    server_join: { server: string; name: string };
    server_remove: { server: string; name: string };
    group_dm_remove: { room: string; name: string };
    game_start: { name: string; started_ms: number };
    game_stop: { name: string };
    composer_change: { room: string; text: string };
    profile_open: { person: string; server?: string; large: boolean; beside_dm: boolean };
    expression_pick: { kind: "emoji" | "sticker" | "gif"; id: string; name: string; inserted: boolean; url?: string };
    media_open: { kind: "image" | "video" | "audio" | "voice"; message: string; index: number; name?: string; url?: string; width?: number; height?: number };
    message_click: { message: string; clicks: number; own: boolean; ctrl: boolean; shift: boolean; alt: boolean; meta: boolean };
    beside_change: { room: string | null; split: boolean; open: string | null };
    voice_join: PersonName & { room: string };
    voice_leave: { person: string; room: string };
    folders_change: { entries: W.RailEntry[] };
    reply_start: { room: string; message: string; author: string; author_name: string; own: boolean; ping: boolean };
    call_incoming: { room: string; caller: string; caller_name: string; group: boolean };
    privacy_change: import("./methods").Result<"privacy.state">;
    idle_change: { idle: boolean; since_ms: number | null };
    folder_toggle: { folder: string; open: boolean; servers: string[] };
    key_down: Key;
    key_up: Key;
    beside_focus: { beside: boolean; room: string | null };
    pane_fold: { pane: "sidebar" | "members"; open: boolean; pinned: boolean };
};
export type Event<K extends EventKind = EventKind> = {
    [P in K]: {
        kind: P; network: "discord" | "matrix"; at: number; own: boolean;
        room?: string; author?: string; payload: Payloads[P] | Truncated;
    }
}[K];
export type Batch = {
    events: Event[];
    results: { call: number; answer: Answer }[];
    timers?: string[];
    topics?: W.TopicEvent[];
};
export type Subjects = {
    message_pre_send: { draft: W.Draft };
    message_pre_edit: { draft: W.Draft };
    typing_pre_send: { typing: W.TypingPending };
    attachment_pre_upload: { attachment: W.AttachmentPending };
    activity_pre_publish: { activity: Json };
    link_open: { link: W.LinkPending };
    switcher_rank: { switcher: W.SwitcherPending };
    notification_pre_show: { notification: W.NotificationPending };
    toast_pre_show: { toast: W.ToastPending };
    voice_pre_leave: { voice_leave: W.VoiceLeavePending };
};
export type HookKind = keyof typeof W.hookPermissions;
export type Subject = Subjects[HookKind];
export type Hook = { [K in HookKind]: { hook: K; subject: Subjects[K] } }[HookKind];
export type Outcome = "unchanged" | { changed: Subject } | { block: { reason: string } };
export type Command = { name: string; options: Fields; room?: string };
export type Reply = "none" | { value: Json } | { notice: { text: string } } | { failed: { message: string } };
export type Input = { kind: string; action?: string; target?: string; slot?: string;
    id?: string; value?: string; subject?: string; room?: string; [key: string]: Json | undefined };
export type CodeBlock = { block: string; language?: string; text: string };
export type Span = { text: string; tone?: "plain" | "comment" | "keyword" | "string" | "number"
    | "function" | "type" | "variable" | "operator" | "punctuation" | "error" };
export type Message = Fields & { room: string; message: string; author: string; body: string };
export type Member = Fields & { room: string; server: string; member: string; name: string };
export type Person = Fields & { person: string; name: string };

// A void callback in TypeScript also accepts Promise<void>. QuickJS requires
// immediate results, so use undefined where no result is expected.
export interface Plugin {
    activate?(activation: Activation): undefined;
    deactivate?(): { state?: string } | void;
    event?(batch: Batch): undefined;
    input?(event: Input): undefined;
    hook?(question: Hook): Outcome | void;
    command?(command: Command): Reply;
    decorate?(message: Message): Fields | void;
    member_decorate?(member: Member): Fields | void;
    code_block?(code: CodeBlock): Span[] | void;
    identity?(person: Person): Fields | void;
    exports?: Record<string, (base64: string) => string | void>;
}
export type Host = { call: Call; post: Post };
export type Yapfast = Host & {
    register(plugin: Plugin): void;
    encodeUtf8(text: string): Uint8Array;
    decodeUtf8(bytes: Uint8Array, lossy?: boolean): string | undefined;
};
