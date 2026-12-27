// Run with SYNCPLAY_EPHEMERAL=1 nsh test App.tsx < tests/session.js
// Requires a local Syncplay server at 127.0.0.1:18998 and mpv.
await app.setViewport(1140, 760);
await app.press("id:start");
await app.clear("id:address");
await app.type("id:address", "127.0.0.1:18998");
await app.type("id:username", "TestDesk");
await app.press("id:settings");
await app.press("id:back");
await app.press("id:connect");
await app.waitFor("id:ready");
await app.press("id:rooms");
await app.type("id:room-name", "Cinema");
await app.press("id:join-room");
await app.waitUntil(() => app.texts().includes("Cinema"));
await app.press("id:ready");
await app.type("id:chat", "syncplay smoke");
await app.keyboard.press("Enter");
await app.waitUntil(() => app.texts().includes("syncplay smoke"));
await app.press("id:disconnect");
await app.waitFor("id:connect");
