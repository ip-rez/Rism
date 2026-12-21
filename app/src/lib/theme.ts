// Theme mode: what is selected, what the phone says, and what gets rendered. Pure logic, so the
// contract Rez found on his phone (2026-12-21) is unit-tested: an explicit Light is light even when
// the phone is dark; only System follows the phone.

export type ThemePref = "system" | "dark" | "light";
export type ResolvedTheme = "dark" | "light";

/** `phoneDark` = Android's uiMode night (matchMedia prefers-color-scheme). An explicit choice
 *  wins over it; only "system" follows. */
export function resolveTheme(pref: ThemePref | undefined, phoneDark = systemPrefersDark()): ResolvedTheme {
  if (pref === "dark" || pref === "light") return pref;
  return phoneDark ? "dark" : "light";
}

export function systemPrefersDark(): boolean {
  return typeof window !== "undefined" && !!window.matchMedia?.("(prefers-color-scheme: dark)").matches;
}

/** What the Settings label says: the selected option, in words. Never the resolved value: with
 *  System selected on a dark phone the label used to read "Dark" while the pill said "System". */
export function themeLabel(pref: ThemePref | undefined, _phoneDark = systemPrefersDark()): ThemePref {
  // `_phoneDark` is deliberately unused: the label never depends on the phone.
  return pref === "dark" || pref === "light" ? pref : "system";
}

/**
 * Runs `apply` (which changes `data-theme`) with every CSS transition and animation off, and
 * turns them back on only after the browser has painted the new palette once. Without this each
 * element animates from the old colours on its own schedule, and a frame shows white pills on a
 * dark page (the flash in Rez's recording). Transitions only, never animations: switching
 * `animation: none` off again would restart every spinner and one-shot check draw.
 */
export function themeSwitchIsAtomic(root: HTMLElement, apply: () => void, flushed: () => void): void {
  root.classList.add("theme-switching");
  try {
    apply();
    // Force a style/layout pass under the no-transition rule, so the palette lands in one frame.
    void root.offsetWidth;
    flushed();
  } finally {
    // Restore transitions only after the new palette has been PAINTED once. A rAF callback runs
    // before its frame's paint, so removing on the first rAF would let that very first frame
    // tween; the second rAF is after it.
    requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("theme-switching")));
  }
}
