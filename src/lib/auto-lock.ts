/** Locking after a time without keyboard or mouse use. 0 is never. */
export const LOCK_AFTER = [0, 5, 15, 30, 60] as const;
const KEY = "batmail.autoLock";

export const lockAfter = (): number => {
  const n = Number(localStorage.getItem(KEY));
  return (LOCK_AFTER as readonly number[]).includes(n) ? n : 0;
};
export const setLockAfter = (minutes: number): void => localStorage.setItem(KEY, String(minutes));

export class IdleClock {
  private last: number;
  constructor(private readonly now: () => number = Date.now) { this.last = now(); }
  touch(): void { this.last = this.now(); }
  expired(minutes: number): boolean { return minutes > 0 && this.now() - this.last >= minutes * 60_000; }
}
