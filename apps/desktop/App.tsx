import { createMotion, effect, mount, reduceMotion, Text, token, View } from "nsh";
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
  displayRtt,
  syncDrift,
  tls,
  refreshing,
} from "./src/session";
import { Action, muted, Icon, motion } from "./src/ui";
import { Setup, Settings } from "./src/settings";
import { Rooms, Join } from "./src/rooms";
import { NowPlaying, Workspace } from "./src/workspace";
import { Updates, hasUpdate, startUpdateCheck } from "./src/updates";

function Main() {
  start();
  startUpdateCheck();
  const online = () => connection().connected;
  const back = () => {
    void flush();
    page.set("main");
  };
  const drift = () => {
    const d = syncDrift();
    if (!d) return "";
    return d.inSync
      ? t("root.in_sync")
      : t(d.seconds > 0 ? "root.ahead" : "root.behind", { n: Math.abs(d.seconds).toFixed(1) });
  };
  // Animate the latency number whenever the smoothed value steps to a new one.
  const pingMotion = createMotion();
  let previousRtt: number | null = null;
  effect(() => {
    const value = displayRtt();
    if (value != null && previousRtt != null && value !== previousRtt && !reduceMotion()) {
      void pingMotion.play({
        keyframes: { opacity: [0.3, 1], translateY: [4, 0] },
        duration: 240,
        easing: "easeOut",
      });
    }
    previousRtt = value;
  });
  // Notices float above the content and auto-dismiss so they never shift layout.
  effect(() => {
    const message = notice();
    if (!message) return;
    const timer = setTimeout(() => {
      if (notice() === message) notice.set("");
    }, 4500);
    return () => clearTimeout(timer);
  });
  return (
    <View class={"flex-1 bg-muted" + motion()}>
      <View class="flex-row items-center px-4 py-1 gap-1.5 bg-background border-b border-border">
        {online() && page() === "main" ? (
          <NowPlaying />
        ) : (
          <View class="flex-1 flex-row items-center">
            {page() !== "main" && page() !== "setup" && (
              <Action small id="back" icon="arrow-left" hint={t("common.back")} click={back} />
            )}
          </View>
        )}
        {online() && page() === "main" && (
          <Action
            small
            icon={user().show_playlist ? "panel-right-close" : "panel-right-open"}
            hint={t(user().show_playlist ? "root.hide_playlist" : "root.show_playlist")}
            click={() => patch("show_playlist", !user().show_playlist)}
          />
        )}
        <Action
          small
          id="theme"
          icon={user().theme === "dark" ? "sun" : "moon"}
          hint={t(user().theme === "dark" ? "root.theme_light" : "root.theme_dark")}
          click={() => patch("theme", user().theme === "dark" ? "light" : "dark")}
        />
        <Action
          small
          id="settings"
          icon="settings-2"
          hint={t("settings.title")}
          selected={page() === "settings"}
          click={() => (page() === "settings" ? back() : settings())}
        />
        {online() && (
          <Action
            small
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
      <View class="flex-1 p-3">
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
      <View class="flex-row items-center gap-3 px-4 py-1 bg-background border-t border-border">
        <View class={"rounded-full h-2 w-2 " + (online() ? "bg-success" : "bg-slate-400")} />
        <Text class={muted} style={{ numberOfLines: 1 }}>
          {online() ? connection().server : t("common.not_connected")}
        </Text>
        {online() && (
          <Icon
            name={tls() === "enabled" ? "shield-check" : "shield-off"}
            size={15}
            color={tls() === "enabled" ? token("success") : undefined}
          />
        )}
        {online() && (
          <View class="flex-row items-center gap-1" style={{ width: 68 }}>
            <Icon name="signal" size={15} />
            <Text class={muted} style={{ ...pingMotion.style, numberOfLines: 1 }}>
              {displayRtt() == null ? "–" : displayRtt() + " ms"}
            </Text>
          </View>
        )}
        {online() && (
          <View style={{ width: 92 }}>
            <Text class={muted} style={{ numberOfLines: 1 }}>
              {drift()}
            </Text>
          </View>
        )}
        <View class="flex-1" />
        {refreshing() && <Text class={muted}>{t("root.indexing")}</Text>}
        <Text class={muted}>v{boot.version}</Text>
        {hasUpdate() && <Updates />}
      </View>
      {notice() !== "" && (
        <View
          class="absolute left-0 right-0 items-center"
          style={{ top: 46, pointerEvents: "box-none" }}
        >
          <View
            class="flex-row items-center gap-2 bg-accent border border-border rounded-xl pl-3 pr-1.5 py-1.5"
            style={{ maxWidth: 560, boxShadow: "0 8px 24px rgba(15,18,40,0.16)" }}
          >
            <Icon name="info" size={16} />
            <Text
              class="text-accent-foreground text-sm"
              style={{ flexShrink: 1, numberOfLines: 2 }}
            >
              {notice()}
            </Text>
            <Action small icon="x" hint={t("common.close")} click={() => notice.set("")} />
          </View>
        </View>
      )}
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
