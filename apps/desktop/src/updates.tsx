import { openUrl, signal } from "nsh";
import { checkForUpdate, downloadUpdate, installAndRestart, type AppUpdate } from "nsh/updater";
import { Action } from "./ui";
import { fail, notice, shutdown, t, user, boot } from "./session";

export function Updates() {
  const update = signal<AppUpdate | null>(null),
    state = signal<"idle" | "checking" | "download" | "ready" | "restart">("idle"),
    percent = signal("");
  async function check(manual: boolean) {
    state.set("checking");
    try {
      const candidate = await checkForUpdate({ locale: user().language });
      update.set(candidate);
      if (manual && !candidate) notice.set(t("notify.up_to_date"));
    } catch (error) {
      if (manual) notice.set(t("notify.update_check_failed", { error: String(error) }));
    } finally {
      state.set("idle");
    }
  }
  async function press() {
    const target = update();
    if (!target) return check(true);
    if (!target.canInstall) {
      // System installs need the matching installer, not the portable update archive.
      await openUrl("https://github.com/everpcpc/syncplay-rs/releases/latest").catch(fail);
      return;
    }
    if (state() === "ready") {
      state.set("restart");
      try {
        await shutdown();
        await installAndRestart();
      } catch (e) {
        state.set("ready");
        fail(e);
      }
      return;
    }
    state.set("download");
    percent.set("");
    try {
      await downloadUpdate(({ received, total }) => {
        if (total) percent.set(" " + Math.floor((100 * received) / total) + "%");
      });
      state.set("ready");
    } catch (e) {
      state.set("idle");
      fail(e);
    }
  }
  if (boot.persistent && user().check_for_updates_automatically !== false) void check(false);
  const label = () => {
    switch (state()) {
      case "checking":
        return t("root.checking_updates");
      case "download":
        return t("root.updating") + percent();
      case "ready":
      case "restart":
        return t("root.restart");
      default:
        return update()
          ? (update()?.canInstall ? t("root.download_install") : "") + " v" + update()?.version
          : t("root.check_updates");
    }
  };
  return (
    <Action
      small
      quiet
      icon={
        update() && !update()?.canInstall
          ? "external-link"
          : state() === "idle" && !update()
            ? "cloud-download"
            : "download"
      }
      label={label()}
      disabled={!["idle", "ready"].includes(state())}
      click={press}
    />
  );
}
