// Bottom Navigation bar + Floating Action Button (FAB) + Mobile Top Bar.

import { motion } from "motion/react";
import { Icon } from "../design/icons";
import { t } from "../lib/i18n";
import type { IconName } from "../design/icons/names";
import type { MobileTab } from "./mobileStore";

export function MobileTopBar({
  title,
  subtitle,
  showBack,
  onBack,
  searchOpen,
  onToggleSearch,
  menuOpen,
  onToggleMenu,
  showSearchButton,
}: {
  title: string;
  subtitle?: string;
  showBack?: boolean;
  onBack?: () => void;
  searchOpen: boolean;
  onToggleSearch: () => void;
  menuOpen: boolean;
  onToggleMenu: () => void;
  showSearchButton?: boolean;
}) {
  return (
    <header className="m-topbar">
      {showBack ? (
        <motion.button
          type="button"
          whileTap={{ scale: 0.9 }}
          className="m-icon-btn m-icon-btn--ghost"
          aria-label={t("Back")}
          onClick={onBack}
        >
          <Icon name="arrow-left" size={20} />
        </motion.button>
      ) : (
        <img src="/rism-logo.png" alt="Rism" className="m-topbar__logo" width={34} height={34} />
      )}

      <div className="m-topbar__titles">
        <h1 className="m-topbar__title">{title}</h1>
        {subtitle ? <div className="m-topbar__sub m-tnum">{subtitle}</div> : null}
      </div>

      {/* 1.3 (Rez, 01:23): one speed indicator — the card's own. The header's pill is gone,
          so the search button is here whenever the tab has one, whatever is downloading. */}
      {showSearchButton ? (
        <motion.button
          type="button"
          whileTap={{ scale: 0.9 }}
          className={`m-icon-btn${searchOpen ? " m-icon-btn--active" : ""}`}
          aria-label={t("Search")}
          onClick={onToggleSearch}
        >
          <Icon name="search" size={20} />
        </motion.button>
      ) : null}

      <motion.button
        type="button"
        whileTap={{ scale: 0.9 }}
        className={`m-icon-btn${menuOpen ? " m-icon-btn--active" : ""}`}
        aria-label={t("More")}
        onClick={onToggleMenu}
      >
        <Icon name="more-vertical" size={20} />
      </motion.button>
    </header>
  );
}

const NAV_ITEMS: { id: MobileTab; label: string; icon: IconName }[] = [
  { id: "downloads", label: t("Downloads"), icon: "download" },
  { id: "queues", label: t("Queues"), icon: "queue" },
  { id: "categories", label: t("Categories"), icon: "tag" },
  { id: "settings", label: t("Settings"), icon: "settings" },
];

export function MobileBottomNav({
  activeTab,
  activeDownloads,
  onSelect,
}: {
  activeTab: MobileTab;
  activeDownloads: number;
  onSelect: (tab: MobileTab) => void;
}) {
  return (
    <nav className="m-nav" aria-label="Navigation">
      {NAV_ITEMS.map((item) => {
        const active = activeTab === item.id;
        return (
          <button
            key={item.id}
            type="button"
            className={`m-nav__item${active ? " is-active" : ""}`}
            aria-current={active ? "page" : undefined}
            onClick={() => onSelect(item.id)}
          >
            <span className="m-nav__pill">
              {active ? <span className="m-nav__pill-bg" /> : null}
              <Icon name={item.icon} size={22} strokeWidth={active ? 2.1 : 1.75} />
            </span>
            {item.id === "downloads" && activeDownloads > 0 ? (
              <motion.span
                key={activeDownloads}
                initial={{ scale: 0.6 }}
                animate={{ scale: 1 }}
                className="m-nav__badge m-tnum"
              >
                {activeDownloads > 99 ? "99+" : activeDownloads}
              </motion.span>
            ) : null}
            <span className="m-nav__label">{item.label}</span>
          </button>
        );
      })}
    </nav>
  );
}

export function MobileFab({ onClick, label }: { onClick: () => void; label?: string }) {
  return (
    <button
      type="button"
      className="m-fab"
      aria-label={label ?? t("Add URL")}
      onClick={onClick}
    >
      <Icon name="plus" size={26} strokeWidth={2.3} />
    </button>
  );
}
