import { describe, expect, it } from "vitest";
import { expiryOf, isExpired } from "./shares";

const NOW = new Date(2026, 11, 19, 15, 30);
const DAY = 86_400_000;

describe("share expiry", () => {
  it("counts days from now, or never", () => {
    expect(expiryOf("7", "", NOW)).toBe(new Date(NOW.getTime() + 7 * DAY).toISOString());
    expect(expiryOf("30", "ignored", NOW)).toBe(new Date(NOW.getTime() + 30 * DAY).toISOString());
    expect(expiryOf("90", "", NOW)).toBe(new Date(NOW.getTime() + 90 * DAY).toISOString());
    expect(expiryOf("never", "", NOW)).toBeNull();
  });

  it("keeps a custom day valid through its end (local time)", () => {
    expect(expiryOf("custom", "2027-01-31", NOW)).toBe(new Date(2027, 1, 1).toISOString());
    // Today is still in the future until midnight.
    expect(expiryOf("custom", "2026-12-19", NOW)).toBe(new Date(2026, 11, 20).toISOString());
  });

  it("refuses a missing, malformed or past custom day", () => {
    expect(expiryOf("custom", "", NOW)).toBeUndefined();
    expect(expiryOf("custom", "31.1.2027", NOW)).toBeUndefined();
    expect(expiryOf("custom", "2026-12-18", NOW)).toBeUndefined();
  });

  it("tells an expired share", () => {
    expect(isExpired({ expires_at: null }, NOW)).toBe(false);
    expect(isExpired({ expires_at: new Date(NOW.getTime() - 1).toISOString() }, NOW)).toBe(true);
    expect(isExpired({ expires_at: new Date(NOW.getTime() + 1).toISOString() }, NOW)).toBe(false);
  });
});
