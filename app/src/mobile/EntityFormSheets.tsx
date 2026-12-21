// Queue & Category editor bottom sheets.

import { useEffect, useState } from "react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { CATEGORY_ICON_CHOICES } from "../lib/present";
import type { Category, Queue } from "../lib/types";
import { attempt, toast } from "../lib/ui";
import { BottomSheet } from "./BottomSheet";

export function QueueFormSheet({
  open,
  queue,
  onClose,
}: {
  open: boolean;
  queue?: Queue;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [maxConcurrent, setMaxConcurrent] = useState(2);
  const [speedLimit, setSpeedLimit] = useState(0);
  const [retryFailed, setRetryFailed] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(queue?.name ?? "");
    setMaxConcurrent(queue?.maxConcurrent ?? 2);
    setSpeedLimit(queue?.speedLimit ?? 0);
    setRetryFailed(queue?.schedule?.retryFailed ?? true);
  }, [open, queue]);

  const save = async () => {
    if (!name.trim()) return;
    setBusy(true);
    try {
      const next: Queue = queue
        ? { ...queue, name: name.trim(), maxConcurrent, speedLimit, schedule: { ...queue.schedule, retryFailed } }
        : {
            id: "",
            name: name.trim(),
            maxConcurrent,
            speedLimit,
            position: 99,
            builtin: false,
            running: false,
            schedule: {
              enabled: false,
              days: [],
              retryFailed,
              onComplete: { type: "none" },
              wake: false,
            },
          };
      const res = await attempt(api.upsertQueue(next), t("Could not save the queue"));
      if (res) {
        toast(t("{name} saved", { name: name.trim() }), { kind: "success", ms: 2000 });
        onClose();
      }
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!queue || queue.builtin) return;
    const res = await attempt(api.deleteQueue(queue.id), t("Could not delete the queue"));
    if (res) {
      toast(t("Delete queue"), { ms: 1800 });
      onClose();
    }
  };

  return (
    <BottomSheet
      open={open}
      title={queue ? t("Edit…") : t("New queue")}
      onClose={onClose}
      footer={
        <>
          {queue && !queue.builtin ? (
            <button type="button" className="m-btn m-btn--danger" onClick={() => void remove()}>
              <Icon name="delete" size={18} />
            </button>
          ) : null}
          <button type="button" className="m-btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          <button
            type="button"
            className="m-btn m-btn--primary"
            style={{ flex: 1 }}
            disabled={!name.trim() || busy}
            onClick={() => void save()}
          >
            {t("Save")}
          </button>
        </>
      }
    >
      <div className="m-field">
        <label className="m-label">{t("Queue name")}</label>
        <input
          className="m-input"
          value={name}
          disabled={queue?.builtin}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("New queue")}
        />
      </div>

      <div className="m-field">
        <label className="m-label">
          <span>{t("Simultaneous")}</span>
          <span className="m-tnum">{maxConcurrent}</span>
        </label>
        <div className="m-pills">
          {[1, 2, 3, 4, 6].map((n) => (
            <button
              key={n}
              type="button"
              className={`m-pill-opt${maxConcurrent === n ? " is-active" : ""}`}
              onClick={() => setMaxConcurrent(n)}
            >
              {n}
            </button>
          ))}
        </div>
      </div>

      <div className="m-field">
        <label className="m-label">{t("Queue speed limit")}</label>
        <div className="m-pills">
          {[0, 512 * 1024, 2 * 1024 * 1024, 5 * 1024 * 1024, 10 * 1024 * 1024].map((bps) => (
            <button
              key={bps}
              type="button"
              className={`m-pill-opt${speedLimit === bps ? " is-active" : ""}`}
              onClick={() => setSpeedLimit(bps)}
            >
              {bps === 0 ? t("Unlimited") : bps < 1024 * 1024 ? `${Math.round(bps / 1024)} KB/s` : `${Math.round(bps / (1024 * 1024))} MB/s`}
            </button>
          ))}
        </div>
      </div>

      <div className="m-group">
        <div className="m-row">
          <div className="m-row__body">
            <span className="m-row__title">{t("Retry failed downloads")}</span>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={retryFailed}
            aria-label={t("Retry failed downloads")}
            className={`m-switch${retryFailed ? " is-on" : ""}`}
            onClick={() => setRetryFailed((v) => !v)}
          >
            <span className="m-switch__thumb" />
          </button>
        </div>
      </div>
    </BottomSheet>
  );
}

export function CategoryFormSheet({
  open,
  category,
  onClose,
}: {
  open: boolean;
  category?: Category;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [icon, setIcon] = useState<string>("custom-folder");
  const [extText, setExtText] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(category?.name ?? "");
    setIcon(category?.icon ?? "custom-folder");
    setExtText(category?.extensions.join(" ") ?? "");
  }, [open, category]);

  const save = async () => {
    if (!name.trim()) return;
    setBusy(true);
    try {
      const extensions = extText
        .split(/[\s,;]+/)
        .map((e) => e.trim().replace(/^\./, "").toLowerCase())
        .filter(Boolean);
      const next: Category = {
        id: category?.id ?? "",
        name: name.trim(),
        icon,
        extensions,
        saveDir: category?.saveDir ?? null,
        builtin: category?.builtin ?? false,
        position: category?.position ?? 99,
      };
      const res = await attempt(api.upsertCategory(next), t("Could not save the category"));
      if (res) {
        toast(t("{name} saved", { name: name.trim() }), { kind: "success", ms: 2000 });
        onClose();
      }
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!category || category.builtin) return;
    const res = await attempt(api.deleteCategory(category.id), t("Could not delete the category"));
    if (res) {
      toast(t("Delete category"), { ms: 1800 });
      onClose();
    }
  };

  return (
    <BottomSheet
      open={open}
      title={category ? t("Edit category") : t("New category")}
      onClose={onClose}
      footer={
        <>
          {category && !category.builtin ? (
            <button type="button" className="m-btn m-btn--danger" onClick={() => void remove()}>
              <Icon name="delete" size={18} />
            </button>
          ) : null}
          <button type="button" className="m-btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          <button
            type="button"
            className="m-btn m-btn--primary"
            style={{ flex: 1 }}
            disabled={!name.trim() || busy}
            onClick={() => void save()}
          >
            {t("Save")}
          </button>
        </>
      }
    >
      <div className="m-field">
        <label className="m-label">{t("Category name")}</label>
        <input
          className="m-input"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("Category name")}
        />
      </div>

      <div className="m-field">
        <label className="m-label">{t("Icon")}</label>
        <div className="m-pills">
          {CATEGORY_ICON_CHOICES.slice(0, 12).map((ic) => (
            <button
              key={ic}
              type="button"
              aria-label={ic}
              className={`m-pill-opt${icon === ic ? " is-active" : ""}`}
              style={{ padding: "0 12px" }}
              onClick={() => setIcon(ic)}
            >
              <Icon name={ic} size={18} />
            </button>
          ))}
        </div>
      </div>

      <div className="m-field">
        <label className="m-label">{t("File extensions")}</label>
        <input
          className="m-input"
          value={extText}
          onChange={(e) => setExtText(e.target.value)}
          placeholder="mp4 mkv mov"
        />
        <span className="m-row__desc">{t("Separated by spaces. New downloads with these extensions go to this category.")}</span>
      </div>
    </BottomSheet>
  );
}
