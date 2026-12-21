// Downloads tab: compact single-column list, filter tabs with auto-switch on add/completion,
// category drill-down, search, pull-to-refresh, clean proportional swipe gestures (no Trash).

import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence } from "motion/react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { formatSpeed } from "../lib/format";
import { t } from "../lib/i18n";
import { canPause, canResume, matchesFilter } from "../lib/present";
import { counts, isActive, useApp } from "../lib/store";
import type { DownloadItem } from "../lib/types";
import { attempt } from "../lib/ui";
import { DownloadCard, type DownloadCardActions } from "./DownloadCard";
import { haptic } from "./haptics";
import { MobileEmptyState } from "./MobilePrimitives";
import { openDownloadedFile } from "./openFile";
import { PullToRefresh } from "./PullToRefresh";
import { type DownloadFilter, useMobileUi } from "./mobileStore";

const FILTERS: { id: DownloadFilter; label: string }[] = [
  { id: "all", label: t("All") },
  { id: "active", label: t("Active") },
  { id: "completed", label: t("Finished") },
  { id: "paused", label: t("Paused") },
  { id: "failed", label: t("Failed") },
];

export function DownloadsPage({
  onOpenDetails,
  onOpenAddUrl,
  onOpenMenuAction,
}: {
  onOpenDetails: (item: DownloadItem) => void;
  onOpenAddUrl: () => void;
  onOpenMenuAction: (action: "resumeAll" | "pauseAll" | "removeCompleted") => void;
}) {
  const itemsMap = useApp((s) => s.items);
  const progressMap = useApp((s) => s.progress);
  const categories = useApp((s) => s.categories);
  const search = useApp((s) => s.search);
  const settings = useApp((s) => s.settings);

  const filterStatus = useMobileUi((s) => s.filterStatus);
  const setFilterStatus = useMobileUi((s) => s.setFilterStatus);
  const filterCategoryId = useMobileUi((s) => s.filterCategoryId);
  const filterQueueId = useMobileUi((s) => s.filterQueueId);
  const filterLabel = useMobileUi((s) => s.filterLabel);
  const lastAddedId = useMobileUi((s) => s.lastAddedId);
  const setLastAddedId = useMobileUi((s) => s.setLastAddedId);
  const clearDrillDown = useMobileUi((s) => s.clearDrillDown);
  const openSheet = useMobileUi((s) => s.openSheet);

  const [refreshingKey, setRefreshingKey] = useState(0);
  const [highlightId, setHighlightId] = useState<string | null>(null);
  const prevActiveIdsRef = useRef<Set<string>>(new Set());
  const scrollRef = useRef<HTMLDivElement | null>(null);

  // Bug #2: Whenever a new download is added, auto-switch filter to All so the card is always visible,
  // scroll it into view, and briefly highlight it.
  useEffect(() => {
    if (!lastAddedId) return;
    if (!itemsMap[lastAddedId]) return;
    if (filterStatus !== "all") setFilterStatus("all");
    setHighlightId(lastAddedId);
    const scrollTimer = setTimeout(() => {
      const el = scrollRef.current?.querySelector(`[data-item-id="${lastAddedId}"]`);
      el?.scrollIntoView?.({ behavior: "smooth", block: "nearest" });
    }, 80);
    const clearTimer = setTimeout(() => {
      setHighlightId((cur) => (cur === lastAddedId ? null : cur));
      setLastAddedId(null);
    }, 2200);
    return () => {
      clearTimeout(scrollTimer);
      clearTimeout(clearTimer);
    };
  }, [lastAddedId, itemsMap, filterStatus, setFilterStatus, setLastAddedId]);

  // Bug #2: Never let a completing download vanish into an empty Active filter view.
  useEffect(() => {
    const currentActive = new Set<string>();
    let completedFromActive = false;
    for (const item of Object.values(itemsMap)) {
      if (item.trashed) continue;
      const st = progressMap[item.id]?.status ?? item.status;
      if (isActive(st)) {
        currentActive.add(item.id);
      } else if (item.status === "completed" && prevActiveIdsRef.current.has(item.id)) {
        completedFromActive = true;
      }
    }
    prevActiveIdsRef.current = currentActive;
    if (completedFromActive && filterStatus === "active") {
      setFilterStatus("all");
    }
  }, [itemsMap, progressMap, filterStatus, setFilterStatus]);

  const c = useMemo(() => counts({ items: itemsMap } as Parameters<typeof counts>[0]), [itemsMap]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const all = Object.values(itemsMap).filter((item) => !item.trashed);
    const list = all.filter((item) => {
      if (filterCategoryId && item.category !== filterCategoryId) return false;
      if (filterQueueId && item.queueId !== filterQueueId) return false;
      if (filterStatus === "active") {
        if (!matchesFilter(progressMap[item.id]?.status ?? item.status, "active")) return false;
      } else if (filterStatus === "completed") {
        if (item.status !== "completed") return false;
      } else if (filterStatus === "paused") {
        const s = progressMap[item.id]?.status ?? item.status;
        if (s !== "paused" && s !== "idle" && s !== "queued") return false;
      } else if (filterStatus === "failed") {
        if (item.status !== "failed") return false;
      }
      if (q) {
        const hay = `${item.fileName} ${item.url} ${item.description}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
    return list.sort((a, b) => {
      if (filterStatus === "all") {
        const aa = isActive(progressMap[a.id]?.status ?? a.status) ? 1 : 0;
        const bb = isActive(progressMap[b.id]?.status ?? b.status) ? 1 : 0;
        if (aa !== bb) return bb - aa;
      }
      if (filterQueueId) return a.position - b.position;
      return b.addedAt - a.addedAt;
    });
  }, [itemsMap, progressMap, filterCategoryId, filterQueueId, filterStatus, search]);

  const cardActions: DownloadCardActions = {
    onOpenDetails: (item) => onOpenDetails(item),
    onToggleRun: (item) => {
      haptic("light");
      const s = progressMap[item.id]?.status ?? item.status;
      if (canPause(s)) {
        void attempt(api.pauseItems([item.id]), t("Could not stop downloads"));
      } else if (canResume(item.status)) {
        void attempt(api.startItems([item.id]), t("Could not start downloads"));
      }
    },
    onOpenFile: (item) => void openDownloadedFile(item),
    onDelete: (item) => {
      if (settings?.general.confirmDelete) {
        openSheet({ kind: "confirmDelete", ids: [item.id] });
      } else {
        void attempt(api.deleteItems([item.id], false, true), t("Could not delete"));
      }
    },
    onMoreActions: (item) => {
      openSheet({ kind: "cardActions", itemId: item.id });
    },
  };

  const handleRefresh = async () => {
    await useApp.getState().refreshMissing().catch(() => undefined);
    setRefreshingKey((k) => k + 1);
  };

  const filterCount = (f: DownloadFilter): number => {
    switch (f) {
      case "all":
        return c.all;
      case "active":
        return c.active;
      case "completed":
        return c.finished;
      case "paused":
        return Object.values(itemsMap).filter(
          (i) => !i.trashed && ["paused", "idle", "queued"].includes(progressMap[i.id]?.status ?? i.status),
        ).length;
      case "failed":
        return c.failed;
    }
  };

  const limiterOn = !!settings?.downloads.speedLimiterEnabled;
  const hasAnyItems = c.all > 0;

  const emptyCopy =
    search.trim()
      ? {
          title: t("No matches for “{search}”", { search: search.trim() }),
          desc: t("Search looks at file names, addresses and descriptions."),
        }
      : filterStatus === "active"
        ? {
            title: t("No active downloads"),
            desc: t("Paste a link or share one to Rism from any app."),
          }
        : filterStatus === "completed"
          ? {
              title: t("No completed downloads yet"),
              desc: t("Completed downloads appear here."),
            }
          : filterStatus === "paused"
            ? {
                title: t("No paused downloads"),
                desc: t("Paused downloads appear here."),
              }
            : filterStatus === "failed"
              ? {
                  title: t("No failed downloads"),
                  desc: t("Failed downloads appear here."),
                }
              : {
                  title: t("No downloads in this category"),
                  desc: t("Switch the status filter back to All to see every download in this view."),
                };

  return (
    <>
      {limiterOn ? (
        <div className="m-banner m-banner--warn">
          <Icon name="speed-limiter" size={18} />
          <span className="m-banner__text">
            <strong>{t("Speed limit")}</strong>
            {settings?.downloads.speedLimit ? ` · ${formatSpeed(settings.downloads.speedLimit)}` : ""}
          </span>
          <button
            type="button"
            className="m-btn m-btn--sm m-btn--ghost"
            onClick={() => onOpenMenuAction("resumeAll")}
          >
            {t("Clear")}
          </button>
        </div>
      ) : null}

      {filterCategoryId || filterQueueId ? (
        <div className="m-banner">
          <Icon name={filterQueueId ? "queue" : "tag"} size={18} />
          <span className="m-banner__text">
            <strong>{filterLabel || t("All")}</strong>
            {` · ${filtered.length}`}
          </span>
          <button type="button" className="m-btn m-btn--sm m-btn--tonal" onClick={clearDrillDown}>
            {t("Show all")}
          </button>
        </div>
      ) : null}

      <div className="m-seg-row">
        <div className="m-seg" role="tablist">
          {FILTERS.map((f) => {
            const active = filterStatus === f.id;
            const n = filterCount(f.id);
            return (
              <button
                key={f.id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`m-seg__btn${active ? " is-active" : ""}`}
                onClick={() => setFilterStatus(f.id)}
              >
                {active ? <span className="m-seg__pill" /> : null}
                <span>{f.label}</span>
                {n > 0 ? <span className="m-seg__cnt m-tnum">{n}</span> : null}
              </button>
            );
          })}
        </div>
      </div>

      {categories.length > 0 && hasAnyItems ? (
        <div className="m-chips">
          {filterCategoryId ? (
            <button type="button" className="m-chip is-active" onClick={clearDrillDown}>
              <span>{t("All")}</span>
              <Icon name="close" size={13} />
            </button>
          ) : (
            categories.map((cat) => {
              const n = c.byCategory[cat.id] ?? 0;
              if (n === 0) return null;
              return (
                <button
                  key={cat.id}
                  type="button"
                  className={`m-chip${filterCategoryId === cat.id ? " is-active" : ""}`}
                  onClick={() => useMobileUi.getState().openCategoryItems(cat, cat.name)}
                >
                  <span className="m-truncate">{cat.name}</span>
                  <span className="m-chip__n m-tnum">{n}</span>
                </button>
              );
            })
          )}
        </div>
      ) : null}

      <PullToRefresh scrollRef={scrollRef} onRefresh={handleRefresh}>
        {!hasAnyItems && filterStatus === "all" && !search.trim() ? (
          <MobileEmptyState
            icon="download"
            title={t("No downloads yet")}
            description={t("Paste a link or share one to Rism from any app.")}
            actionLabel={t("Add URL")}
            actionIcon="plus"
            onAction={onOpenAddUrl}
          />
        ) : filtered.length === 0 ? (
          <MobileEmptyState
            icon={search.trim() ? "search" : "finished"}
            title={emptyCopy.title}
            description={emptyCopy.desc}
            actionLabel={search.trim() ? t("Clear search") : filterStatus !== "all" ? t("Show all") : undefined}
            onAction={search.trim() ? () => useApp.getState().setSearch("") : filterStatus !== "all" ? () => setFilterStatus("all") : undefined}
          />
        ) : (
          <div className="m-card-list" key={refreshingKey}>
            <AnimatePresence initial={false}>
              {filtered.map((item) => (
                <DownloadCard
                  key={item.id}
                  item={item}
                  progress={progressMap[item.id]}
                  categories={categories}
                  highlighted={highlightId === item.id}
                  actions={cardActions}
                />
              ))}
            </AnimatePresence>
          </div>
        )}
      </PullToRefresh>
    </>
  );
}