import { DurableObject } from "cloudflare:workers";
import type { Env } from "./env";

export const MINUTE_MS = 60_000;
export const HOUR_MS = 3_600_000;
export const DAY_MS = 86_400_000;

interface Bucket {
  w: number;
  n: number;
}

/**
 * Fixed-window counters for one client IP key, IPv6 /48 or APNs token hash
 * (one object per key, `idFromName(key)`).
 * State lives at most until the end of the next UTC day: then an alarm deletes it.
 */
export class IpLimiter extends DurableObject<Env> {
  private tail: Promise<void> = Promise.resolve();

  /** Runs state changes one at a time: reads and writes never interleave. */
  private async locked<T>(run: () => Promise<T>): Promise<T> {
    const previous = this.tail;
    let release!: () => void;
    this.tail = new Promise<void>((resolve) => {
      release = resolve;
    });
    await previous;
    try {
      return await run();
    } finally {
      release();
    }
  }

  /** Counts one event; false (and not counted) when `limit` is reached in this window. */
  async hit(bucket: string, limit: number, windowMs: number): Promise<boolean> {
    return this.locked(async () => {
      const now = Date.now();
      const w = Math.floor(now / windowMs);
      const rec = await this.ctx.storage.get<Bucket>(bucket);
      const cur: Bucket = rec && rec.w === w ? rec : { w, n: 0 };
      if (cur.n >= limit) return false;
      cur.n += 1;
      await this.ctx.storage.put(bucket, cur);
      if ((await this.ctx.storage.getAlarm()) === null) {
        await this.ctx.storage.setAlarm((Math.floor(now / DAY_MS) + 1) * DAY_MS);
      }
      return true;
    });
  }

  /** True when `bucket` is still below `limit` in this window; counts nothing. */
  async under(bucket: string, limit: number, windowMs: number): Promise<boolean> {
    return this.locked(async () => {
      const w = Math.floor(Date.now() / windowMs);
      const rec = await this.ctx.storage.get<Bucket>(bucket);
      return !rec || rec.w !== w || rec.n < limit;
    });
  }

  async alarm(): Promise<void> {
    await this.ctx.storage.deleteAll();
  }
}
