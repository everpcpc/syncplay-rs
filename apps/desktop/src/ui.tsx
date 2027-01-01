import dusk from "../assets/dusk.jpg";
import { createMotion, Scroll, Image, Text, View, signal, reduceMotion, token, type JSX } from "nsh";
import { Button, Input, Select, Tooltip } from "nsh/base";
import { icons, type IconName } from "./icons";

export const row = "flex-row items-center gap-2";
export const panel = "flex-1 bg-background rounded-2xl border border-border overflow-hidden";
export const muted = "text-muted-foreground text-sm";
export const title = "text-foreground text-base font-semibold";
export const motion = () => (reduceMotion() ? "" : " transition duration-150 ease-out");
export function entrance(delay = 0) {
  return createMotion({
    enter: {
      keyframes: { opacity: [0, 1], translateY: [12, 0] },
      duration: 270,
      delay,
      easing: [0.18, 0.8, 0.27, 1],
    },
  }).style;
}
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
            "absolute bottom-0 right-0 w-3 h-3 rounded-full border-2 border-background " +
            (p.ready ? "bg-success" : "bg-slate-400")
          }
        />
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
function NightSky() {
  // Animate only the tiny highlights, leaving the backdrop and form at rest.
  return (
    <View class="absolute inset-0" style={{ pointerEvents: "none" }}>
      {[
        [16, 14],
        [48, 8],
        [73, 18],
        [36, 28],
        [89, 10],
      ].map(([x, y], i) => {
        const glint = createMotion({
          enter: {
            keyframes: { opacity: [0.15, 0.94, 0.15], scale: [0.7, 1.15, 0.7] },
            duration: 680 + i * 55,
            delay: i * 75,
            easing: "easeInOut",
          },
        });
        return (
          <View
            class="absolute items-center justify-center w-3 h-3"
            style={{ ...glint.style, left: `${x}%`, top: `${y}%` }}
          >
            <View class="absolute bg-white rounded-full" style={{ width: 1, height: 7 }} />
            <View class="absolute bg-white rounded-full" style={{ width: 6, height: 1 }} />
          </View>
        );
      })}
    </View>
  );
}
export function Welcome(p: { title: string; subtitle: string; children?: JSX.Element }) {
  const compact = signal(false);
  const enter = entrance();
  const reveal = entrance(65);
  return (
    <View
      class="flex-1 items-center justify-center"
      onLayout={(e) => compact.set(e.bounds.size.height < 540)}
    >
      <View
        class="flex-row bg-background border border-border rounded-3xl overflow-hidden"
        style={{
          ...enter,
          width: "96%",
          maxWidth: 932,
          height: compact() ? "100%" : "96%",
          maxHeight: 592,
          boxShadow: "0 12px 38px rgba(28,27,80,0.09)",
        }}
      >
        <View class="flex-1 overflow-hidden justify-end" style={{ backgroundColor: "#10132f" }}>
          <Image src={dusk} class="absolute inset-0 w-full h-full" style={{ objectFit: "cover" }} />
          {!reduceMotion() && <NightSky />}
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
          <View class={compact() ? "gap-2" : "gap-4"} style={reveal}>
            {p.children}
          </View>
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
  submit?: () => void;
  blur?: () => void;
  disabled?: boolean;
}) {
  const composing = signal(false);
  return (
    <View
      class={
        "flex-row items-center gap-2 px-3 rounded-xl border bg-background border-input focus-within:border-primary" +
        motion()
      }
    >
      {p.icon && <Icon name={p.icon} size={17} />}
      <Input
        testID={p.id}
        class={
          "flex-1 text-sm text-foreground placeholder:text-muted-foreground " +
          (p.multi ? "h-20 py-2" : "h-10")
        }
        value={p.value}
        readonly={p.disabled}
        masked={p.masked}
        placeholder={p.placeholder}
        multiline={p.multi}
        autoCorrect={false}
        onCompositionChange={(e) => composing.set(e.composing)}
        onChange={(e) => p.change(e.value)}
        onBlur={p.blur}
        onSubmit={() => {
          if (!composing()) p.submit?.();
        }}
      />
    </View>
  );
}
export type Choice = { value: string; title: string };
export function Pick(p: {
  icon?: IconName;
  items: Choice[];
  value: string;
  compact?: boolean;
  change: (s: string) => unknown;
  id?: string;
}) {
  return (
    <Select
      testID={p.id}
      items={p.items}
      value={p.value}
      onChange={(e) => {
        if (e.value != null) p.change(e.value);
      }}
      popupClass="bg-background p-1 border border-border rounded-xl"
      itemClass="text-foreground px-3 py-2 rounded-md hover:bg-muted selected:bg-muted"
      trigger={
        <View
          class={
            "flex-row items-center justify-center gap-2 rounded-xl border border-input bg-background px-3 hover:bg-muted" +
            motion()
          }
          style={{ height: 42 }}
        >
          {p.icon && <Icon name={p.icon} size={17} />}
          {!p.compact && (
            <Text style={{ numberOfLines: 1 }} class="flex-1 text-sm text-foreground">
              {p.items.find((i) => i.value === p.value)?.title ?? p.value}
            </Text>
          )}
          <Icon name="chevron-down" size={16} />
        </View>
      }
    />
  );
}
export function Toggle(p: { label: string; checked: boolean; change: (value: boolean) => unknown }) {
  return (
    <Button
      role="switch"
      accessibilityLabel={p.label}
      accessibilityState={{ checked: p.checked }}
      onPress={() => p.change(!p.checked)}
      class={"flex-row items-center gap-3 py-3 px-2 rounded-xl hover:bg-muted" + motion()}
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
