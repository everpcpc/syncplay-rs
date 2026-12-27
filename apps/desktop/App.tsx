import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import {
  start,
  quit,
  flush,
  t,
  boot,
  user,
  page,
  settings,
  notice,
  connection,
  run,
  patch,
  offset,
  rtt,
  tls,
  refreshing,
} from "./src/session";
import { Action, Brand, muted, Icon, motion } from "./src/ui";
import { Setup, Settings } from "./src/settings";
import { Rooms, Join } from "./src/rooms";
import { Workspace } from "./src/workspace";
import { Updates } from "./src/updates";

function Main() {
  start();
  const online = () => connection().connected;
  const back = () => {
    void flush();
    page.set("main");
  };
  const drift = () =>
    Math.abs(offset() ?? 0) < 0.05
      ? t("root.in_sync")
      : t(offset()! > 0 ? "root.ahead" : "root.behind", { n: Math.abs(offset()!).toFixed(2) });
  return (
    <View class={"flex-1 bg-muted" + motion()}>
      <View class="flex-row items-center px-6 py-2 gap-2 bg-background border-b border-border">
        <Brand />
        <View class="flex-1" />
        {page() !== "main" && page() !== "setup" && (
          <Action id="back" icon="arrow-left" hint={t("common.back")} click={back} />
        )}
        {online() && page() === "main" && (
          <Action
            icon={user().show_playlist ? "panel-right-close" : "panel-right-open"}
            hint={t(user().show_playlist ? "root.hide_playlist" : "root.show_playlist")}
            click={() => patch("show_playlist", !user().show_playlist)}
          />
        )}
        <Action
          id="theme"
          icon={user().theme === "dark" ? "sun" : "moon"}
          hint={t(user().theme === "dark" ? "root.theme_light" : "root.theme_dark")}
          click={() => patch("theme", user().theme === "dark" ? "light" : "dark")}
        />
        <Action
          id="settings"
          icon="settings-2"
          hint={t("settings.title")}
          selected={page() === "settings"}
          click={() => (page() === "settings" ? back() : settings())}
        />
        {online() && (
          <Action
            id="disconnect"
            danger
            icon="log-out"
            hint={t("root.disconnect_tooltip")}
            click={() => {
              back();
              void run({ op: "disconnect" });
            }}
          />
        )}
      </View>
      {notice() !== "" && (
        <View class="flex-row items-center gap-2 bg-accent px-6 py-2">
          <Icon name="info" />
          <Text class="flex-1 text-accent-foreground text-sm">{notice()}</Text>
          <Action small icon="x" hint={t("common.close")} click={() => notice.set("")} />
        </View>
      )}
      <View class="flex-1 p-4">
        {page() === "setup" ? (
          <Setup />
        ) : page() === "settings" ? (
          <Settings />
        ) : !online() ? (
          <Join />
        ) : page() === "rooms" ? (
          <Rooms />
        ) : (
          <Workspace />
        )}
      </View>
      <View class="flex-row items-center gap-3 px-6 py-1.5 bg-background border-t border-border">
        <View class={"rounded-full h-2 w-2 " + (online() ? "bg-success" : "bg-slate-400")} />
        <Text class={muted} style={{ numberOfLines: 1 }}>
          {online() ? connection().server : t("common.not_connected")}
        </Text>
        {online() && (
          <View class="flex-row gap-1.5 items-center">
            <Icon name={tls() === "enabled" ? "shield-check" : "shield-off"} size={15} />
            <Text class={muted}>TLS {tls()}</Text>
          </View>
        )}
        <View class="flex-1" />
        {refreshing() && <Text class={muted}>{t("root.indexing")}</Text>}
        {online() && rtt() != null && (
          <View class="flex-row items-center gap-1">
            <Icon name="signal" size={15} />
            <Text class={muted}>{Math.round(rtt()!)} ms</Text>
          </View>
        )}
        {online() && offset() != null && <Text class={muted}>{drift()}</Text>}
        <Text class={muted}>v{boot.version}</Text>
        <Updates />
      </View>
    </View>
  );
}
mount(() => (
  <Window
    id="main"
    title="Syncplay"
    restoreBounds
    defaultSize={{ width: user().window_width || 1140, height: user().window_height || 760 }}
    minSize={{ width: 800, height: 570 }}
    closeOnPress={false}
    onClosePress={quit}
  >
    {Main}
  </Window>
));
