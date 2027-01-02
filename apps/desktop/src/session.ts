import { batch, cleanup, setColorScheme, signal } from "nsh";
import { Application } from "nsh/desktop";
import { Syncplay } from "syncplay-native";
import { strings } from "./messages";

export type Server = { host: string; port: number; saved: boolean };
export type Config = {
  server: Server;
  recent_servers: Server[];
  public_servers: { name: string; address: string }[];
  user: {
    username: string;
    default_room: string;
    room_list: string[];
    language: string;
    theme: string;
    window_width: number | null;
    window_height: number | null;
    side_column_width: number | null;
    side_panel_primary_size: number | null;
    show_playlist: boolean;
    chat_input_enabled: boolean;
    shared_playlist_enabled: boolean;
    loop_single_files: boolean;
    loop_at_end_of_playlist: boolean;
    trusted_domains: string[];
    only_switch_to_trusted_domains: boolean;
    check_for_updates_automatically: boolean | null;
    [key: string]: string | number | boolean | null | string[];
  };
  player: {
    player_path: string;
    media_directories: string[];
    player_arguments: string[];
    media_index_timeout_seconds: number;
  };
};
type Message = { timestamp: string; username?: string; message: string; messageType: string };
type User = {
  username: string;
  room: string;
  file?: string;
  fileSize?: string | number;
  fileDuration?: number;
  isReady: boolean;
  isController: boolean;
};
type Player = {
  filename?: string;
  position?: number;
  duration?: number;
  paused?: boolean;
  speed?: number;
};
type Playlist = { items: string[]; current_index: number | null };
type Events = {
  cursor: number;
  config?: Config;
  messages?: Message[];
  users?: User[];
  rooms?: string[];
  connection?: { connected: boolean; server?: string };
  tls?: string;
  rtt?: number | null;
  offset?: number | null;
  features?: { managedRooms: boolean; persistentRooms: boolean };
  player?: Player;
  playlist?: Playlist;
  players?: { name: string; path: string; version?: string }[];
  refreshing?: boolean;
  index?: string;
};
type Startup = Events & {
  config: Config;
  firstRun: boolean;
  autoConnect: boolean;
  version: string;
  persistent: boolean;
};
export const boot: Startup = JSON.parse(Syncplay.bootstrap());
export const config = signal(boot.config);
export const connection = signal({ connected: false, server: "" });
export const players = signal<NonNullable<Events["players"]>>([]);
export const messages = signal<Message[]>([]);
export const users = signal<User[]>([]);
export const rooms = signal<string[]>([]);
export const features = signal({ managedRooms: false, persistentRooms: false });
export const player = signal<Player>({});
export const playlist = signal<Playlist>({ items: [], current_index: null });
export const refreshing = signal(false),
  indexTime = signal(""),
  tls = signal(""),
  rtt = signal<number | null>(null),
  offset = signal<number | null>(null);
// Status-bar readouts are smoothed so 1 Hz ping/offset updates neither flicker
// between labels nor shift the surrounding layout.
export const displayRtt = signal<number | null>(null),
  syncDrift = signal<{ inSync: boolean; seconds: number } | null>(null);
const IN_SYNC_ENTER_SECONDS = 0.25,
  IN_SYNC_EXIT_SECONDS = 0.4;
function smoothRtt(previous: number | null, next: number | null) {
  if (next == null) return null;
  const stepped = Math.round(next / 5) * 5;
  return previous != null && Math.abs(stepped - previous) < 5 ? previous : stepped;
}
function smoothDrift(previous: { inSync: boolean; seconds: number } | null, next: number) {
  const magnitude = Math.abs(next);
  const inSync = previous?.inSync
    ? magnitude < IN_SYNC_EXIT_SECONDS
    : magnitude < IN_SYNC_ENTER_SECONDS;
  // One decimal is plenty once outside the in-sync band and avoids 1 Hz twitching.
  const seconds = (Math.round(magnitude * 10) / 10) * (next < 0 ? -1 : 1);
  return { inSync, seconds };
}
// Keep unsent input across settings navigation. A session boundary clears it.
export const chatDraft = signal("");
export const joinDraft = {
  server: signal<string>(),
  name: signal<string>(),
  room: signal<string>(),
  password: signal<string>(),
};
export const connecting = signal(false),
  notice = signal(""),
  page = signal<"main" | "settings" | "rooms" | "setup">(boot.firstRun ? "setup" : "main");
export const tab = signal("player");
export const settings = (name = "player") => {
  tab.set(name);
  page.set("settings");
};
export function leavePage() {
  void flush();
  page.set("main");
}
export const user = () => config().user;
export const self = () => users().find((u) => u.username === user().username);
export const currentRoom = () => self()?.room || user().default_room;
export const address = (s: Server) =>
  (s.host.includes(":") ? "[" + s.host + "]" : s.host) + ":" + s.port;
export const t = (key: string, vars: Record<string, string | number> = {}) => {
  const row: Record<string, string> = strings[key as keyof typeof strings];
  return (row?.[user().language] ?? row?.en ?? key).replace(/%\{(\w+)\}/g, (_, k) =>
    String(vars[k] ?? ""),
  );
};
type Action =
  | { op: "connect"; address: string; username: string; room: string; password?: string }
  | { op: "autoConnect" | "disconnect" | "detect" | "refresh" }
  | { op: "chat"; text: string }
  | { op: "ready"; ready: boolean }
  | { op: "join" | "manage"; room: string }
  | { op: "authenticate"; password: string }
  | { op: "bookmark"; room: string; action: "save" | "default" | "remove" }
  | { op: "settings"; section: "user" | "player"; patch: Record<string, unknown> }
  | { op: "playlist"; action: string; file?: string; items?: string[] }
  | { op: "check"; items: string[] }
  | { op: "pick"; kind: "media" | "folder" | "player" }
  | { op: "paths"; uris: string[] }
  | { op: "player"; path: string };
export async function request<T = void>(action: Action): Promise<T> {
  return JSON.parse(await Syncplay.request(JSON.stringify(action)));
}
export const fail = (e: unknown) => {
  const msg = String(e);
  const key = ["playlist.set_dirs_first", "playlist.file_outside_dirs"].find((k) => msg.includes(k));
  notice.set(key ? t(key) : msg);
};
export async function run(action: Action): Promise<boolean> {
  try {
    await request(action);
    return true;
  } catch (e) {
    fail(e);
    return false;
  }
}
let connectingTimer: number | undefined;
function setConnecting(value: boolean) {
  clearTimeout(connectingTimer);
  connectingTimer = undefined;
  connecting.set(value);
  // A server that accepts TCP and then goes silent before Hello never emits a
  // status change, so cap how long the Join button stays disabled.
  if (value) connectingTimer = setTimeout(() => connecting.set(false), 15_000);
}
export async function connect(action: Extract<Action, { op: "connect" }> | { op: "autoConnect" }) {
  if (connecting() || connection().connected) return;
  setConnecting(true);
  notice.set("");
  // The request resolves once TCP is up, before TLS and the server Hello
  // finish. Keep `connecting` set until `connection-status-changed` reports the
  // outcome so the Join button cannot fire a second attempt in between.
  if (!(await run(action))) setConnecting(false);
}
export const patch = (key: string, value: unknown, section: "user" | "player" = "user") =>
  run({ op: "settings", section, patch: { [key]: value } });
export async function paths(src: string[] | "media" | "folder" | "player") {
  try {
    return await request<string[]>(
      typeof src === "string" ? { op: "pick", kind: src } : { op: "paths", uris: src },
    );
  } catch (e) {
    fail(e);
    return [];
  }
}
function accept(e: Events) {
  batch(() => {
    if (e.config) {
      config.set(e.config);
      setColorScheme(e.config.user.theme === "dark" ? "dark" : "light");
    }
    if (e.connection) {
      setConnecting(false);
      if (e.connection.connected) {
        for (const field of Object.values(joinDraft)) field.set(undefined);
      } else {
        chatDraft.set("");
      }
      connection.set({ connected: e.connection.connected, server: e.connection.server ?? "" });
      displayRtt.set(null);
      syncDrift.set(null);
    }
    if (e.players) players.set(e.players);
    if (e.messages) messages.update((old) => old.concat(e.messages!).slice(-1000));
    if (e.rooms) rooms.set(e.rooms);
    if (e.users) users.set(e.users);
    if (e.features) features.set(e.features);
    if (e.playlist) playlist.set(e.playlist);
    if (e.player) player.set(e.player);
    if (e.index) indexTime.set(e.index);
    if (e.refreshing !== undefined) refreshing.set(e.refreshing);
    if (e.tls !== undefined) tls.set(e.tls);
    if (e.rtt !== undefined) {
      rtt.set(e.rtt);
      displayRtt.set(smoothRtt(displayRtt(), e.rtt));
    }
    if (e.offset !== undefined) {
      offset.set(e.offset);
      // Keep the last readout if the player briefly reports no file (e.g. while
      // switching playlist items) instead of unmounting the label.
      if (e.offset != null) syncDrift.set(smoothDrift(syncDrift(), e.offset));
    }
  });
}
accept(boot);
const pending = new Map<string, { timer: number; save: () => Promise<unknown> }>();
export function later(key: string, save: () => Promise<unknown>) {
  const previous = pending.get(key);
  if (previous) clearTimeout(previous.timer);
  pending.set(key, {
    timer: setTimeout(() => {
      pending.delete(key);
      void save();
    }, 400),
    save,
  });
}
export async function flush() {
  const jobs = [...pending.values()];
  pending.clear();
  for (const job of jobs) clearTimeout(job.timer);
  await Promise.all(jobs.map((j) => j.save()));
}
let stopping: Promise<void> | undefined;
let quitting = false;
export function shutdown() {
  return (stopping ??= (async () => {
    await flush();
    await request({ op: "disconnect" });
  })().finally(() => {
    stopping = undefined;
  }));
}
export function quit() {
  if (quitting) return;
  quitting = true;
  void shutdown()
    .catch(fail)
    .finally(() => Application.quit());
}
// Desktop hosts can mount `Main` more than once (and hot reload remounts it)
// while module state persists. The event feed and startup auto-connect must
// stay single-shot: a second feed loop would replay every message since
// `boot.cursor`, and a second auto-connect would race the first attempt.
let started = false;
export function start() {
  Application.setQuitMode("explicit");
  cleanup(Application.on("quitRequest", quit));
  cleanup(Application.on("lastWindowClosed", quit));
  cleanup(Application.on("quit", () => (quitting ? undefined : shutdown().catch(fail))));
  if (started) return;
  started = true;
  void (async () => {
    let cursor = boot.cursor;
    for (;;) {
      const e: Events = JSON.parse(await Syncplay.next(cursor));
      cursor = e.cursor;
      accept(e);
    }
  })().catch(fail);
  void run({ op: "detect" }).then(() => {
    if (boot.autoConnect && user().username.trim()) {
      page.set("main");
      void connect({ op: "autoConnect" });
    }
  });
}
