// Times chosen by the user: sending later, reminders, names of automatic backups.
const two = (n: number) => String(n).padStart(2, "0");

/** Value of a `datetime-local` field. */
export function toLocalInput(d: Date): string {
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}T${two(d.getHours())}:${two(d.getMinutes())}`;
}

/** Unix time of a `datetime-local` value (local time); null when it is not a date. */
export function fromLocalInput(value: string): number | null {
  const m = /^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d)/.exec(value);
  if (!m) return null;
  const [y, mo, d, h, mi] = m.slice(1).map(Number);
  return Math.floor(new Date(y, mo - 1, d, h, mi).getTime() / 1000);
}

/** Next morning at 8:00: also when it is still before 8:00 today. */
export function nextMorning(now: Date): Date {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 8, 0);
}

/** Local time in the name of an automatic backup (see backup.rs). */
export function backupStamp(d: Date): string {
  return `${toLocalInput(d).replace("T", "-").replace(":", "")}${two(d.getSeconds())}`;
}
