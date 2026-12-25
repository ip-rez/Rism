// Shared mobile UI primitives: switch, progress bar, smooth numeric tickers, file tile, empty state, completion check.

import { memo, useEffect, useRef, useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { Icon } from "../design/icons";
import type { IconName } from "../design/icons/names";
import { formatClock, formatSpeed } from "../lib/format";
import { fileVisual, type ProgressState } from "../lib/present";
import { splitFileLabel } from "./videoStore";
import { isReducedMotion, resolveMotion, useApp } from "../lib/store";
import type { DownloadItem } from "../lib/types";

export function MobileSwitch({
  checked,
  onChange,
  disabled,
  ariaLabel,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  ariaLabel: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      className={`m-switch${checked ? " is-on" : ""}`}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
    >
      <span className="m-switch__thumb" />
    </button>
  );
}

/** Whether the ticker eases from `from` to `to`, or shows `to` at once. 1.2 (bug 1): with
 *  `whole`, a whole-number step snaps — the updater's percent is shown in whole numbers, and
 *  it used to ease 13 → 14 through 13.2, 13.5 … on every frame (sixteen re-renders of a
 *  40 px text per change, several changes a second), and under an animated sheet the WebView
 *  left the old glyphs under the new ones ("13 on 14"). Without `whole` nothing changes: a
 *  card's or the nav's speed keeps its easing, whole or not (1.1's smooth speed). Pure. */
export function shouldTween(from: number, to: number, whole = false): boolean {
  if (!Number.isFinite(from) || !Number.isFinite(to)) return false;
  if (Math.abs(to - from) < 0.001) return false;
  return !(whole && Number.isInteger(from) && Number.isInteger(to));
}

/** Smooth eased numeric ticker for speed and percentage without digit jitter (tabular figures). */
/** A file's name as a person reads it (1.0, bug 10): the title, then the page id and the
 *  extension as ONE left-to-right, unbreakable piece. In a Persian line the id used to be cut
 *  at a hyphen and its brackets mirrored ("… | m4a.]KE-bpKQ["). */
export function FileNameLabel({ name }: { name: string }) {
  const { head, tail } = splitFileLabel(name);
  if (!tail) return <>{name}</>;
  return (
    <>
      {head}
      {head ? " " : ""}
      <span className="m-file-tail">{tail}</span>
    </>
  );
}

export function AnimatedNumber({
  value,
  format,
  className,
  whole,
}: {
  value: number;
  format: (n: number) => string;
  className?: string;
  /** Shown in whole numbers: a whole step is shown at once, never eased through fractions. */
  whole?: boolean;
}) {
  const motionPref = useApp((s) => s.settings?.appearance.motion);
  const reduced = motionPref ? isReducedMotion(resolveMotion(motionPref)) : false;
  const [shown, setShown] = useState(value);
  const currentRef = useRef(value);

  useEffect(() => {
    const startVal = currentRef.current;
    if (reduced || !shouldTween(startVal, value, whole)) {
      currentRef.current = value;
      setShown(value);
      return;
    }
    const delta = value - startVal;
    const startTs = performance.now();
    const duration = 260;
    let raf = 0;
    const step = (now: number) => {
      const t = Math.min(1, (now - startTs) / duration);
      const eased = 1 - Math.pow(1 - t, 3);
      const next = startVal + delta * eased;
      currentRef.current = next;
      setShown(next);
      if (t < 1) raf = requestAnimationFrame(step);
      else {
        currentRef.current = value;
        setShown(value);
      }
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [value, reduced, whole]);

  return <span className={className}>{format(shown)}</span>;
}

export function AnimatedSpeed({ bps, className }: { bps: number; className?: string }) {
  return <AnimatedNumber value={Math.max(0, bps)} format={(n) => formatSpeed(Math.round(n))} className={className} />;
}

export const MobileProgressBar = memo(function MobileProgressBar({
  fraction,
  state,
  label,
}: {
  fraction: number | null;
  state: ProgressState;
  label?: string;
}) {
  const indeterminate = (fraction == null || fraction <= 0) && state === "active";
  const clamped = fraction == null ? 0 : Math.max(0, Math.min(1, fraction));
  return (
    <div
      className={`m-bar m-bar--${state}${indeterminate ? " m-bar--indeterminate" : ""}`}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={indeterminate ? undefined : Math.round(clamped * 100)}
    >
      <div
        className="m-bar__fill"
        style={indeterminate ? undefined : { transform: `scaleX(${clamped})` }}
      >
        {state === "active" && !indeterminate ? <span className="m-bar__glow" aria-hidden="true" /> : null}
      </div>
    </div>
  );
});

/** Satisfying animated checkmark draw-on + subtle glow pulse burst for completed downloads. */
export function CompletionCheck({ size = 44 }: { size?: number }) {
  return (
    <motion.span
      className="m-done-burst"
      style={{ width: size, height: size }}
      initial={{ scale: 0.72, opacity: 0 }}
      animate={{ scale: 1, opacity: 1 }}
      transition={{ type: "spring", stiffness: 420, damping: 22 }}
      aria-hidden="true"
    >
      <svg viewBox="0 0 44 44" width={size} height={size}>
        <circle className="m-done-burst__ring" cx="22" cy="22" r="19" />
        <path
          className="m-done-burst__check"
          d="M13.5 22.8 L19.4 28.5 L31 16.5"
          fill="none"
          stroke="currentColor"
          strokeWidth="3"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    </motion.span>
  );
}

export const MobileFileTile = memo(function MobileFileTile({
  item,
  small,
}: {
  item: Pick<DownloadItem, "fileName" | "kind" | "category" | "media">;
  small?: boolean;
}) {
  const thumb = item.media?.thumbnail;
  if (thumb) {
    const part = item.media?.section;
    const dur = part ? part.end - part.start : item.media?.duration;
    return (
      <span
        className={`m-card__tile m-card__tile--thumb${small ? " m-card__tile--sm" : ""}`}
        style={{ backgroundImage: `url("${thumb}")` }}
      >
        {dur ? (
          <span
            style={{
              position: "absolute",
              bottom: 3,
              insetInlineEnd: 3,
              padding: "1px 4px",
              borderRadius: 5,
              background: "rgb(0 0 0 / 0.72)",
              color: "#fff",
              fontSize: 9.5,
              fontWeight: 700,
            }}
            className="m-tnum"
          >
            {formatClock(dur)}
          </span>
        ) : null}
      </span>
    );
  }
  const v = fileVisual(item);
  return (
    <span
      className={`m-card__tile${small ? " m-card__tile--sm" : ""}`}
      style={{
        background: `rgb(from var(${v.tint}) r g b / 0.16)`,
        color: `var(${v.tint})`,
      }}
    >
      <Icon name={v.icon} size={small ? 19 : 22} />
    </span>
  );
});

export function MobileEmptyState({
  icon: _icon,
  title,
  description,
  actionLabel,
  actionIcon,
  onAction,
}: {
  icon: IconName;
  title: string;
  description: string;
  actionLabel?: string;
  actionIcon?: IconName;
  onAction?: () => void;
}) {
  return (
    <div className="m-empty">
      <div className="m-empty__art m-empty__art--crystal">
        <span className="m-empty__aura" aria-hidden="true" />
        <img src="/rism-logo.png" alt="Rism" className="m-empty__logo" width={76} height={76} />
      </div>
      <div className="m-empty__title">{title}</div>
      <div className="m-empty__desc">{description}</div>
      {actionLabel && onAction ? (
        <button type="button" className="m-btn m-btn--primary m-empty__cta" onClick={onAction}>
          {actionIcon ? <Icon name={actionIcon} size={18} /> : null}
          <span>{actionLabel}</span>
        </button>
      ) : null}
    </div>
  );
}

export function SectionCard({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="m-section">
      <div className="m-section__title">{title}</div>
      <div className="m-group">{children}</div>
    </div>
  );
}

export function SettingRow({
  icon,
  title,
  description,
  value,
  right,
  onClick,
  danger,
  role,
  ariaChecked,
}: {
  icon?: IconName;
  title: string;
  description?: string;
  value?: string;
  right?: ReactNode;
  onClick?: () => void;
  danger?: boolean;
  /** The row's ARIA role (e.g. "checkbox" for a selectable row); the row stays the one target. */
  role?: "checkbox" | "switch" | "radio";
  ariaChecked?: boolean;
}) {
  const inner = (
    <>
      {icon ? (
        <span
          className="m-row__icon"
          style={danger ? { background: "rgb(255 107 107 / 0.14)", color: "var(--m-danger)" } : undefined}
        >
          <Icon name={icon} size={19} />
        </span>
      ) : null}
      <span className="m-row__body">
        <span className="m-row__title" style={danger ? { color: "var(--m-danger)" } : undefined}>
          {title}
        </span>
        {description ? <span className="m-row__desc">{description}</span> : null}
      </span>
      {value ? <span className="m-row__val m-tnum">{value}</span> : null}
      {right}
    </>
  );
  if (onClick) {
    return (
      <button type="button" className="m-row" role={role} aria-checked={ariaChecked} onClick={onClick}>
        {inner}
      </button>
    );
  }
  return <div className="m-row">{inner}</div>;
}
