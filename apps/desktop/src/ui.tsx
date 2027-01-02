import dusk from "../assets/dusk.jpg";
import { createMotion, Scroll, Image, Text, View, signal, reduceMotion, token, type JSX } from "nsh";
import { Button, Input, Select, Tooltip } from "nsh/base";
import { icons, type IconName } from "./icons";

export const row = "flex-row items-center gap-2";
export const panel = "flex-1 bg-background rounded-2xl border border-border overflow-hidden";
export const muted = "text-muted-foreground text-sm";
export const title = "text-foreground text-base font-semibold";
export const motion = () => (reduceMotion() ? "" : " transition duration-150 ease-out");
export function Icon(p: { name: IconName; size?: number; color?: string }) {
  return (
    <Image
      src={icons[p.name]}
      style={{
        width: p.size ?? 18,
        height: p.size ?? 18,
        tintColor: p.color ?? token("muted-foreground"),
        flexShrink: 0,
      }}
    />
  );
}
export function Spinner() {
  const spin = createMotion({
    enter: { keyframes: { rotate: [0, 360] }, duration: 950, easing: "linear", iterations: "infinite" },
  });
  return (
    <View style={spin.style}>
      <Icon name="loader-circle" size={17} color="white" />
    </View>
  );
}
export function Avatar(p: { name: string; ready?: boolean }) {
  const colors = ["#6759db", "#b44574", "#107c85", "#b95138", "#3d69ce"];
  return (
    <View class="w-9 h-9">
      <View
        class="w-9 h-9 rounded-full items-center justify-center"
        style={{ backgroundColor: colors[(p.name.codePointAt(0) ?? 0) % colors.length] }}
      >
        <Text class="text-sm text-white font-bold">{Array.from(p.name)[0]?.toUpperCase()}</Text>
      </View>
      {p.ready !== undefined && (
        <View
          class={
            "absolute -bottom-0.5 -right-0.5 w-4 h-4 rounded-full border-2 border-background items-center justify-center " +
            (p.ready ? "bg-success" : "bg-muted-foreground")
          }
        >
          <Icon name={p.ready ? "check" : "pause"} size={10} color={token("background")} />
        </View>
      )}
    </View>
  );
}
export function Action(p: {
  label?: string;
  icon?: IconName;
  click: () => unknown;
  primary?: boolean;
  selected?: boolean;
  busy?: boolean;
  quiet?: boolean;
  danger?: boolean;
  disabled?: boolean;
  id?: string;
  hint?: string;
  small?: boolean;
  large?: boolean;
}) {
  const color = () =>
    p.primary
      ? "#ffffff"
      : token(
          p.danger
            ? "destructive"
            : p.selected
              ? "accent-foreground"
              : p.label
                ? "foreground"
                : "muted-foreground",
        );
  return (
    <Button
      testID={p.id}
      accessibilityLabel={p.hint ?? p.label}
      disabled={p.disabled}
      tooltip={
        p.hint ? (
          <Tooltip
            placement="bottom"
            class={"px-3 py-2 rounded-lg bg-foreground" + motion()}
            startingClass="opacity-0"
          >
            <Text class="text-xs text-background">{p.hint}</Text>
          </Tooltip>
        ) : undefined
      }
      onPress={() => {
        p.click();
      }}
      class={
        "flex-row gap-2 rounded-xl items-center justify-center focus-visible:ring-2 disabled:opacity-40 " +
        (reduceMotion() ? "" : "transition duration-150 ease-out ") +
        (p.large ? "h-12 " : p.small ? "h-8 " : "h-10 ") +
        (p.label ? (p.small ? "px-3 " : "px-4 ") : p.small ? "w-8 " : "w-10 ") +
        (p.primary
          ? "bg-primary hover:opacity-90"
          : p.selected
            ? "bg-accent"
            : p.quiet || !p.label
              ? "hover:bg-muted"
              : "bg-muted hover:bg-border")
      }
    >
      {p.busy ? <Spinner /> : p.icon && <Icon name={p.icon} size={p.small ? 16 : 19} color={color()} />}
      {p.label && (
        <Text
          style={{ numberOfLines: 1, color: color(), flexShrink: 1 }}
          class={p.large ? "font-semibold text-base" : "text-sm font-medium"}
        >
          {p.label}
        </Text>
      )}
    </Button>
  );
}
export function Welcome(p: { title: string; subtitle: string; children?: JSX.Element }) {
  const compact = signal(false);
  return (
    <View
      class="flex-1 items-center justify-center"
      onLayout={(e) => compact.set(e.bounds.size.height < 540)}
    >
      <View
        class="flex-row bg-background border border-border rounded-3xl overflow-hidden"
        style={{
          width: "96%",
          maxWidth: 932,
          height: compact() ? "100%" : "96%",
          maxHeight: 592,
          boxShadow: "0 12px 38px rgba(28,27,80,0.09)",
        }}
      >
        <View class="flex-1 overflow-hidden justify-end" style={{ backgroundColor: "#10132f" }}>
          <Image src={dusk} class="absolute inset-0 w-full h-full" style={{ objectFit: "cover" }} />
          <View
            class={compact() ? "gap-2 p-6 pt-14" : "gap-2 p-8 pt-16"}
            style={{
              backgroundImage: "linear-gradient(to bottom, transparent, #10132fcc 55%, #10132f)",
            }}
          >
            <Text class={compact() ? "text-white text-2xl font-bold" : "text-white text-3xl font-bold"}>
              {p.title}
            </Text>
            <Text class="text-sm" style={{ color: "#dae0ff", lineHeight: 21 }}>
              {p.subtitle}
            </Text>
          </View>
        </View>
        <Scroll
          style={{ width: "54%" }}
          contentClass={compact() ? "grow justify-center px-6 py-3" : "grow justify-center px-9 py-7"}
        >
          <View class={compact() ? "gap-2" : "gap-4"}>{p.children}</View>
        </Scroll>
      </View>
    </View>
  );
}
export function Label(p: { text: string; children?: JSX.Element }) {
  return (
    <View class="gap-1.5">
      <Text class="text-foreground text-sm font-medium">{p.text}</Text>
      {p.children}
    </View>
  );
}
export function Field(p: {
  icon?: IconName;
  value: string;
  change: (s: string) => void;
  id?: string;
  placeholder?: string;
  masked?: boolean;
  multi?: boolean;
  small?: boolean;
  numeric?: boolean;
  submit?: () => void;
  blur?: () => void;
  disabled?: boolean;
  trailing?: JSX.Element;
}) {
  const composing = signal(false);
  const focused = signal(false);
  // On macOS, native NSTextField overlays are not repositioned mid-scroll,
  // making inputs look empty until scrolling settles. Mirror the resting value
  // with a GPU-drawn Text while unfocused so it scrolls with the field border.
  const mirror = () => !focused() && !p.multi;
  const shown = () =>
    p.value ? (p.masked ? "•".repeat(Array.from(p.value).length) : p.value) : (p.placeholder ?? "");
  return (
    <View
      class={
        "flex-row items-center gap-2 rounded-xl border bg-background border-input focus-within:border-primary " +
        (p.small ? "px-2.5 " : p.trailing ? "pl-3 pr-0 " : "px-3 ") +
        motion()
      }
    >
      {p.icon && <Icon name={p.icon} size={p.small ? 15 : 17} />}
      <View class="flex-1">
        <Input
          testID={p.id}
          class={
            "w-full text-sm text-foreground placeholder:text-muted-foreground " +
            (p.multi ? "h-20 py-2" : p.small ? "h-8" : "h-10") +
            (p.numeric ? " text-right" : "")
          }
          style={mirror() ? { color: "transparent" } : undefined}
          value={p.value}
          readonly={p.disabled}
          masked={p.masked}
          placeholder={mirror() ? undefined : p.placeholder}
          multiline={p.multi}
          autoCorrect={false}
          onFocus={() => focused.set(true)}
          onCompositionChange={(e) => composing.set(e.composing)}
          onChange={(e) => p.change(e.value)}
          onBlur={() => {
            focused.set(false);
            p.blur?.();
          }}
          onSubmit={() => {
            if (!composing()) p.submit?.();
          }}
        />
        {mirror() && (
          <View
            accessible={false}
            class="absolute inset-0 justify-center"
            style={{ pointerEvents: "none" }}
          >
            <Text
              style={{ numberOfLines: 1 }}
              class={
                "text-sm " +
                (p.numeric ? "text-right " : "") +
                (p.value ? "text-foreground" : "text-muted-foreground")
              }
            >
              {shown()}
            </Text>
          </View>
        )}
      </View>
      {p.trailing}
    </View>
  );
}
export type Choice = { value: string; title: string };
export function Pick(p: {
  icon?: IconName;
  items: Choice[];
  value: string;
  compact?: boolean;
  small?: boolean;
  popupWidth?: number;
  hint?: string;
  change: (s: string) => unknown;
  id?: string;
}) {
  return (
    <Select
      testID={p.id}
      accessibilityLabel={p.hint}
      items={p.items}
      value={p.value}
      onChange={(e) => {
        if (e.value != null) p.change(e.value);
      }}
      align={p.compact ? "end" : "start"}
      cover={false}
      offset={p.compact ? 5 : 4}
      popupClass="bg-background p-1 border border-border rounded-xl"
      popupStyle={{
        ...(p.popupWidth ? { width: p.popupWidth } : {}),
        boxShadow: "0 8px 24px rgba(15,18,40,0.16)",
      }}
      itemClass="text-foreground px-3 py-2 rounded-md hover:bg-muted selected:bg-muted"
      renderItem={(item) => (
        <Text class="text-sm text-foreground" style={{ numberOfLines: 1 }}>
          {item.title}
        </Text>
      )}
      trigger={
        p.compact ? (
          // Fill the field's inner height and reach its right border so the
          // end-aligned popup lines up with both edges of the field.
          <View class="group h-10 pr-1.5 justify-center">
            <View
              class={
                "w-7 h-7 rounded-lg items-center justify-center group-hover:bg-muted" + motion()
              }
            >
              <Icon name="chevron-down" size={16} />
            </View>
          </View>
        ) : (
          <View
            class={
              "flex-row items-center justify-center gap-2 rounded-xl border border-input bg-background hover:bg-muted " +
              (p.small ? "px-2.5" : "px-3") +
              motion()
            }
            style={{ height: p.small ? 34 : 42 }}
          >
            {p.icon && <Icon name={p.icon} size={17} />}
            <Text style={{ numberOfLines: 1 }} class="flex-1 text-sm text-foreground">
              {p.items.find((i) => i.value === p.value)?.title ?? p.value}
            </Text>
            <Icon name="chevron-down" size={16} />
          </View>
        )
      }
    />
  );
}
export function Toggle(p: {
  label: string;
  checked: boolean;
  inset?: boolean;
  change: (value: boolean) => unknown;
}) {
  return (
    <Button
      role="switch"
      accessibilityLabel={p.label}
      accessibilityState={{ checked: p.checked }}
      onPress={() => p.change(!p.checked)}
      class={
        "flex-row items-center gap-3 py-2 px-2.5 rounded-lg " +
        (p.inset ? "hover:bg-background" : "hover:bg-muted") +
        motion()
      }
    >
      <Text class="text-foreground text-sm flex-1">{p.label}</Text>
      <View
        class={"rounded-full w-10 h-6 p-0.5 " + (p.checked ? "bg-primary" : "bg-slate-400") + motion()}
      >
        <View
          class={
            "bg-white w-5 h-5 rounded-full " + (p.checked ? "translate-x-4" : "translate-x-0") + motion()
          }
        />
      </View>
    </Button>
  );
}
export const displayRoom = (s: string) => s.replace(/^\+(.+):[a-z0-9_]{12}$/i, "$1");
export function duration(sec?: number) {
  if (sec == null) return "–:––";
  const n = Math.floor(Math.max(sec, 0));
  return (
    (n >= 3600 ? Math.floor(n / 3600) + ":" : "") +
    String(Math.floor(n / 60) % 60).padStart(2, "0") +
    ":" +
    String(n % 60).padStart(2, "0")
  );
}
