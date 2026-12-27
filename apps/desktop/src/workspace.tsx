import panorama from "../assets/panorama.jpg";
import {
  createMotion,
  Image,
  token,
  reduceMotion,
  Text,
  View,
  Scroll,
  List,
  signal,
  effect,
  computed,
  type ListRef,
} from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { Action, Avatar, Icon, Field, duration, muted, panel, entrance, motion, title } from "./ui";
import {
  chatDraft,
  indexTime,
  request,
  playlist,
  settings,
  patch,
  paths,
  t,
  run,
  user,
  player,
  messages,
  config,
  later,
  fail,
  self,
} from "./session";
import { Users } from "./rooms";

function Chat() {
  const enter = entrance(45);
  const changeFilter = createMotion();
  const filter = signal("all"),
    draft = chatDraft,
    unread = signal(false);
  const chat = computed(() =>
    messages().filter(
      (m) => filter() === "all" || (m.messageType === "system") === (filter() === "events"),
    ),
  );
  let list: ListRef | undefined,
    atEnd = true;
  function bottom(animated = false) {
    atEnd = true;
    unread.set(false);
    list?.scrollToEnd({ animated: animated && !reduceMotion() });
  }

  async function send() {
    const text = draft();
    if (!text.trim() || !user().chat_input_enabled) return;
    draft.set("");
    bottom();
    if (!(await run({ op: "chat", text })) && !draft()) draft.set(text);
  }
  return (
    <View class={panel} style={enter}>
      <View class="flex-row gap-1 items-center px-4 py-3 border-b border-border">
        <Icon name="message-circle" size={19} />
        <View class="w-1" />
        {["all", "chat", "events"].map((f) => (
          <Action
            small
            label={t("chat.filter_" + f)}
            quiet
            selected={filter() === f}
            click={() => {
              atEnd = true;
              if (filter() !== f)
                void changeFilter.play({
                  keyframes: { opacity: [0.45, 1], translateY: [4, 0] },
                  duration: 165,
                  easing: "easeOut",
                });
              filter.set(f);
              bottom();
            }}
          />
        ))}
      </View>
      <List
        class="flex-1"
        style={changeFilter.style}
        each={chat()}
        ref={(node) => (list = node)}
        initialScrollAtEnd
        estimatedItemSize={47}
        onScroll={(e) => {
          atEnd = e.contentSize.height - e.offset.y - e.size.height < 32;
          if (atEnd) unread.set(false);
        }}
        onContentSizeChange={() => {
          if (atEnd) bottom();
          else unread.set(true);
        }}
        empty={<Text class="text-muted-foreground p-5">{t("chat.empty_" + filter())}</Text>}
      >
        {(m) => (
          <View class="px-5 py-2">
            {m().username ? (
              <View class="flex-row gap-3">
                <Avatar name={m().username!} />
                <View class="flex-1 items-start gap-1.5" selectable>
                  <View class="flex-row items-center gap-2">
                    <Text
                      class="text-foreground text-sm font-semibold"
                      style={{ numberOfLines: 1, flexShrink: 1 }}
                    >
                      {m().username}
                    </Text>
                    <Text class="text-muted-foreground text-xs">
                      {new Date(m().timestamp).toTimeString().slice(0, 5)}
                    </Text>
                  </View>
                  <View
                    class={
                      "rounded-2xl rounded-tl-sm px-4 py-2.5 " +
                      (m().username === user().username ? "bg-accent" : "bg-muted")
                    }
                    style={{ maxWidth: "100%" }}
                  >
                    <Text class="text-foreground text-sm" style={{ lineHeight: 21 }}>
                      {m().message}
                    </Text>
                  </View>
                </View>
              </View>
            ) : (
              <View class="flex-row gap-3" selectable>
                <Text class="text-xs text-muted-foreground pt-0.5">
                  {new Date(m().timestamp).toTimeString().slice(0, 5)}
                </Text>
                <Text
                  class={
                    "flex-1 text-sm " +
                    (m().messageType === "error" ? "text-destructive" : "text-muted-foreground")
                  }
                >
                  {m().message}
                </Text>
              </View>
            )}
          </View>
        )}
      </List>
      {unread() && (
        <Action label={t("chat.new_messages")} icon="arrow-down" click={() => bottom(true)} />
      )}
      <View class="flex-row items-center gap-2 p-4">
        <View class="flex-1">
          <Field
            id="chat"
            disabled={!user().chat_input_enabled}
            placeholder={t(user().chat_input_enabled ? "chat.placeholder" : "chat.input_disabled")}
            value={draft()}
            change={draft.set}
            submit={send}
          />
        </View>
        <Action
          primary
          icon="send-horizontal"
          hint={t("chat.send")}
          disabled={!draft().trim() || !user().chat_input_enabled}
          click={send}
        />
      </View>
    </View>
  );
}
function Queue() {
  const enter = entrance(110);
  const compact = signal(false);
  const items = () => playlist().items;
  const available = signal<{ items: string[]; rows: boolean[] }>({ items: [], rows: [] });
  const missing = (i: number) => available().items === items() && available().rows[i] === false;
  const target = signal<number | null>(null);
  let revision = 0;
  effect(() => {
    const files = items(),
      ticket = ++revision;
    indexTime();
    config().player.media_directories;
    if (!files.length) return;
    void request<boolean[]>({ op: "check", items: files })
      .then((result) => {
        if (ticket === revision && files === items()) available.set({ items: files, rows: result });
      })
      .catch(fail);
  });
  const edit = (action: string, file?: string) => run({ op: "playlist", action, file });
  const selecting = signal(false);
  async function add(source: "media" | string[]) {
    if (selecting()) return;
    selecting.set(true);
    try {
      for (const path of await paths(source)) await edit("add", path);
    } finally {
      selecting.set(false);
    }
  }
  function move(from: number, to: number) {
    const next = items().slice();
    if (!Number.isInteger(from) || from < 0 || from >= next.length || from === to) return;
    const [item] = next.splice(from, 1);
    next.splice(to, 0, item);
    void run({ op: "playlist", action: "reorder", items: next });
  }
  return (
    <View
      testID="queue"
      onLayout={(e) => compact.set(e.bounds.size.height < 230)}
      style={enter}
      class={panel}
      onFileDrop={(e) => add(e.uris)}
    >
      <View
        class={
          "flex-row items-center gap-1 px-4 border-b border-border " + (compact() ? "py-1" : "py-3")
        }
      >
        <Icon name="list-video" size={20} />
        <View class="w-0.5" />
        <Text class={"flex-1 " + title}>{t("playlist.title", { count: items().length })}</Text>
        <Action
          small
          icon="refresh-cw"
          hint={t("playlist.scan_menu", { time: indexTime() })}
          click={() => run({ op: "refresh" })}
        />
        <Action
          small
          icon="folder-open"
          hint={t("playlist.media_dirs_title")}
          click={() => settings()}
        />
        <Action
          small
          primary
          disabled={selecting()}
          icon="plus"
          hint={t("playlist.add_file")}
          click={() => add("media")}
        />
      </View>
      <Scroll class="flex-1" contentClass="p-2 gap-1">
        {items().length === 0 && (
          <View class={compact() ? "items-center gap-1" : "items-center p-3 gap-2"}>
            {!compact() && (
              <View class="rounded-2xl bg-accent p-3">
                <Icon name="film" color={token("accent-foreground")} size={24} />
              </View>
            )}
            <Text class={title}>{t("playlist.empty")}</Text>
            <Text class={muted + " text-center"}>{t("playlist.empty_hint")}</Text>
          </View>
        )}
        {items().map((file, i) => (
          <View
            class={
              "flex-row gap-1 items-center rounded-xl py-1.5 px-2 hover:bg-muted " +
              motion() +
              " " +
              (target() === i
                ? "border border-primary"
                : playlist().current_index === i
                  ? "bg-accent"
                  : "")
            }
            testID={"item-" + i}
            dragValue={i}
            onDragOver={() => target.set(i)}
            onDragLeave={() => target.set(null)}
            onDrop={(e) => {
              target.set(null);
              move(Number(e.value), i);
            }}
          >
            <Icon name="grip-vertical" size={15} />
            <Icon
              name={playlist().current_index === i ? "audio-lines" : "file-video-camera"}
              color={token(playlist().current_index === i ? "accent-foreground" : "muted-foreground")}
              size={17}
            />
            <View class="flex-1 p-1" onPress={() => edit("select", String(i))}>
              <Text
                style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }}
                class={missing(i) ? "text-amber-600 text-sm" : "text-foreground text-sm"}
              >
                {file}
              </Text>
              {missing(i) && <Text class={muted}>{t("playlist.unavailable")}</Text>}
            </View>
            <Action small icon="x" hint={t("common.remove")} click={() => edit("remove", String(i))} />
          </View>
        ))}
      </Scroll>
      <View
        class={
          "flex-row items-center px-2 gap-1 border-t border-border " + (compact() ? "py-1" : "py-2")
        }
      >
        <Action
          small
          icon="skip-back"
          hint={t("playlist.previous")}
          disabled={!items().length}
          click={() => edit("previous")}
        />
        <Action
          small
          icon="skip-forward"
          hint={t("playlist.next")}
          disabled={!items().length}
          click={() => edit("next")}
        />
        <Action
          small
          icon="repeat"
          selected={user().loop_at_end_of_playlist}
          hint={t(user().loop_at_end_of_playlist ? "playlist.loop_on" : "playlist.loop_off")}
          click={() => patch("loop_at_end_of_playlist", !user().loop_at_end_of_playlist)}
        />
        <Action
          small
          icon="repeat-1"
          selected={user().loop_single_files}
          hint={t(user().loop_single_files ? "playlist.loop_file_on" : "playlist.loop_file_off")}
          click={() => patch("loop_single_files", !user().loop_single_files)}
        />
        <View class="flex-1" />
        <Action
          small
          icon="trash-2"
          hint={t("playlist.menu_clear")}
          disabled={!items().length}
          click={() => edit("clear")}
        />
      </View>
    </View>
  );
}
export function Workspace() {
  const width = signal(user().side_column_width ?? 364),
    height = signal(user().side_panel_primary_size ?? 190);
  const enter = entrance();
  const progress = () =>
    player().duration ? Math.max(0, Math.min(1, (player().position ?? 0) / player().duration!)) : 0;
  return (
    <View class="flex-1 gap-4">
      <View
        class="flex-row items-center gap-4 rounded-2xl overflow-hidden px-6 py-4"
        style={{ ...enter, backgroundColor: "#171537" }}
      >
        <Image src={panorama} class="absolute inset-0 w-full h-full" style={{ objectFit: "cover" }} />
        <View class="bg-white/15 rounded-2xl w-12 h-12 items-center justify-center">
          <Icon
            name={!player().filename ? "clapperboard" : player().paused ? "pause" : "play"}
            color="#ffffff"
            size={24}
          />
        </View>
        <View class="gap-2 flex-1 items-start">
          <View class="gap-2" style={{ width: "74%", maxWidth: 510 }}>
            <Text
              style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }}
              class="text-white text-xl font-semibold"
            >
              {player().filename || t("root.no_file")}
            </Text>
            <View class="flex-row items-center gap-3">
              <Text class="text-white text-xs">{duration(player().position)}</Text>
              <View class="flex-1 bg-white/25 h-1 rounded-full overflow-hidden">
                <View
                  class="bg-white h-1 rounded-full"
                  style={{
                    transform: [{ scaleX: progress() }],
                    transformOrigin: "left center",
                    transitionProperty: "transform",
                    transitionDuration: reduceMotion() ? 0 : 240,
                    transitionTimingFunction: "linear",
                  }}
                />
              </View>
              <Text class="text-white text-xs">{duration(player().duration)}</Text>
              <Text class="text-white text-xs">{(player().speed ?? 1).toFixed(2)}×</Text>
            </View>
          </View>
        </View>
        <Action
          id="ready"
          primary={!!self()?.isReady}
          icon={self()?.isReady ? "check-check" : "check"}
          label={t(self()?.isReady ? "users.ready" : "users.not_ready")}
          click={() => run({ op: "ready", ready: !self()?.isReady })}
        />
      </View>
      <ResizablePanelGroup
        class="flex-1"
        axis="horizontal"
        handleThumbClass="w-1 h-7 rounded-full bg-border hover:bg-primary"
      >
        <ResizablePanel minSize={310}>
          <View class="flex-1 pr-2">
            <Chat />
          </View>
        </ResizablePanel>
        <ResizablePanel
          fixed
          minSize={310}
          size={width()}
          onResize={(e) => {
            width.set(e.size);
            later("width", () => patch("side_column_width", Math.round(e.size)));
          }}
        >
          <View class="flex-1 pl-2">
            <ResizablePanelGroup
              axis="vertical"
              class="flex-1"
              handleThumbClass="w-1 h-7 rounded-full bg-border hover:bg-primary"
            >
              <ResizablePanel
                minSize={138}
                size={height()}
                onResize={(e) => {
                  height.set(e.size);
                  later("height", () => patch("side_panel_primary_size", Math.round(e.size)));
                }}
              >
                <View class={user().show_playlist ? "flex-1 pb-2" : "flex-1"}>
                  <Users />
                </View>
              </ResizablePanel>
              <ResizablePanel minSize={178} visible={user().show_playlist}>
                <View class="flex-1 pt-2">
                  <Queue />
                </View>
              </ResizablePanel>
            </ResizablePanelGroup>
          </View>
        </ResizablePanel>
      </ResizablePanelGroup>
    </View>
  );
}
