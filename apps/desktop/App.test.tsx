import { expect, open, test } from "nsh/test";

test("preserves the connection form and saves settings across navigation", async () => {
  const app = await open("./App.tsx", { width: 1140, height: 760, platform: "macos" });
  await app.waitFor("id:start");
  await app.press("id:start");
  await app.waitFor("id:username");
  await app.type("id:username", "Alice");
  await app.clear("id:address");
  await app.type("id:address", "127.0.0.1:18998");
  await app.press("id:settings");
  await app.press("id:tab-sync");
  await app.clear("id:seek_threshold_rewind");
  await app.type("id:seek_threshold_rewind", "9");
  for (const tab of ["chat", "appearance", "general", "player", "sync"]) {
    await app.press("id:tab-" + tab);
  }
  expect(app.value("id:seek_threshold_rewind")).toBe("9");
  // Manual update checks live in General settings, not on the main screen.
  await app.press("id:tab-general");
  expect(app.texts()).toContain("Check for updates");
  await app.press("id:back");
  await app.press("id:theme");
  await app.waitFor("id:connect");
  expect(app.value("id:username")).toBe("Alice");
  expect(app.value("id:address")).toBe("127.0.0.1:18998");
  // The window title already carries the app name; the main screen omits the
  // brand header and the update button to save space.
  expect(app.texts()).not.toContain("Syncplay");
  expect(app.texts()).not.toContain("Check for updates");
  await app.setViewport(800, 570);
  await app.waitUntil(() => app.layout("id:connect")?.clipped === false);
  expect(app.layout("id:address")?.clipped).toBe(false);
  expect(app.accessibility("id:settings")?.label).toBeTruthy();
});

test("server dropdown stays readable and Escape leaves settings", async () => {
  const app = await open("./App.tsx", { width: 1140, height: 760, platform: "macos" });
  await app.waitFor("id:theme");
  if (app.shows("id:start")) await app.press("id:start");
  await app.waitFor("id:address-list");
  await app.wait(200);
  const trigger = app.layout("id:address-list")!;
  expect(trigger.width).toBeLessThan(40);
  await app.press("id:address-list");
  await app.waitFor("text:syncplay.pl:8995");
  const option = app.layout("text:syncplay.pl:8995")!;
  // The popup spans the input row rather than collapsing to the chevron's width,
  // opening below the field and lining up with its right edge (17px row inset).
  expect(option.width).toBeGreaterThan(200);
  expect(option.height).toBeLessThan(40);
  expect(option.y).toBeGreaterThan(trigger.y + trigger.height);
  expect(Math.abs(option.x + option.width + 17 - (trigger.x + trigger.width))).toBeLessThan(2);
  await app.press("text:syncplay.pl:8995");
  expect(app.value("id:address")).toBe("syncplay.pl:8995");

  // Escape closes an open dropdown in Settings first, without leaving Settings.
  await app.press("id:settings");
  await app.press("id:tab-general");
  await app.wait(200);
  const lang = app.layout("role:combobox >> nth=0")!;
  await app.press("role:combobox >> nth=0");
  await app.waitFor("text:Français");
  // The list opens below its trigger instead of covering it.
  expect(app.layout("text:English >> nth=1")!.y).toBeGreaterThan(lang.y + lang.height);
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.texts().includes("Français"));
  expect(app.shows("id:tab-general")).toBe(true);

  // Escape while editing a setting flushes pending edits and leaves Settings.
  await app.press("id:tab-sync");
  await app.clear("id:seek_threshold_rewind");
  await app.type("id:seek_threshold_rewind", "6.5");
  await app.keyboard.press("escape");
  await app.waitFor("id:connect");
  await app.press("id:settings");
  await app.press("id:tab-sync");
  expect(app.value("id:seek_threshold_rewind")).toBe("6.5");
});
