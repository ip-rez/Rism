// Compact single-column Android download card: readable 2-line filename, crisp progress & stats,
// small icon action buttons, proportional swipe gestures (zero slabs visible at rest), no Trash.

import { memo } from "react";
import { motion } from "motion/react";
import { Icon } from "../design/icons";
import { formatDuration, hostOf } from "../lib/format";
import { t } from "../lib/i18n";
import {
  bytesLine,
  canPause,
  canResume,
  formatPct,
  metaLine,
  progressOf,
  statusView,
} from "../lib/present";
import { isActive, useApp } from "../lib/store";
import type { Category, DownloadItem, Progress } from "../lib/types";
import { haptic } from "./haptics";
import {
  AnimatedSpeed,
  CompletionCheck,
  FileNameLabel,
  MobileFileTile,
  MobileProgressBar,
} from "./MobilePrimitives";
import { friendlyDownloadError } from "./storageErrors";
import { SwipeableCard, swipeLabels } from "./SwipeableCard";

export interface DownloadCardActions {
  onOpenDetails: (item: DownloadItem) => void;
  onToggleRun: (item: DownloadItem) => void;
  onOpenFile: (item: DownloadItem) => void;
  onDelete: (item: DownloadItem) => void;
  onMoreActions: (item: DownloadItem) => void;
}

interface Props {
  item: DownloadItem;
  /** The item's live progress. Left out, the card reads its own entry from the store (1.3: a
   *  card re-renders on ITS ticks, not on every download's). */
  progress?: Progress;
  categories: Category[];
  highlighted?: boolean;
  actions: DownloadCardActions;
}

export const DownloadCard = memo(function DownloadCard({
  item,
  progress: progressProp,
  categories,
  highlighted,
  actions,
}: Props) {
  const ownProgress = useApp((s) => s.progress?.[item.id]);
  const progress = progressProp ?? ownProgress;
  const st = statusView(item, progress);
  const active = isActive(progress?.status ?? item.status);
  const pausable = canPause(progress?.status ?? item.status);
  const resumable = canResume(item.status);
  const completed = item.status === "completed";
  const { fraction, pct } = progressOf(item, progress);
  const speed = progress?.speed ?? 0;
  const eta = progress?.etaSecs ?? null;
  const conns = progress?.connections ?? 0;
  const host = hostOf(item.finalUrl || item.url);
  const subMeta = metaLine(item, categories);
  const swipe = swipeLabels(pausable, completed);

  const effectiveEta =
    eta != null && eta > 0
      ? eta
      : active && speed > 0 && fraction != null
        ? (() => {
            const total = progress?.size ?? item.size ?? null;
            const done = progress?.downloaded ?? item.downloaded;
            if (total && total > done) return Math.ceil((total - done) / speed);
            return null;
          })()
        : null;

  const cardStateClass = active
    ? "m-card--active"
    : completed
      ? "m-card--done"
      : item.status === "failed"
        ? "m-card--failed"
        : item.status === "paused"
          ? "m-card--paused"
          : "";

  const statusBadgeClass = active
    ? "m-status-chip--active"
    : completed
      ? "m-status-chip--done"
      : item.status === "failed"
        ? "m-status-chip--failed"
        : item.status === "paused" || item.status === "retrying"
          ? "m-status-chip--paused"
          : "";

  const handleQuickAction = () => {
    haptic("light");
    if (pausable || resumable) actions.onToggleRun(item);
    else if (completed) actions.onOpenFile(item);
  };

  const quickIcon = pausable
    ? "pause"
    : resumable
      ? "play"
      : completed
        ? "open-file"
        : "info";

  const quickClass = pausable
    ? "m-card__cta--pause"
    : resumable
      ? "m-card__cta--resume"
      : completed
        ? "m-card__cta--open"
        : "";

  const cardBody = (
    <div
      className={`m-card ${cardStateClass}${highlighted ? " m-card--highlight" : ""}`}
      data-item-id={item.id}
      onClick={() => actions.onOpenDetails(item)}
    >
      <div className="m-card__head">
        {completed ? (
          <button
            type="button"
            className="m-card__done-btn"
            aria-label={t("Open")}
            onClick={(e) => {
              e.stopPropagation();
              haptic("light");
              actions.onOpenFile(item);
            }}
          >
            <CompletionCheck size={36} />
          </button>
        ) : (
          <MobileFileTile item={item} small />
        )}
        <div className="m-card__meta">
          {/* 1.0 (bug 10): ONE direction for the whole name (`dir="auto"`), so a Persian title
              with a Latin id and ".m4a" keeps its order on both lines — a per-line direction
              broke it as "… | m4a.[KE-bpKQ]". */}
          <div className="m-card__name m-clamp2" dir="auto">
            <FileNameLabel name={item.fileName || item.url} />
          </div>
          <div className="m-card__sub">
            <span className={`m-status-chip ${statusBadgeClass}`}>
              <Icon name={st.icon} size={11} />
              <span>{st.label}</span>
            </span>
            {subMeta ? (
              <span className="m-truncate">{subMeta}</span>
            ) : host ? (
              <span className="m-truncate">{host}</span>
            ) : null}
          </div>
        </div>
        <div className="m-card__actions">
          <button
            type="button"
            className={`m-card__cta ${quickClass}`}
            aria-label={swipe.rightLabel}
            onClick={(e) => {
              e.stopPropagation();
              handleQuickAction();
            }}
          >
            <Icon name={quickIcon} size={16} />
          </button>
          <button
            type="button"
            className="m-card__cta m-card__cta--more"
            aria-label={t("More actions")}
            onClick={(e) => {
              e.stopPropagation();
              haptic("light");
              actions.onMoreActions(item);
            }}
          >
            <Icon name="more-vertical" size={16} />
          </button>
        </div>
      </div>

      <div className="m-prog-row">
        <MobileProgressBar fraction={fraction} state={st.bar} label={item.fileName} />
        <div className="m-card__stats m-tnum">
          <span className="m-truncate">{bytesLine(item, progress) || st.detail || "—"}</span>
          <span className="m-card__stats-end">
            {active && conns > 0 ? (
              <span className="m-card__stat-chip">{t("{count} conn", { count: conns })}</span>
            ) : null}
            {active && effectiveEta != null && effectiveEta > 0 ? (
              <span className="m-card__stat-chip">{formatDuration(effectiveEta)}</span>
            ) : null}
            {active && speed > 0 ? (
              <AnimatedSpeed bps={speed} className="m-card__speed m-tnum" />
            ) : pct != null ? (
              <span className="m-card__pct m-tnum">{formatPct(pct)}</span>
            ) : null}
          </span>
        </div>
      </div>

      {item.status === "failed" && item.error ? (
        <div className="m-card__err">{friendlyDownloadError(item.error)}</div>
      ) : null}
    </div>
  );

  return (
    <motion.div
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, scale: 0.96 }}
      transition={{ duration: 0.14, ease: [0.22, 1, 0.36, 1] }}
    >
      <SwipeableCard
        leftLabel={t("Delete")}
        leftIcon="delete"
        leftClass="m-swipe-act--delete"
        onLeftAction={() => {
          haptic("warning");
          actions.onDelete(item);
        }}
        rightLabel={swipe.rightLabel}
        rightIcon={swipe.rightIcon}
        rightClass={
          completed
            ? "m-swipe-act--open"
            : pausable
              ? "m-swipe-act--pause"
              : "m-swipe-act--resume"
        }
        onRightAction={() => {
          haptic("light");
          if (completed) actions.onOpenFile(item);
          else actions.onToggleRun(item);
        }}
      >
        {cardBody}
      </SwipeableCard>
    </motion.div>
  );
});
