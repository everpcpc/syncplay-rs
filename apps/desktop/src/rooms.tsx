import { Clipboard, View, Text, Scroll, signal, computed } from "nsh";
import {
  duration,
  Avatar,
  Welcome,
  Icon,
  entrance,
  Action,
  Field,
  Label,
  Pick,
  displayRoom,
  row,
  muted,
  title,
  panel,
} from "./ui";
import {
  config,
  page,
  user,
  currentRoom,
  t,
  run,
  users,
  rooms,
  notice,
  connecting,
  joinDraft,
  connect,
  settings,
  features,
  address,
  fail,
} from "./session";

export function Join() {
  const server = () => joinDraft.server() ?? address(config().server);
  const name = () => joinDraft.name() ?? user().username;
  const room = () => joinDraft.room() ?? displayRoom(user().default_room);
  const { password } = joinDraft;
  const servers = () => [config().server, ...config().recent_servers];
  const saved = () => servers().find((s) => address(s) === server())?.saved;
  const options = computed(() =>
    [...new Set([...servers().map(address), ...config().public_servers.map((s) => s.address)])].map(
      (value) => ({ value, title: value }),
    ),
  );
  const changeServer = (value: string) => {
    joinDraft.server.set(value);
    password.set(undefined);
  };
  function join() {
    if (!name().trim()) {
      notice.set(t("conn.username_required"));
      return;
    }
    const original = user().default_room;
    void connect({
      op: "connect",
      username: name(),
      address: server(),
      room: room() === displayRoom(original) ? original : room(),
      password: password(),
    });
  }
  return (
    <Welcome title={t("conn.title")} subtitle={t("conn.subtitle")}>
      <Label text={t("conn.address_label")}>
        <View class={row}>
          <View class="flex-1">
            <Field id="address" icon="server" value={server()} change={changeServer} submit={join} />
          </View>
          <View class="w-11">
            <Pick compact items={options()} value={server()} change={changeServer} />
          </View>
        </View>
      </Label>
      <Label text={t("conn.username_label")}>
        <Field
          id="username"
          icon="user-round"
          value={name()}
          change={joinDraft.name.set}
          placeholder={t("conn.username_ph")}
          submit={join}
        />
      </Label>
      <Label text={t("conn.room_label")}>
        <View class={row}>
          <View class="flex-1">
            <Field id="room" icon="door-open" value={room()} change={joinDraft.room.set} submit={join} />
          </View>
          {user().room_list.length > 0 && (
            <View class="w-11">
              <Pick
                compact
                value={room()}
                items={user().room_list.map((value) => ({ value, title: displayRoom(value) }))}
                change={joinDraft.room.set}
              />
            </View>
          )}
        </View>
      </Label>
      <Label text={t("conn.password_label")}>
        <Field
          masked
          id="password"
          icon="lock-keyhole"
          value={password() ?? ""}
          placeholder={password() === undefined && saved() ? "••••••••" : t("conn.password_ph")}
          change={password.set}
          submit={join}
        />
      </Label>
      <View class={row}>
        <Text class={"flex-1 " + muted} style={{ numberOfLines: 1 }}>
          {t("conn.player_using", { player: config().player.player_path })}
        </Text>
        <Action small quiet icon="settings-2" label={t("conn.change_player")} click={() => settings()} />
      </View>
      <Action
        primary
        id="connect"
        large
        icon="arrow-right"
        busy={connecting()}
        disabled={connecting()}
        label={t(connecting() ? "conn.connecting" : "common.connect")}
        click={join}
      />
    </Welcome>
  );
}
export function Users() {
  const enter = entrance(80);
  return (
    <View class={panel} style={enter}>
      <View class="flex-row items-center border-b border-border px-4 py-3 gap-2">
        <Icon name="users" />
        <Text class={"flex-1 " + title} style={{ numberOfLines: 1 }}>
          {displayRoom(currentRoom())}
        </Text>
        <Action
          small
          id="rooms"
          icon="door-open"
          hint={t("rooms.connect_title")}
          click={() => page.set("rooms")}
        />
      </View>
      <Scroll class="flex-1" contentClass="p-4 gap-3">
        {users()
          .filter((u) => u.room === currentRoom())
          .map((u) => (
            <View class="flex-row items-center gap-3 py-1">
              <Avatar name={u.username} />
              {u.isController && <Icon name="crown" size={16} color="#ef9f33" />}
              <View class="flex-1 gap-1">
                <Text class="text-foreground font-medium" style={{ numberOfLines: 1 }}>
                  {u.username}
                  {u.username === user().username ? " · " + t("users.you") : ""}
                </Text>
                <Text class={muted} style={{ numberOfLines: 1 }}>
                  {u.file || t("root.no_file")}
                  {u.fileDuration ? " · " + duration(u.fileDuration) : ""}
                  {typeof u.fileSize === "number"
                    ? " · " + (u.fileSize / 1048576).toFixed(1) + " MB"
                    : ""}
                </Text>
              </View>
              <Text
                class={
                  u.isReady ? "text-success font-semibold text-xs" : "text-xs text-muted-foreground"
                }
              >
                {t(u.isReady ? "users.ready" : "users.not_ready")}
              </Text>
            </View>
          ))}
      </Scroll>
    </View>
  );
}
export function Rooms() {
  const enter = entrance();
  const name = signal(""),
    code = signal("");
  const list = computed(() =>
    [...new Set([...user().room_list, ...rooms(), ...users().map((u) => u.room)])].filter(Boolean),
  );
  async function join(room: string) {
    if (room.trim() && (await run({ op: "join", room }))) page.set("main");
  }
  async function copy(room: string) {
    try {
      await Clipboard.writeText(room);
      notice.set(t("rooms.copied"));
    } catch (e) {
      fail(e);
    }
  }
  return (
    <Scroll class="flex-1" contentClass="items-center">
      <View
        class="bg-background rounded-2xl border border-border p-7 gap-5"
        style={{ ...enter, width: "95%", maxWidth: 900 }}
      >
        <Text class="text-2xl font-bold text-foreground">{t("rooms.connect_title")}</Text>
        <View class={row}>
          <View class="flex-1">
            <Field
              id="room-name"
              icon="door-open"
              value={name()}
              change={name.set}
              placeholder={t("rooms.room_name_ph")}
              submit={() => join(name())}
            />
          </View>
          <Action
            icon="bookmark"
            label={t("rooms.save")}
            disabled={!name().trim()}
            click={() => run({ op: "bookmark", action: "save", room: name() })}
          />
          <Action
            primary
            id="join-room"
            icon="arrow-right"
            label={t("rooms.join")}
            disabled={!name().trim()}
            click={() => join(name())}
          />
        </View>
        {list().map((room) => (
          <View class={row + " bg-muted rounded-xl p-3"}>
            <Icon name="door-open" />
            <View class="flex-1">
              <Text class={title}>
                {displayRoom(room)} · {users().filter((u) => u.room === room).length}
              </Text>
              <Text class={muted}>
                {[
                  room === currentRoom() ? t("rooms.current") : "",
                  room === user().default_room ? t("rooms.default") : "",
                  room.startsWith("+") ? t("rooms.managed") : "",
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </Text>
            </View>
            <Action small icon="copy" hint={t("rooms.copy_code")} click={() => copy(room)} />
            <Action
              small
              label={t("rooms.make_default")}
              click={() => run({ op: "bookmark", room, action: "default" })}
            />
            <Action
              small
              icon={user().room_list.includes(room) ? "bookmark-minus" : "bookmark"}
              hint={t(user().room_list.includes(room) ? "common.remove" : "rooms.save")}
              click={() =>
                run({
                  op: "bookmark",
                  room,
                  action: user().room_list.includes(room) ? "remove" : "save",
                })
              }
            />
            <Action small primary label={t("rooms.join")} click={() => join(room)} />
          </View>
        ))}
        {features().managedRooms ? (
          <View class="border-t border-border pt-4 gap-3">
            <Text class={title}>{t("rooms.create_managed")}</Text>
            <Text class={muted}>{t("rooms.create_managed_desc")}</Text>
            <View class={row}>
              <View class="flex-1">
                <Field value={name()} change={name.set} placeholder={t("rooms.room_name_ph")} />
              </View>
              <Action
                icon="crown"
                label={t("rooms.create")}
                disabled={!name().trim()}
                click={() => run({ op: "manage", room: name() })}
              />
            </View>
            <Text class={title}>{t("rooms.auth_operator")}</Text>
            <View class={row}>
              <View class="flex-1">
                <Field
                  icon="key-round"
                  masked
                  value={code()}
                  change={code.set}
                  placeholder="AA-000-000"
                />
              </View>
              <Action
                label={t("rooms.authenticate")}
                disabled={!code()}
                click={() => {
                  void run({ op: "authenticate", password: code() });
                  code.set("");
                }}
              />
            </View>
          </View>
        ) : (
          <Text class={muted}>{t("rooms.manage_unavailable")}</Text>
        )}
      </View>
    </Scroll>
  );
}
