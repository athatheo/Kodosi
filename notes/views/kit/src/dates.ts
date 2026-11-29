// Calendar days as `YYYY-MM-DD` in the device's local time zone.

const pad = (value: number) => String(value).padStart(2, "0");

export function dayOf(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Uses noon so that daylight saving shifts never land on a different day. */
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
