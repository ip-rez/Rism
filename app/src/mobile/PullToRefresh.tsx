// Touch pull-to-refresh container for mobile scroll views.

import { type RefObject, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../design/icons";

const THRESHOLD = 64;
const MAX_PULL = 92;

export function PullToRefresh({
  onRefresh,
  disabled,
  scrollRef: externalScrollRef,
  children,
}: {
  onRefresh: () => Promise<void> | void;
  disabled?: boolean;
  scrollRef?: RefObject<HTMLDivElement | null>;
  children: ReactNode;
}) {
  const internalScrollRef = useRef<HTMLDivElement | null>(null);
  const scrollRef = externalScrollRef ?? internalScrollRef;
  const startY = useRef<number | null>(null);
  const [pull, setPull] = useState(0);
  const [refreshing, setRefreshing] = useState(false);

  const trigger = async () => {
    setRefreshing(true);
    setPull(THRESHOLD);
    try {
      await Promise.resolve(onRefresh());
      await new Promise((r) => setTimeout(r, 340));
    } finally {
      setRefreshing(false);
      setPull(0);
    }
  };

  const progress = Math.min(1, pull / THRESHOLD);

  return (
    <div className="m-scroll-area">
      <AnimatePresence>
        {pull > 8 || refreshing ? (
          <motion.div
            className="m-ptr-indicator"
            initial={{ opacity: 0, y: -18 }}
            animate={{ opacity: Math.max(0.35, progress), y: 0 }}
            exit={{ opacity: 0, y: -18 }}
            transition={{ duration: 0.16 }}
          >
            <div className="m-ptr-pill">
              <span
                style={{
                  display: "inline-flex",
                  transform: refreshing ? undefined : `rotate(${progress * 320}deg)`,
                }}
                className={refreshing ? "m-spin" : undefined}
              >
                <Icon name="refresh-url" size={19} />
              </span>
            </div>
          </motion.div>
        ) : null}
      </AnimatePresence>
      <div
        ref={scrollRef}
        className="m-scroll"
        onTouchStart={(e) => {
          if (disabled || refreshing) return;
          const top = scrollRef.current?.scrollTop ?? 0;
          if (top <= 1 && e.touches.length === 1) {
            startY.current = e.touches[0].clientY;
          } else {
            startY.current = null;
          }
        }}
        onTouchMove={(e) => {
          if (disabled || refreshing || startY.current == null) return;
          const top = scrollRef.current?.scrollTop ?? 0;
          if (top > 2) {
            startY.current = null;
            setPull(0);
            return;
          }
          const dy = e.touches[0].clientY - startY.current;
          if (dy > 6) {
            setPull(Math.min(MAX_PULL, dy * 0.52));
          }
        }}
        onTouchEnd={() => {
          startY.current = null;
          if (pull >= THRESHOLD && !refreshing) {
            void trigger();
          } else {
            setPull(0);
          }
        }}
        onTouchCancel={() => {
          startY.current = null;
          if (!refreshing) setPull(0);
        }}
      >
        {children}
      </div>
    </div>
  );
}
