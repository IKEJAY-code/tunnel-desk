import { describe, expect, it } from "vitest";
import { createLogDateFormatter, toIntlLocale } from "./logFormatting";

describe("log formatting", () => {
  it("maps application languages to valid BCP-47 locales", () => {
    expect(toIntlLocale("zhCn")).toBe("zh-CN");
    expect(toIntlLocale("en")).toBe("en-US");
  });

  it("formats a Chinese timestamp without throwing", () => {
    const formatter = createLogDateFormatter("zhCn");

    expect(() =>
      formatter.format(new Date("2026-07-26T12:34:56Z")),
    ).not.toThrow();
  });

  it("uses a safe English fallback for an unknown language", () => {
    expect(toIntlLocale("unexpected")).toBe("en-US");
  });
});
