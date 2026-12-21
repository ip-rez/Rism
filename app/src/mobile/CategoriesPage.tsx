// Categories tab: browse categories with live counts, drill into items, add/edit custom categories.

import { Icon } from "../design/icons";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { categoryIcon, displayName } from "../lib/present";
import { useApp } from "../lib/store";
import { MobileEmptyState } from "./MobilePrimitives";
import { PullToRefresh } from "./PullToRefresh";
import { useMobileUi } from "./mobileStore";

export function CategoriesPage({ onRefresh }: { onRefresh: () => Promise<void> }) {
  const categories = useApp((s) => s.categories);
  const itemsMap = useApp((s) => s.items);
  const openCategoryItems = useMobileUi((s) => s.openCategoryItems);
  const openSheet = useMobileUi((s) => s.openSheet);

  return (
    <PullToRefresh onRefresh={onRefresh}>
      {categories.length === 0 ? (
        <MobileEmptyState
          icon="tag"
          title={t("Categories")}
          description={t("New downloads are sorted by extension. Built-in categories can be edited but not deleted.")}
          actionLabel={t("New category")}
          actionIcon="plus"
          onAction={() => openSheet({ kind: "categoryForm" })}
        />
      ) : (
        <div className="m-card-list">
          {categories.map((cat) => {
            const catItems = Object.values(itemsMap).filter((i) => !i.trashed && i.category === cat.id);
            const totalSize = catItems.reduce((sum, i) => sum + (i.size ?? i.downloaded ?? 0), 0);
            const iconName = categoryIcon(cat);
            const label = displayName(cat.name);
            return (
              <div
                key={cat.id}
                className="m-entity-card"
                style={{ cursor: "pointer" }}
                onClick={() => openCategoryItems(cat, label)}
              >
                <div className="m-entity-card__top">
                  <span className="m-row__icon" style={{ width: 44, height: 44, borderRadius: 14 }}>
                    <Icon name={iconName} size={22} />
                  </span>
                  <div className="m-entity-card__info">
                    <div className="m-entity-card__title m-truncate">{label}</div>
                    <div className="m-entity-card__meta m-tnum">
                      {t("{count} files", { count: catItems.length })}
                      {totalSize > 0 ? ` · ${formatBytes(totalSize)}` : ""}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="m-icon-btn"
                    aria-label={t("Edit category…")}
                    onClick={(e) => {
                      e.stopPropagation();
                      openSheet({ kind: "categoryForm", category: cat });
                    }}
                  >
                    <Icon name="options" size={18} />
                  </button>
                </div>

                {cat.extensions.length > 0 ? (
                  <div className="m-tag-row">
                    {cat.extensions.slice(0, 8).map((ext) => (
                      <span key={ext} className="m-ext-tag">{ext}</span>
                    ))}
                    {cat.extensions.length > 8 ? (
                      <span className="m-ext-tag">+{cat.extensions.length - 8}</span>
                    ) : null}
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      )}
    </PullToRefresh>
  );
}
