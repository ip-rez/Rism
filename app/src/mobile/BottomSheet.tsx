// Native-feeling bottom sheet portaled to document.body: clean transform lifecycle,
// zero ghosting/remnants on close or app resume, drag handle to dismiss, scrim tap, Escape key.

import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../design/icons";
import { t } from "../lib/i18n";
import { useMobileUi } from "./mobileStore";

export function BottomSheet({
  open,
  title,
  onClose,
  headerRight,
  footer,
  children,
  quietHeader,
}: {
  open: boolean;
  title: string;
  onClose: () => void;
  headerRight?: ReactNode;
  footer?: ReactNode;
  children: ReactNode;
  /** The sheet states its own title inside its body (the updater's stage): the header bar
   *  then shows only the close button, so the title is said once. `title` still names the
   *  dialog for assistive technology. */
  quietHeader?: boolean;
}) {
  const dragStartY = useRef<number | null>(null);
  const sheetRef = useRef<HTMLDivElement | null>(null);
  // 1.0 (bug 5): when this sheet was REPLACED by another one, it leaves at once — no exit
  // beside the sheet that takes its place. The 0.9 phone showed Add URL and Choose quality
  // stacked for the length of the old one's exit, their texts inside each other. Measured
  // in the real render: AnimatePresence keeps an exiting child's LAST props, so a per-frame
  // "exit faster" flag never reached the leaving sheet — the whole presence is dropped here.
  const replaced = useMobileUi((s) => s.sheetReplaced);

  // Always scrub any manual drag transform/transition when opening or closing so no ghost offset remains.
  useEffect(() => {
    dragStartY.current = null;
    const el = sheetRef.current;
    if (el) {
      el.style.transform = "";
      el.style.transition = "";
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  // A sheet that was replaced is gone from this frame on: no exit, no scrim, nothing for the
  // new sheet to sit on. (All hooks above have run; this is after them.)
  if (!open && replaced) return null;

  const sheet = (
    <AnimatePresence>
      {open ? (
        <motion.div
          key="m-sheet-scrim"
          className="m-sheet-scrim"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
          onClick={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            ref={sheetRef}
            className="m-sheet"
            role="dialog"
            aria-modal="true"
            aria-label={title}
            initial={{ y: "100%" }}
            animate={{ y: 0 }}
            exit={{ y: "100%" }}
            transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            onClick={(e) => e.stopPropagation()}
          >
            <div
              className="m-sheet__handle-zone"
              onPointerDown={(e) => {
                dragStartY.current = e.clientY;
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerMove={(e) => {
                if (dragStartY.current == null || !sheetRef.current) return;
                const dy = Math.max(0, e.clientY - dragStartY.current);
                sheetRef.current.style.transform = `translate3d(0, ${dy}px, 0)`;
              }}
              onPointerUp={(e) => {
                if (dragStartY.current == null) return;
                const dy = e.clientY - dragStartY.current;
                dragStartY.current = null;
                if (sheetRef.current) {
                  sheetRef.current.style.transition = "transform 200ms cubic-bezier(0.22, 1, 0.36, 1)";
                  sheetRef.current.style.transform = "";
                  setTimeout(() => {
                    if (sheetRef.current) sheetRef.current.style.transition = "";
                  }, 210);
                }
                if (dy > 84) onClose();
              }}
              onPointerCancel={() => {
                dragStartY.current = null;
                if (sheetRef.current) {
                  sheetRef.current.style.transition = "transform 180ms cubic-bezier(0.22, 1, 0.36, 1)";
                  sheetRef.current.style.transform = "";
                  setTimeout(() => {
                    if (sheetRef.current) sheetRef.current.style.transition = "";
                  }, 190);
                }
              }}
            >
              <div className="m-sheet__handle" />
            </div>
            <div className={`m-sheet__header${quietHeader ? " m-sheet__header--quiet" : ""}`}>
              <h2 className="m-sheet__title">{title}</h2>
              {headerRight}
              <button type="button" className="m-icon-btn m-icon-btn--ghost" aria-label={t("Close")} onClick={onClose}>
                <Icon name="close" size={20} />
              </button>
            </div>
            <div className="m-sheet__body">{children}</div>
            {footer ? <div className="m-sheet__footer">{footer}</div> : null}
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );

  if (typeof document === "undefined") return sheet;
  return createPortal(sheet, document.body);
}
