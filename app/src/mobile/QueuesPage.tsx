// Queues tab: start/stop queues, inspect progress, create/edit/delete queues.

import { useState } from "react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { formatBytes, formatSpeed } from "../lib/format";
import { t } from "../lib/i18n";
import { displayName } from "../lib/present";
import { isActive, useApp } from "../lib/store";
import type { Queue } from "../lib/types";
import { attempt, toast } from "../lib/ui";
import { MobileEmptyState, MobileProgressBar } from "./MobilePrimitives";
import { PullToRefresh } from "./PullToRefresh";
import { useMobileUi } from "./mobileStore";

export function QueuesPage({ onRefresh }: { onRefresh: () => Promise<void> }) {
  const queues = useApp((s) => s.queues);
  const itemsMap = useApp((s) => s.items);
  const progressMap = useApp((s) => s.progress);
  const openQueueItems = useMobileUi((s) => s.openQueueItems);
  const openSheet = useMobileUi((s) => s.openSheet);
  const [busyId, setBusyId] = useState<string | null>(null);

  const runQueue = async (q: Queue) => {
    setBusyId(q.id);
    try {
      if (q.running) {
        await attempt(api.stopQueue(q.id), t("Could not stop downloads"));
        toast(t("Stopped"), { ms: 1800 });
      } else {
        await attempt(api.startQueue(q.id), t("Could not start downloads"));
        toast(t("Running"), { kind: "success", ms: 1800 });
      }
    } finally {
      setBusyId(null);
    }
  };

  return (
    <PullToRefresh onRefresh={onRefresh}>
      {queues.length === 0 ? (
        <MobileEmptyState
          icon="queue"
          title={t("Queues")}
          description={t("New queue")}
          actionLabel={t("New queue")}
          actionIcon="plus"
          onAction={() => openSheet({ kind: "queueForm" })}
        />
      ) : (
        <div className="m-card-list">
          {queues.map((q) => {
            const qItems = Object.values(itemsMap).filter((i) => !i.trashed && i.queueId === q.id);
            const doneCount = qItems.filter((i) => i.status === "completed").length;
            const activeCount = qItems.filter((i) => isActive(progressMap[i.id]?.status ?? i.status)).length;
            const totalBytes = qItems.reduce((s, i) => s + (progressMap[i.id]?.size ?? i.size ?? 0), 0);
            const speed = qItems.reduce((s, i) => s + (progressMap[i.id]?.speed ?? 0), 0);
            const frac = qItems.length > 0 ? doneCount / qItems.length : 0;
            const label = displayName(q.name);
            return (
              <div
                key={q.id}
                className="m-entity-card"
              >
                <div
                  className="m-entity-card__top"
                  style={{ cursor: "pointer" }}
                  onClick={() => openQueueItems(q, label)}
                >
                  <span
                    className="m-row__icon"
                    style={{
                      width: 44,
                      height: 44,
                      borderRadius: 14,
                      background: q.running ? "var(--m-accent-soft)" : "var(--m-surface-2)",
                      color: q.running ? "var(--m-accent)" : "var(--m-text-2)",
                    }}
                  >
                    <Icon name="queue" size={22} />
                  </span>
                  <div className="m-entity-card__info">
                    <div className="m-entity-card__title m-truncate">{label}</div>
                    <div className="m-entity-card__meta m-tnum">
                      {`${qItems.length} · ${t("{count} at a time", { count: q.maxConcurrent })}`}
                      {q.speedLimit > 0 ? ` · ${formatSpeed(q.speedLimit)}` : ""}
                      {totalBytes > 0 ? ` · ${formatBytes(totalBytes)}` : ""}
                    </div>
                  </div>
                  <span className={`m-status-chip ${q.running ? "m-status-chip--done" : ""}`}>
                    {q.running ? t("Running") : t("Stopped")}
                  </span>
                </div>

                {qItems.length > 0 ? (
                  <div className="m-prog-row">
                    <MobileProgressBar
                      fraction={activeCount > 0 && frac === 0 ? null : frac}
                      state={q.running ? "active" : frac >= 1 ? "completed" : "queued"}
                    />
                    <div className="m-card__stats m-tnum">
                      <span>{`${doneCount} / ${qItems.length}`}</span>
                      {speed > 0 ? <span className="m-card__speed">{formatSpeed(speed)}</span> : null}
                    </div>
                  </div>
                ) : null}

                <div className="m-entity-card__actions">
                  <button
                    type="button"
                    disabled={busyId === q.id}
                    className={`m-btn m-btn--sm ${q.running ? "m-btn--danger" : "m-btn--primary"}`}
                    style={{ flex: 1 }}
                    onClick={() => void runQueue(q)}
                  >
                    <Icon name={q.running ? "stop" : "play"} size={16} />
                    <span>{q.running ? t("Stop queue") : t("Start queue")}</span>
                  </button>
                  <button
                    type="button"
                    className="m-btn m-btn--sm m-btn--tonal"
                    onClick={() => openQueueItems(q, label)}
                  >
                    <Icon name="list" size={16} />
                    <span>{t("Files in queue")}</span>
                  </button>
                  {!q.builtin ? (
                    <button
                      type="button"
                      className="m-btn m-btn--sm"
                      aria-label={t("Edit…")}
                      onClick={() => openSheet({ kind: "queueForm", queue: q })}
                    >
                      <Icon name="options" size={16} />
                    </button>
                  ) : null}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </PullToRefresh>
  );
}
