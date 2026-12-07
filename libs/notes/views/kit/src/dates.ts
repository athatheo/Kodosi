import { language, say } from "@notes/words";

export type DateRange = "all" | "today" | "week" | "month" | "older";

const pad = (value: number) => String(value).padStart(2, "0");

export function dayOf(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Noon keeps daylight saving shifts on the same calendar day. */
export function dateOf(day: string): Date {
  const [year, month, date] = day.split("-").map(Number);
  return new Date(year ?? 1970, (month ?? 1) - 1, date ?? 1, 12);
}

export function later(day: string, days: number): string {
  const date = dateOf(day);
  date.setDate(date.getDate() + days);
  return dayOf(date);
}

export function mondayOf(day: string): string {
  return later(day, -((dateOf(day).getDay() + 6) % 7));
}

function daysAgo(timestamp: number, todayDay: string): number {
  if (timestamp <= 0) return 99999;
  const itemDay = dayOf(new Date(timestamp));
  const diff = dateOf(todayDay).getTime() - dateOf(itemDay).getTime();
  return Math.round(diff / 86_400_000);
}

export function dateBucket(timestamp: number, todayDay: string): string {
  if (timestamp <= 0) return "older";
  const ago = daysAgo(timestamp, todayDay);
  if (ago <= 0) return "today";
  if (ago === 1) return "yesterday";
  if (ago <= 7) return "week";
  if (ago <= 30) return "month";
  const date = new Date(timestamp);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}`;
}

export function bucketLabel(bucket: string): string {
  switch (bucket) {
    case "pinned":
      return say("Pinned");
    case "today":
      return say("Today");
    case "yesterday":
      return say("Yesterday");
    case "week":
      return say("Previous 7 Days");
    case "month":
      return say("Previous 30 Days");
    case "older":
      return say("Earlier");
    default: {
      const [year, month] = bucket.split("-").map(Number);
      if (!year || !month) return bucket;
      return new Intl.DateTimeFormat(language(), { month: "long", year: "numeric" }).format(
        new Date(year, month - 1, 15, 12),
      );
    }
  }
}

export function matchesDateRange(timestamp: number, range: DateRange, todayDay: string): boolean {
  if (range === "all") return true;
  if (timestamp <= 0) return range === "older";
  const ago = daysAgo(timestamp, todayDay);
  switch (range) {
    case "today":
      return ago <= 0;
    case "week":
      return ago >= 0 && ago <= 7;
    case "month":
      return ago >= 0 && ago <= 30;
    case "older":
      return ago > 30;
  }
}

let cachedLang = "";
let fmtTime: Intl.DateTimeFormat | undefined;
let fmtWeekday: Intl.DateTimeFormat | undefined;
let fmtDate: Intl.DateTimeFormat | undefined;
let fmtFull: Intl.DateTimeFormat | undefined;

function dateFormatters() {
  const lang = language();
  if (lang !== cachedLang || !fmtTime || !fmtWeekday || !fmtDate || !fmtFull) {
    cachedLang = lang;
    fmtTime = new Intl.DateTimeFormat(lang, { hour: "2-digit", minute: "2-digit" });
    fmtWeekday = new Intl.DateTimeFormat(lang, { weekday: "long" });
    fmtDate = new Intl.DateTimeFormat(lang, { day: "2-digit", month: "2-digit", year: "numeric" });
    fmtFull = new Intl.DateTimeFormat(lang, { dateStyle: "long", timeStyle: "short" });
  }
  return { fmtTime, fmtWeekday, fmtDate, fmtFull };
}

export function formatShortTime(timestamp: number, todayDay: string, dateOnly = false): string {
  if (timestamp <= 0) return "";
  const date = new Date(timestamp);
  const ago = daysAgo(timestamp, todayDay);
  const { fmtTime, fmtWeekday, fmtDate } = dateFormatters();
  if (ago <= 0) {
    if (dateOnly) return say("Today");
    return fmtTime.format(date);
  }
  if (ago === 1) return say("Yesterday");
  if (ago > 1 && ago <= 6) {
    return fmtWeekday.format(date);
  }
  return fmtDate.format(date);
}

export function formatFullDateTime(timestamp: number): string {
  if (timestamp <= 0) return "";
  return dateFormatters().fmtFull.format(new Date(timestamp));
}

export function formatDayHeading(day: string): {
  number: string;
  monthShort: string;
  weekday: string;
  weekdayShort: string;
  month: string;
} {
  const date = dateOf(day);
  const lang = language();
  return {
    number: String(date.getDate()),
    monthShort: new Intl.DateTimeFormat(lang, { month: "short" })
      .format(date)
      .replace(/\.$/, "")
      .toUpperCase(),
    weekday: new Intl.DateTimeFormat(lang, { weekday: "long" }).format(date),
    weekdayShort: new Intl.DateTimeFormat(lang, { weekday: "short" }).format(date),
    month: new Intl.DateTimeFormat(lang, { month: "long", year: "numeric" }).format(date),
  };
}

export interface CalendarCell {
  readonly day: string;
  readonly num: number;
  readonly inMonth: boolean;
}

export function monthLabel(year: number, monthIndex: number): string {
  return new Intl.DateTimeFormat(language(), { month: "long", year: "numeric" }).format(
    new Date(year, monthIndex, 15, 12),
  );
}

export function weekdayLetters(): string[] {
  const fmt = new Intl.DateTimeFormat(language(), { weekday: "narrow" });
  // 2024-01-01 is a Monday.
  return Array.from({ length: 7 }, (_, i) => fmt.format(new Date(2024, 0, 1 + i, 12)));
}

export function monthGrid(year: number, monthIndex: number): CalendarCell[] {
  const first = new Date(year, monthIndex, 1, 12);
  const offset = (first.getDay() + 6) % 7; // Monday = 0
  const daysInMonth = new Date(year, monthIndex + 1, 0, 12).getDate();
  const total = Math.ceil((offset + daysInMonth) / 7) * 7;
  const cells: CalendarCell[] = [];
  for (let i = 0; i < total; i += 1) {
    const d = new Date(year, monthIndex, 1 - offset + i, 12);
    cells.push({
      day: dayOf(d),
      num: d.getDate(),
      inMonth: d.getMonth() === monthIndex,
    });
  }
  return cells;
}
