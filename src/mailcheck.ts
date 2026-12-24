/** "Get new mail" (The Bat!: F2): one sync at a time, shared by the toolbar, menu, shortcut,
 * the Accounts tab and the periodic check. */

const INTERVAL_KEY = "batmail.mailcheck.minutes";
export const INTERVALS = [0, 1, 5, 10, 15, 30, 60] as const;
export const DEFAULT_INTERVAL = 5;

/** Minutes between automatic checks; 0 = off. Unknown stored values fall back to the default. */
export function parseInterval(raw: string | null): number {
  const n = Number(raw);
  return raw !== null && raw !== "" && (INTERVALS as readonly number[]).includes(n) ? n : DEFAULT_INTERVAL;
}
export const checkInterval = (): number => parseInterval(localStorage.getItem(INTERVAL_KEY));
export function setCheckInterval(minutes: number): void {
  localStorage.setItem(INTERVAL_KEY, String(parseInterval(String(minutes))));
}

/**
 * Runs `task` at most once at a time: a call while one is running gets the same promise
 * instead of starting a second sync over the same database.
 */
export function singleFlight<T>(task: () => Promise<T>): (() => Promise<T>) & { running(): Promise<T> | null } {
  let running: Promise<T> | null = null;
  const run = () => {
    running ??= task().finally(() => { running = null; });
    return running;
  };
  return Object.assign(run, { running: () => running });
}

/** Periodic timer that can be restarted with a new interval (minutes, 0 = stopped). */
export class Scheduler {
  private timer: ReturnType<typeof setInterval> | null = null;
  constructor(private readonly tick: () => void) {}
  restart(minutes: number): void {
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = minutes > 0 ? setInterval(this.tick, minutes * 60_000) : null;
  }
  get running(): boolean {
    return this.timer !== null;
  }
}
