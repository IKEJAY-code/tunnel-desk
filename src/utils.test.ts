import { describe, expect, it } from "vitest";
import type { TFunction } from "i18next";
import {
  errorTranslationKey,
  formatDuration,
  formatRetryCountdown,
  idleRuntime,
  isActiveState,
  isPublicListenAddress,
} from "./utils";

describe("tunnel presentation helpers", () => {
  it("uses the same eight-state model as the backend", () => {
    expect(isActiveState("connecting")).toBe(true);
    expect(isActiveState("connected")).toBe(true);
    expect(isActiveState("reconnecting")).toBe(true);
    expect(isActiveState("awaitingAuthentication")).toBe(true);
    expect(isActiveState("failed")).toBe(false);
    expect(idleRuntime("one").state).toBe("idle");
  });

  it("identifies public wildcard listeners", () => {
    expect(isPublicListenAddress("0.0.0.0")).toBe(true);
    expect(isPublicListenAddress("::")).toBe(true);
    expect(isPublicListenAddress("[::]")).toBe(true);
    expect(isPublicListenAddress("127.0.0.1")).toBe(false);
  });

  it("formats uptime without negative values", () => {
    const translate = (key: string, values?: Record<string, unknown>) =>
      `${key}:${JSON.stringify(values ?? {})}`;
    expect(
      formatDuration(
        "2026-01-01T00:00:00.000Z",
        Date.parse("2026-01-01T00:02:30Z"),
        translate as TFunction,
      ),
    ).toContain("minutes");
    expect(
      formatDuration(
        "2026-01-02T00:00:00.000Z",
        Date.parse("2026-01-01T00:00:00Z"),
        translate as TFunction,
      ),
    ).toContain('"count":0');
  });

  it("maps backend error codes to internationalization keys", () => {
    expect(errorTranslationKey("permission_denied")).toBe(
      "errors.permission_denied",
    );
    expect(errorTranslationKey(null)).toBe("errors.generic");
  });

  it("formats a bounded reconnect countdown", () => {
    const translate = (key: string, values?: Record<string, unknown>) =>
      `${key}:${JSON.stringify(values ?? {})}`;
    expect(
      formatRetryCountdown(
        "2026-07-26T12:00:05.000Z",
        Date.parse("2026-07-26T12:00:01.100Z"),
        translate as TFunction,
      ),
    ).toContain('"count":4');
    expect(
      formatRetryCountdown(
        "2026-07-26T12:00:00.000Z",
        Date.parse("2026-07-26T12:00:01.000Z"),
        translate as TFunction,
      ),
    ).toContain('"count":0');
  });
});
