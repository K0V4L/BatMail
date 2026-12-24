import { afterEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_INTERVAL, Scheduler, parseInterval, singleFlight } from "../src/mailcheck";

describe("parseInterval", () => {
  it("accepts the offered intervals and falls back to the default", () => {
    expect(parseInterval("0")).toBe(0);
    expect(parseInterval("15")).toBe(15);
    expect(parseInterval(null)).toBe(DEFAULT_INTERVAL);
    expect(parseInterval("")).toBe(DEFAULT_INTERVAL);
    expect(parseInterval("7")).toBe(DEFAULT_INTERVAL);
    expect(parseInterval("abc")).toBe(DEFAULT_INTERVAL);
  });
});

describe("singleFlight", () => {
  it("shares one running sync and allows the next one afterwards", async () => {
    let calls = 0;
    let release!: () => void;
    const run = singleFlight(() => { calls++; return new Promise<number>((r) => { release = () => r(calls); }); });
    const a = run();
    const b = run();
    expect(a).toBe(b);
    expect(run.running()).toBe(a);
    release();
    expect(await a).toBe(1);
    expect(run.running()).toBeNull();
    const c = run();
    release();
    expect(await c).toBe(2);
  });

  it("allows a retry after a failure", async () => {
    let n = 0;
    const run = singleFlight(async () => { if (n++ === 0) throw new Error("x"); return "ok"; });
    await expect(run()).rejects.toThrow("x");
    await expect(run()).resolves.toBe("ok");
  });
});

describe("Scheduler", () => {
  afterEach(() => vi.useRealTimers());
  it("ticks every N minutes, restarts with a new interval and stops at 0", () => {
    vi.useFakeTimers();
    const tick = vi.fn();
    const s = new Scheduler(tick);
    s.restart(5);
    vi.advanceTimersByTime(10 * 60_000);
    expect(tick).toHaveBeenCalledTimes(2);
    s.restart(1);
    vi.advanceTimersByTime(3 * 60_000);
    expect(tick).toHaveBeenCalledTimes(5);
    s.restart(0);
    expect(s.running).toBe(false);
    vi.advanceTimersByTime(60 * 60_000);
    expect(tick).toHaveBeenCalledTimes(5);
  });
});
