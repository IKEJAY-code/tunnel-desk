import type { TunnelRuntime, TunnelState } from "./types";
import type { TFunction } from "i18next";

export function cx(
  ...values: Array<string | false | null | undefined>
): string {
  return values.filter(Boolean).join(" ");
}

export function idleRuntime(tunnelId: string): TunnelRuntime {
  return {
    tunnelId,
    state: "idle",
    pid: null,
    startedAt: null,
    connectedAt: null,
    stoppedAt: null,
    reconnectCount: 0,
    nextRetryAt: null,
    lastErrorCode: null,
    lastErrorDetail: null,
    localServiceReachable: null,
  };
}

export function isActiveState(state: TunnelState): boolean {
  return [
    "validating",
    "connecting",
    "awaitingAuthentication",
    "connected",
    "reconnecting",
    "stopping",
  ].includes(state);
}

export function isPublicListenAddress(address: string): boolean {
  const normalized = address.trim().toLowerCase();
  return ["0.0.0.0", "::", "[::]", "*"].includes(normalized);
}

export function formatDuration(
  start: string | null,
  now: number,
  t: TFunction,
): string {
  if (!start) return t("common.never");
  const seconds = Math.max(
    0,
    Math.floor((now - new Date(start).getTime()) / 1000),
  );
  if (seconds < 60) return t("time.seconds", { count: seconds });
  if (seconds < 3600)
    return t("time.minutes", { count: Math.floor(seconds / 60) });
  return t("time.hoursMinutes", {
    hours: Math.floor(seconds / 3600),
    minutes: Math.floor((seconds % 3600) / 60),
  });
}

export function formatRetryCountdown(
  nextRetryAt: string | null,
  now: number,
  t: TFunction,
): string {
  const seconds = nextRetryAt
    ? Math.max(0, Math.ceil((new Date(nextRetryAt).getTime() - now) / 1000))
    : 0;
  return t("time.seconds", { count: seconds });
}

export function errorTranslationKey(code: string | null): string {
  if (!code) return "errors.generic";
  return `errors.${code}`;
}
