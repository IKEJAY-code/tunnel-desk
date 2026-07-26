const logDateOptions: Intl.DateTimeFormatOptions = {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
};

export function toIntlLocale(language: string): string {
  if (language === "zhCn" || language.startsWith("zh-")) {
    return "zh-CN";
  }
  if (language === "en" || language.startsWith("en-")) {
    return "en-US";
  }
  return "en-US";
}

export function createLogDateFormatter(language: string): Intl.DateTimeFormat {
  return new Intl.DateTimeFormat(toIntlLocale(language), logDateOptions);
}
