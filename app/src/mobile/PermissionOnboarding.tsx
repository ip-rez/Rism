// Luxury full-screen pre-permission onboarding & just-in-time permission modal.
// - First-launch onboarding: ONLY Notifications (NO photos/videos media permission, NO APK install).
//   Download/Rism uses scoped storage / MediaStore (zero permission needed on Android 10+),
//   and custom folders persist SAF URI grants via OpenDocumentTree.
// - APK install permission ("installPackages") is strictly JUST-IN-TIME when tapping Open on an APK,
//   re-checks canRequestPackageInstalls() live on resume/focus, and auto-continues to Package Installer.
// - Portaled to document.body at z-index 200 covering topbar, tabs, and FAB completely.

import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../design/icons";
import { api, type AndroidPermissionStates } from "../lib/api";
import { t } from "../lib/i18n";
import { isReducedMotion, resolveMotion, useApp } from "../lib/store";
import { haptic } from "./haptics";

export type PermissionKey = "notifications" | "storage" | "installPackages";

const STORAGE_DONE_KEY = "rism.permissionsOnboarded.v1";

export function hasCompletedPermissionOnboarding(): boolean {
  try {
    return localStorage.getItem(STORAGE_DONE_KEY) === "1";
  } catch {
    return false;
  }
}

export function markPermissionOnboardingDone(): void {
  try {
    localStorage.setItem(STORAGE_DONE_KEY, "1");
  } catch {
    /* ignore */
  }
}

interface StepDef {
  key: PermissionKey;
  headline: string;
  benefit: string;
  badge: string;
  allowLabel: string;
  secondaryLabel: string;
}

/**
 * First-launch onboarding steps: ONLY Notifications.
 * NEVER requests photos/videos media permissions (Download/Rism uses scoped MediaStore) and NEVER APK install.
 */
export function buildOnboardingSteps(_states?: AndroidPermissionStates | null): StepDef[] {
  return [
    {
      key: "notifications",
      headline: t("Stay in the loop"),
      benefit: t("Live progress in your notification shade and know the moment your download finishes."),
      badge: t("Notifications"),
      allowLabel: t("Allow"),
      secondaryLabel: t("Not now"),
    },
  ];
}

/** Single-step contextual pre-permission definition for just-in-time prompts (APK install / Notifications). */
export function getSingleStepDef(key: PermissionKey): StepDef {
  if (key === "installPackages") {
    return {
      key: "installPackages",
      headline: t("One-tap APK install"),
      benefit: t("Open downloaded APK files directly in the Android installer with a single tap."),
      badge: t("APK"),
      allowLabel: t("Allow"),
      secondaryLabel: t("Not now"),
    };
  }
  return buildOnboardingSteps().find((s) => s.key === key) ?? buildOnboardingSteps()[0];
}

function CrystalIllustration({ kind, reduced }: { kind: PermissionKey; reduced: boolean }) {
  const orbitAnim = reduced ? undefined : "m-onb-orbit-cw 14s linear infinite";
  const orbitAnimRev = reduced ? undefined : "m-onb-orbit-ccw 10s linear infinite";
  return (
    <div className="m-onb__stage" aria-hidden="true">
      <span className="m-onb__halo" />
      <span className="m-onb__orbit m-onb__orbit--1" style={{ animation: orbitAnim }} />
      <span className="m-onb__orbit m-onb__orbit--2" style={{ animation: orbitAnimRev }} />
      <div className="m-onb__crystal-card">
        {kind === "notifications" ? (
          <svg viewBox="0 0 96 96" width="88" height="88">
            <defs>
              <linearGradient id="rismBellG" x1="0%" y1="0%" x2="100%" y2="100%">
                <stop offset="0%" stopColor="#3ddcd8" />
                <stop offset="52%" stopColor="#7c6cff" />
                <stop offset="100%" stopColor="#d946ef" />
              </linearGradient>
            </defs>
            <motion.path
              d="M48 16 C34 16 25 26 25 40 V55 L18 65 H78 L71 55 V40 C71 26 62 16 48 16 Z"
              fill="url(#rismBellG)"
              fillOpacity="0.24"
              stroke="url(#rismBellG)"
              strokeWidth="3.2"
              strokeLinejoin="round"
              animate={reduced ? undefined : { rotate: [0, -9, 8, -5, 0] }}
              transition={{ duration: 2.6, repeat: Infinity, ease: "easeInOut" }}
              style={{ transformOrigin: "48px 18px" }}
            />
            <motion.circle
              cx="48"
              cy="73"
              r="6"
              fill="url(#rismBellG)"
              animate={reduced ? undefined : { scale: [0.85, 1.25, 0.85], opacity: [0.75, 1, 0.75] }}
              transition={{ duration: 1.8, repeat: Infinity, ease: "easeInOut" }}
              style={{ transformOrigin: "48px 73px" }}
            />
            <motion.circle
              cx="72"
              cy="24"
              r="7"
              fill="#3dd68c"
              animate={reduced ? undefined : { scale: [0.9, 1.2, 0.9] }}
              transition={{ duration: 1.6, repeat: Infinity, ease: "easeInOut" }}
              style={{ transformOrigin: "72px 24px" }}
            />
          </svg>
        ) : kind === "storage" ? (
          <svg viewBox="0 0 96 96" width="88" height="88">
            <defs>
              <linearGradient id="rismFoldG" x1="0%" y1="0%" x2="100%" y2="100%">
                <stop offset="0%" stopColor="#38bdf8" />
                <stop offset="55%" stopColor="#7c6cff" />
                <stop offset="100%" stopColor="#ec4899" />
              </linearGradient>
            </defs>
            <motion.path
              d="M16 30 C16 24 20 20 26 20 H40 L47 28 H70 C76 28 80 32 80 38 V68 C80 74 76 78 70 78 H26 C20 78 16 74 16 68 Z"
              fill="url(#rismFoldG)"
              fillOpacity="0.24"
              stroke="url(#rismFoldG)"
              strokeWidth="3.2"
              strokeLinejoin="round"
              animate={reduced ? undefined : { y: [0, -5, 0] }}
              transition={{ duration: 2.4, repeat: Infinity, ease: "easeInOut" }}
            />
            <motion.path
              d="M48 36 V58 M38 49 L48 59 L58 49"
              fill="none"
              stroke="#3ddcd8"
              strokeWidth="3.4"
              strokeLinecap="round"
              strokeLinejoin="round"
              animate={reduced ? undefined : { y: [-2, 4, -2], opacity: [0.7, 1, 0.7] }}
              transition={{ duration: 1.6, repeat: Infinity, ease: "easeInOut" }}
            />
          </svg>
        ) : (
          <svg viewBox="0 0 96 96" width="88" height="88">
            <defs>
              <linearGradient id="rismApkG" x1="0%" y1="0%" x2="100%" y2="100%">
                <stop offset="0%" stopColor="#2fcbe6" />
                <stop offset="50%" stopColor="#8b5cf6" />
                <stop offset="100%" stopColor="#f43f5e" />
              </linearGradient>
            </defs>
            <motion.rect
              x="22"
              y="16"
              width="52"
              height="64"
              rx="14"
              fill="url(#rismApkG)"
              fillOpacity="0.22"
              stroke="url(#rismApkG)"
              strokeWidth="3.2"
              animate={reduced ? undefined : { scale: [0.96, 1.04, 0.96] }}
              transition={{ duration: 2.2, repeat: Infinity, ease: "easeInOut" }}
              style={{ transformOrigin: "48px 48px" }}
            />
            <text x="48" y="53" textAnchor="middle" fill="#ffffff" fontSize="16" fontWeight="800" fontFamily="system-ui, sans-serif">APK</text>
            <motion.path
              d="M36 66 H60"
              stroke="#3dd68c"
              strokeWidth="3.2"
              strokeLinecap="round"
              animate={reduced ? undefined : { scaleX: [0.5, 1, 0.5], opacity: [0.6, 1, 0.6] }}
              transition={{ duration: 1.8, repeat: Infinity, ease: "easeInOut" }}
              style={{ transformOrigin: "48px 66px" }}
            />
          </svg>
        )}
      </div>
    </div>
  );
}

export function PermissionOnboarding({
  open,
  states,
  initialStep = 0,
  singlePermission,
  onComplete,
}: {
  open: boolean;
  states: AndroidPermissionStates | null;
  initialStep?: number;
  singlePermission?: PermissionKey;
  onComplete: (permission: PermissionKey, granted: boolean) => void;
}) {
  const motionPref = useApp((s) => s.settings?.appearance.motion);
  const reduced = motionPref ? isReducedMotion(resolveMotion(motionPref)) : false;

  const [steps, setSteps] = useState<StepDef[]>(() =>
    singlePermission ? [getSingleStepDef(singlePermission)] : buildOnboardingSteps(states),
  );
  const [stepIdx, setStepIdx] = useState(0);
  const [direction, setDirection] = useState(1);
  const [busy, setBusy] = useState(false);
  const [returnedUngranted, setReturnedUngranted] = useState(false);

  useEffect(() => {
    if (!open) return;
    setReturnedUngranted(false);
    if (singlePermission) {
      setSteps([getSingleStepDef(singlePermission)]);
      setStepIdx(0);
    } else {
      const list = buildOnboardingSteps(states);
      setSteps(list);
      setStepIdx(Math.max(0, Math.min(initialStep, list.length - 1)));
    }
    setDirection(1);
    setBusy(false);
  }, [open, initialStep, singlePermission]);

  // Live re-check on resume / window focus: when returning from Android "Install unknown apps" settings,
  // automatically detect grant and continue immediately into Package Installer (never get stuck on Allow).
  useEffect(() => {
    if (!open) return;
    let alive = true;
    let sawLeave = false;
    const checkLive = async (fromBlur: boolean) => {
      if (!alive) return;
      const st = await api.mobileGetPermissionStates().catch(() => null);
      if (!alive || !st) return;
      const currentKey = steps[stepIdx]?.key;
      if (!currentKey) return;
      const isGranted =
        currentKey === "installPackages"
          ? !!st.installPackages
          : currentKey === "notifications"
            ? !!st.notifications
            : !!st.storage;
      if (isGranted && (fromBlur || sawLeave || currentKey === "installPackages")) {
        haptic("success");
        onComplete(currentKey, true);
      } else if (fromBlur && currentKey === "installPackages" && !st.installPackages) {
        setReturnedUngranted(true);
      }
    };
    const onBlur = () => { sawLeave = true; };
    const onResume = () => { void checkLive(false); };
    const onFocus = () => { void checkLive(false); };
    window.addEventListener("blur", onBlur);
    window.addEventListener("rism:resume", onResume);
    window.addEventListener("focus", onFocus);
    return () => {
      alive = false;
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("rism:resume", onResume);
      window.removeEventListener("focus", onFocus);
    };
  }, [open, steps, stepIdx, onComplete]);

  const activeStep = steps[stepIdx] ?? steps[0];
  const isLast = stepIdx + 1 >= steps.length;

  const finish = (lastPerm: PermissionKey, lastGranted: boolean) => {
    if (!singlePermission && initialStep === 0) markPermissionOnboardingDone();
    haptic("success");
    onComplete(lastPerm, lastGranted);
  };

  const advance = (perm: PermissionKey, granted: boolean) => {
    if (stepIdx + 1 < steps.length) {
      setDirection(1);
      setStepIdx((i) => i + 1);
    } else {
      finish(perm, granted);
    }
  };

  const handleAllow = async () => {
    if (busy) return;
    // Re-check live permission state first (handles case where user already granted in Android Settings)
    const pre = await api.mobileGetPermissionStates().catch(() => null);
    if (pre) {
      const already =
        activeStep.key === "installPackages"
          ? !!pre.installPackages
          : activeStep.key === "notifications"
            ? !!pre.notifications
            : !!pre.storage;
      if (already) {
        advance(activeStep.key, true);
        return;
      }
    }
    setBusy(true);
    setReturnedUngranted(false);
    haptic("light");
    let granted = false;
    try {
      granted = await api.mobileRequestAndroidPermission(activeStep.key).catch(() => false);
      if (granted) haptic("success");
    } finally {
      setBusy(false);
      advance(activeStep.key, granted);
    }
  };

  const handleSecondary = () => {
    if (busy) return;
    haptic("light");
    advance(activeStep.key, false);
  };

  const modal = (
    <AnimatePresence>
      {open && activeStep ? (
        <motion.div
          key="m-onb-overlay"
          className="m-onb-overlay"
          role="dialog"
          aria-modal="true"
          aria-label={activeStep.headline}
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
        >
          <div className="m-onb__top">
            <img src="/rism-logo.png" alt="Rism" className="m-onb__brand" width={30} height={30} />
            {steps.length > 1 ? (
              <div className="m-onb__dots" aria-label="Step progress">
                {steps.map((s, i) => (
                  <span
                    key={s.key}
                    className={`m-onb__dot${i === stepIdx ? " is-active" : i < stepIdx ? " is-done" : ""}`}
                  />
                ))}
              </div>
            ) : (
              <span className="m-onb__top-spacer" />
            )}
            {singlePermission ? (
              <button
                type="button"
                className="m-icon-btn m-icon-btn--ghost"
                style={{ width: 38, height: 38 }}
                aria-label={t("Close")}
                disabled={busy}
                onClick={handleSecondary}
              >
                <Icon name="close" size={20} />
              </button>
            ) : (
              <span className="m-onb__top-spacer" />
            )}
          </div>

          <div className="m-onb__stage-wrap">
            <AnimatePresence initial={false} custom={direction}>
              <motion.div
                key={activeStep.key}
                className="m-onb__slide"
                custom={direction}
                initial={{ opacity: 0, x: direction * 44, scale: 0.97 }}
                animate={{ opacity: 1, x: 0, scale: 1 }}
                exit={{ opacity: 0, x: direction * -44, scale: 0.97 }}
                transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
              >
                <div className="m-onb__card">
                  <CrystalIllustration kind={activeStep.key} reduced={reduced} />
                  <span className="m-onb__chip">{activeStep.badge}</span>
                  <h2 className="m-onb__title">{activeStep.headline}</h2>
                  <p className="m-onb__desc">{activeStep.benefit}</p>
                  {returnedUngranted && activeStep.key === "installPackages" ? (
                    <span className="m-onb__hint">{t("Settings")}</span>
                  ) : null}
                </div>

                <div className="m-onb__actions">
                  <button
                    type="button"
                    disabled={busy}
                    className="m-btn m-btn--primary m-btn--lg m-btn--full m-onb__allow"
                    onClick={() => void handleAllow()}
                  >
                    <Icon name="check" size={19} strokeWidth={2.4} />
                    <span>{activeStep.allowLabel}</span>
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    className="m-btn m-btn--ghost m-onb__later"
                    onClick={handleSecondary}
                  >
                    {isLast && !singlePermission ? t("Skip") : activeStep.secondaryLabel}
                  </button>
                </div>
              </motion.div>
            </AnimatePresence>
          </div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );

  if (typeof document === "undefined") return modal;
  return createPortal(modal, document.body);
}