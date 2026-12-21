// Luxury frosted-glass toast pills sliding smoothly from the top with icon and action button.

import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../design/icons";
import { useUi } from "../lib/ui";

const ICON = { info: "info", success: "status-completed", error: "status-error" } as const;

export function MobileToastHost() {
  const toasts = useUi((s) => s.toasts);
  const dismiss = useUi((s) => s.dismissToast);
  return (
    <div className="m-toast-stack" aria-live="polite">
      <AnimatePresence initial={false}>
        {toasts.map((item) => (
          <motion.div
            key={item.id}
            className={`m-toast m-toast--${item.kind}`}
            role={item.kind === "error" ? "alert" : "status"}
            initial={{ opacity: 0, y: -20, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -14, scale: 0.96 }}
            transition={{ duration: 0.18, ease: [0.22, 1, 0.36, 1] }}
            onClick={() => dismiss(item.id)}
          >
            <span className="m-toast__icon">
              <Icon name={ICON[item.kind]} size={17} />
            </span>
            <div className="m-toast__body">
              <div className="m-toast__title m-truncate">{item.title}</div>
              {item.body ? <div className="m-toast__sub">{item.body}</div> : null}
            </div>
            {item.action ? (
              <button
                type="button"
                className="m-btn m-btn--tonal m-btn--sm m-toast__act"
                onClick={(e) => {
                  e.stopPropagation();
                  item.action?.run();
                  dismiss(item.id);
                }}
              >
                {item.action.label}
              </button>
            ) : null}
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}
