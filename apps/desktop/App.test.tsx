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
  await app.press("id:back");
  await app.press("id:theme");
  await app.waitFor("id:connect");
  expect(app.value("id:username")).toBe("Alice");
  expect(app.value("id:address")).toBe("127.0.0.1:18998");
  expect(app.texts()).toContain("Syncplay");
  await app.setViewport(800, 570);
  await app.waitUntil(() => app.layout("id:connect")?.clipped === false);
  expect(app.layout("id:address")?.clipped).toBe(false);
  expect(app.accessibility("id:settings")?.label).toBeTruthy();
});
