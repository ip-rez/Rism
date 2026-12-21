// Subtle native Android haptics (with safe web fallback, never blocks UI).
import { api, inTauri } from "../lib/api";
import { isReducedMotion, resolveMotion } from "../lib/store";
import { useApp } from "../lib/store";

export type HapticStyle = "light" | "success" | "warning" | "error";

export function haptic(style: HapticStyle = "light"): void {
  const pref = useApp.getState().settings?.appearance.motion;
  if (pref && isReducedMotion(resolveMotion(pref))) return;
  if (inTauri) {
    void api.mobileVibrateHaptic(style).catch(() => undefined);
    return;
  }
  try {
    const ms = style === "error" ? [30, 40, 45] : style === "success" ? [14, 36, 20] : 10;
    navigator.vibrate?.(ms);
  } catch {
    /* ignore */
  }
}
