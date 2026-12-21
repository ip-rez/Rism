// Why the previous process died, as the system reported it (android.app.ApplicationExitInfo).
// Mirrors the REASON_* constants; the UI uses these to label a recorded exit. Keep in sync with
// CrashLog.kt, which uses the named Android constants rather than these numbers.

export const EXIT_REASONS = {
  UNKNOWN: 0,
  EXIT_SELF: 1,
  SIGNALED: 2,
  LOW_MEMORY: 3,
  CRASH: 4,
  CRASH_NATIVE: 5,
  ANR: 6,
  INITIALIZATION_FAILURE: 7,
  PERMISSION_CHANGE: 8,
  EXCESSIVE_RESOURCE_USAGE: 9,
  USER_REQUESTED: 10,
  USER_STOPPED: 11,
  DEPENDENCY_DIED: 12,
  OTHER: 13,
  FREEZER: 14,
  PACKAGE_STATE_CHANGE: 15,
  PACKAGE_UPDATED: 16,
} as const;

const FATAL = new Set<number>([
  EXIT_REASONS.CRASH_NATIVE,
  EXIT_REASONS.CRASH,
  EXIT_REASONS.ANR,
  EXIT_REASONS.SIGNALED,
  EXIT_REASONS.LOW_MEMORY,
]);

/** Whether an exit reason means the process died rather than being stopped on purpose. */
export function exitReasonIsFatal(reason: number): boolean {
  return FATAL.has(reason);
}

/** The REASON_* name without the prefix ("CRASH_NATIVE" for REASON_CRASH_NATIVE); "UNKNOWN" otherwise. */
export function classifyExitReason(reason: number): string {
  const entry = Object.entries(EXIT_REASONS).find(([, value]) => value === reason);
  return entry ? entry[0] : "UNKNOWN";
}
