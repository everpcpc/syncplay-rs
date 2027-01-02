import { Button } from "nsh/base";
import {
  type JSX,
  type ScrollRef,
  keymap,
  token,
  View,
  Text,
  Scroll,
  signal,
  linkedSignal,
} from "nsh";
import {
  Welcome,
  Icon,
  motion,
  Action,
  Field,
  Label,
  Pick,
  Toggle,
  row,
  muted,
  title,
  panel,
} from "./ui";
import {
  config,
  page,
  user,
  t,
  run,
  patch,
  paths,
  players,
  tab,
  later,
  flush,
  leavePage,
  refreshing,
  indexTime,
  boot,
} from "./session";
import { Updates } from "./updates";
const langs = [
  ["en", "English"],
  ["zh-CN", "简体中文"],
  ["zh-TW", "繁體中文"],
  ["ja", "日本語"],
  ["fr", "Français"],
];
function Language() {
  return (
    <Label text={t("settings.language")}>
      <Pick
        icon="languages"
        items={langs.map(([value, title]) => ({ value, title }))}
        value={user().language}
        change={(v) => patch("language", v)}
      />
    </Label>
  );
}
async function choosePlayer(source: "player" | string[]) {
  const [path] = await paths(source);
  if (path) await run({ op: "player", path });
}
function PlayerPicker() {
  const path = () => config().player.player_path;
  const entry = linkedSignal(path);
  return (
    <View class="gap-3" onFileDrop={(e) => choosePlayer(e.uris)}>
      <View class={row}>
        <Text class={"flex-1 " + title}>{t("settings.media_player")}</Text>
        <Action
          icon="refresh-cw"
          hint={t("settings.refresh_players")}
          click={() => run({ op: "detect" })}
          small
        />
      </View>
      {players().length > 0 ? (
        <Pick
          icon="monitor-play"
          value={path()}
          items={players().map((p) => ({
            value: p.path,
            title: p.name + "  ·  " + (p.version ?? p.path),
          }))}
          change={(v) => patch("player_path", v, "player")}
        />
      ) : (
        <Text class={muted}>{t("setup.install_hint")}</Text>
      )}
      <View class={row}>
        <View class="flex-1">
          <Field
            icon="folder-open"
            value={entry()}
            change={entry.set}
            placeholder={t("settings.player_path_label")}
            blur={() => {
              if (entry() !== path()) void patch("player_path", entry(), "player");
            }}
            submit={() => patch("player_path", entry(), "player")}
          />
        </View>
        <Action icon="folder-open" label={t("playlist.browse")} click={() => choosePlayer("player")} />
      </View>
    </View>
  );
}
export function Setup() {
  return (
    <Welcome title={t("setup.title")} subtitle={t("setup.subtitle")}>
      <Language />
      <PlayerPicker />
      <Action
        large
        icon="arrow-right"
        id="start"
        label={t("setup.get_started")}
        primary
        click={() => page.set("main")}
      />
    </Welcome>
  );
}
const sections: Record<string, { title?: string; keys: string[] }[]> = {
  sync: [
    {
      keys: [
        "slow_on_desync",
        "rewind_on_desync",
        "fastforward_on_desync",
        "dont_slow_down_with_me",
      ],
    },
    {
      title: "settings.section_thresholds",
      keys: [
        "seek_threshold_rewind",
        "seek_threshold_fastforward",
        "slowdown_threshold",
        "slowdown_reset_threshold",
        "slowdown_rate",
      ],
    },
    {
      title: "settings.section_playback",
      keys: [
        "ready_at_start",
        "pause_on_leave",
        "unpause_action",
        "autoplay_enabled",
        "autoplay_min_users",
        "autoplay_require_same_filenames",
      ],
    },
  ],
  chat: [
    {
      title: "settings.section_input_style",
      keys: [
        "chat_input_enabled",
        "chat_direct_input",
        "chat_input_position",
        "chat_input_font_family",
        "chat_input_relative_font_size",
        "chat_input_font_weight",
        "chat_input_font_color",
        "chat_input_font_underline",
      ],
    },
    {
      title: "settings.section_output_style",
      keys: [
        "chat_output_enabled",
        "chat_output_mode",
        "chat_output_font_family",
        "chat_output_relative_font_size",
        "chat_output_font_weight",
        "chat_output_font_underline",
        "chat_max_lines",
      ],
    },
    {
      title: "settings.section_margins",
      keys: [
        "chat_top_margin",
        "chat_left_margin",
        "chat_bottom_margin",
        "chat_move_osd",
        "chat_osd_margin",
      ],
    },
    {
      title: "settings.section_timeouts",
      keys: ["notification_timeout", "alert_timeout", "chat_timeout"],
    },
  ],
  appearance: [
    {
      keys: [
        "show_osd",
        "osd_duration",
        "show_osd_warnings",
        "show_slowdown_osd",
        "show_same_room_osd",
        "show_different_room_osd",
        "show_non_controller_osd",
        "show_duration_notification",
      ],
    },
  ],
  general: [
    {
      keys: [
        "auto_connect",
        "autosave_joins_to_list",
        "filename_privacy_mode",
        "filesize_privacy_mode",
        "check_for_updates_automatically",
        "debug",
      ],
    },
  ],
};
const labels: Record<string, string> = {
  dont_slow_down_with_me: "dont_slow_with_me",
  seek_threshold_rewind: "seek_rewind",
  seek_threshold_fastforward: "seek_fastforward",
  slowdown_reset_threshold: "slowdown_reset",
  unpause_action: "unpause_behavior",
  autoplay_require_same_filenames: "autoplay_same_names",
  chat_input_font_family: "input_font_family",
  chat_input_relative_font_size: "input_font_size",
  chat_input_font_weight: "input_font_weight",
  chat_input_font_color: "input_font_color",
  chat_input_font_underline: "underline_input",
  chat_output_font_family: "output_font_family",
  chat_output_relative_font_size: "output_font_size",
  chat_output_font_weight: "output_font_weight",
  chat_output_font_underline: "underline_output",
  chat_top_margin: "top_margin",
  chat_left_margin: "left_margin",
  chat_bottom_margin: "bottom_margin",
  chat_move_osd: "move_osd",
  chat_osd_margin: "osd_margin",
  filename_privacy_mode: "filename_privacy",
  filesize_privacy_mode: "filesize_privacy",
  autosave_joins_to_list: "autosave_rooms",
  check_for_updates_automatically: "check_updates",
};
const privacy = ["send_raw", "send_hashed", "do_not_send"];
const choices: Record<string, [string, string[]]> = {
  filename_privacy_mode: ["privacy_", privacy],
  filesize_privacy_mode: ["privacy_", privacy],
  unpause_action: ["unpause_", ["if_already_ready", "if_others_ready", "if_min_users_ready", "always"]],
  chat_input_position: ["position_", ["top", "middle", "bottom"]],
  chat_output_mode: ["chat_mode_", ["chatroom", "scrolling"]],
};
const saved = signal("");
function Section(p: { title?: string; children?: JSX.Element }) {
  return (
    <View class="gap-1.5">
      {p.title && <Text class="text-xs font-semibold text-muted-foreground px-2">{p.title}</Text>}
      <View class="bg-muted rounded-xl p-1 gap-0.5">{p.children}</View>
    </View>
  );
}
function SettingRow(p: { label: string; children?: JSX.Element }) {
  return (
    <View class="flex-row items-center justify-between gap-4 py-1.5 px-2.5" style={{ minHeight: 38 }}>
      <Text class="text-foreground text-sm flex-1" style={{ numberOfLines: 2 }}>
        {p.label}
      </Text>
      {p.children}
    </View>
  );
}
function Setting(p: { name: string }) {
  const key = p.name,
    value = () => user()[key],
    label = () => t("settings." + (labels[key] ?? key));
  const save = async (v: unknown) => saved.set((await patch(key, v)) ? "saved" : "save_failed");
  if (choices[key]) {
    const [prefix, items] = choices[key];
    return (
      <SettingRow label={label()}>
        <View style={{ width: 210 }}>
          <Pick
            small
            value={String(value())}
            items={items.map((i) => ({ value: i, title: t("settings." + prefix + i) }))}
            change={save}
          />
        </View>
      </SettingRow>
    );
  }
  if (typeof value() === "boolean" || key === "check_for_updates_automatically")
    return <Toggle inset checked={value() !== false} label={label()} change={save} />;
  const draft = signal(String(value())),
    numeric = typeof value() === "number";
  const change = (text: string) => {
    draft.set(text);
    saved.set("saving");
    later(key, async () => {
      if (numeric && (!text.trim() || !Number.isFinite(Number(text)))) {
        saved.set("save_failed");
        return;
      }
      await save(numeric ? Number(text) : text);
    });
  };
  return (
    <SettingRow label={label()}>
      <View style={{ width: numeric ? 96 : 210 }}>
        <Field small numeric={numeric} id={key} value={draft()} change={change} submit={flush} />
      </View>
    </SettingRow>
  );
}
function StringList(p: { folders: boolean }) {
  const entry = signal("");
  const list = () => (p.folders ? config().player.media_directories : user().trusted_domains);
  const write = (values: string[]) =>
    p.folders ? patch("media_directories", values, "player") : patch("trusted_domains", values);
  const add = async (values: string[]) => {
    const next = [...new Set([...list(), ...values.map((v) => v.trim()).filter(Boolean)])];
    if (next.length > list().length && (await write(next))) entry.set("");
  };
  const move = (i: number, by: number) => {
    const next = [...list()];
    next.splice(i + by, 0, ...next.splice(i, 1));
    void write(next);
  };
  return (
    <View
      class="gap-2"
      onFileDrop={(e) => {
        if (p.folders) void paths(e.uris).then(add);
      }}
    >
      <Text class={title}>
        {t(p.folders ? "playlist.media_dirs_title" : "playlist.trusted_domains_title")}
      </Text>
      <Text class={muted}>
        {t(p.folders ? "playlist.dirs_description" : "playlist.domains_description")}
      </Text>
      {!p.folders && (
        <Toggle
          label={t("playlist.only_trusted")}
          checked={user().only_switch_to_trusted_domains}
          change={(v) => patch("only_switch_to_trusted_domains", v)}
        />
      )}
      {list().map((v, i) => (
        <View class={row}>
          <Text class="flex-1 text-foreground">{v}</Text>
          {p.folders && (
            <Action
              small
              disabled={!i}
              icon="arrow-up"
              hint={t("playlist.move_up")}
              click={() => move(i, -1)}
            />
          )}
          {p.folders && (
            <Action
              small
              disabled={i === list().length - 1}
              icon="arrow-down"
              hint={t("playlist.move_down")}
              click={() => move(i, 1)}
            />
          )}
          <Action
            small
            icon="x"
            hint={t("common.remove")}
            click={() => write(list().filter((x) => x !== v))}
          />
        </View>
      ))}
      <View class={row}>
        <View class="flex-1">
          <Field value={entry()} change={entry.set} submit={() => add([entry()])} />
        </View>
        <Action icon="plus" label={t("common.add")} click={() => add([entry()])} />
        {p.folders && (
          <Action
            icon="folder-open"
            label={t("playlist.browse")}
            click={() => paths("folder").then(add)}
          />
        )}
      </View>
    </View>
  );
}
function PlayerSettings() {
  const args = signal(config().player.player_arguments.join("\n"));
  const timeout = signal(String(config().player.media_index_timeout_seconds));
  return (
    <View class="gap-5">
      <PlayerPicker />
      <Label text={t("settings.player_args_label")}>
        <Field
          multi
          value={args()}
          change={(v) => {
            args.set(v);
            later("args", () => patch("player_arguments", v.split("\n").filter(Boolean), "player"));
          }}
        />
      </Label>
      <Section>
        <Toggle
          inset
          label={t(user().shared_playlist_enabled ? "playlist.shared_on" : "playlist.shared_off")}
          checked={user().shared_playlist_enabled}
          change={(v) => patch("shared_playlist_enabled", v)}
        />
      </Section>
      <StringList folders />
      <Section>
        <SettingRow label={t("playlist.scan_timeout")}>
          <View style={{ width: 96 }}>
            <Field
              small
              numeric
              value={timeout()}
              change={(v) => {
                timeout.set(v);
                later("timeout", () => patch("media_index_timeout_seconds", Number(v), "player"));
              }}
            />
          </View>
        </SettingRow>
      </Section>
      <Action
        disabled={refreshing()}
        label={
          refreshing()
            ? t("root.indexing")
            : t("playlist.scan_menu", { time: indexTime() || t("playlist.never") })
        }
        click={() => run({ op: "refresh" })}
      />
      <StringList folders={false} />
    </View>
  );
}
export function Settings() {
  // An open Select popup and an active IME composition take Escape first.
  keymap.bind("escape", leavePage, { when: "always" });
  let scroll: ScrollRef | undefined;
  return (
    <View class={panel + " flex-row"}>
      <View class="border-r border-border px-4 py-6 gap-2" style={{ width: 212 }}>
        <Text class="text-xl pl-3 mb-4 font-bold text-foreground">{t("settings.title")}</Text>
        {(
          [
            ["player", "monitor-play"],
            ["sync", "sliders-horizontal"],
            ["chat", "message-circle"],
            ["appearance", "palette"],
            ["general", "settings-2"],
          ] as const
        ).map(([name, icon]) => (
          <Button
            accessibilityLabel={t("settings.tab_" + name)}
            testID={"tab-" + name}
            class={
              "flex-row items-center gap-3 px-3 h-11 rounded-xl focus-visible:ring-2 " +
              (tab() === name ? "bg-accent" : "hover:bg-muted") +
              motion()
            }
            onPress={() => {
              if (tab() === name) return;
              void flush();
              tab.set(name);
              scroll?.scrollTo({ y: 0, animated: false });
            }}
          >
            <Icon name={icon} color={token(tab() === name ? "accent-foreground" : "muted-foreground")} />
            <Text
              class={
                "font-medium text-sm " +
                (tab() === name ? "text-accent-foreground" : "text-muted-foreground")
              }
            >
              {t("settings.tab_" + name)}
            </Text>
          </Button>
        ))}
        <View class="flex-1" />
        <View class="flex-row gap-2 px-2 items-center">
          <Icon name={saved() === "save_failed" ? "circle-alert" : "circle-check"} size={16} />
          <Text class={muted + " flex-1"}>
            {saved() ? t("settings." + saved()) : t("settings.autosave_note")}
          </Text>
        </View>
      </View>
      <Scroll ref={(node) => (scroll = node)} class="flex-1" contentClass="items-center py-6">
        <View class="gap-4" style={{ width: "88%", maxWidth: 680 }}>
          <Text class="text-2xl font-bold text-foreground">{t("settings.tab_" + tab())}</Text>
          {tab() === "player" ? (
            <PlayerSettings />
          ) : (
            <View class="gap-4">
              {tab() === "general" && (
                <Section>
                  <SettingRow label={t("settings.language")}>
                    <View style={{ width: 210 }}>
                      <Pick
                        small
                        icon="languages"
                        items={langs.map(([value, title]) => ({ value, title }))}
                        value={user().language}
                        change={(v) => patch("language", v)}
                      />
                    </View>
                  </SettingRow>
                  <View class="flex-row items-center justify-between px-2.5 py-1">
                    <Text class={muted}>v{boot.version}</Text>
                    <Updates />
                  </View>
                </Section>
              )}
              {(sections[tab()] ?? []).map((group, index) => (
                <Section title={group.title ? t(group.title) : undefined}>
                  {tab() === "appearance" && index === 0 && (
                    <Toggle
                      inset
                      label={t("root.theme_dark")}
                      checked={user().theme === "dark"}
                      change={(v) => patch("theme", v ? "dark" : "light")}
                    />
                  )}
                  {group.keys.map((key) => (
                    <Setting name={key} />
                  ))}
                </Section>
              ))}
            </View>
          )}
        </View>
      </Scroll>
    </View>
  );
}
