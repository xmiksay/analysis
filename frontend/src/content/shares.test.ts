import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { choiceOf, expiryOf, expiryToSend, isExpired, pdfName } from "./shares";

const NOW = new Date(2026, 11, 19, 15, 30);
const DAY = 86_400_000;

describe("share expiry", () => {
  it("counts days from now, or never", () => {
    expect(expiryOf("7", "", NOW)).toBe(new Date(NOW.getTime() + 7 * DAY).toISOString());
    expect(expiryOf("30", "ignored", NOW)).toBe(new Date(NOW.getTime() + 30 * DAY).toISOString());
    expect(expiryOf("90", "", NOW)).toBe(new Date(NOW.getTime() + 90 * DAY).toISOString());
    expect(expiryOf("never", "", NOW)).toBeNull();
  });

  it("keeps a custom day valid through its last second (local time), so it reads as that day", () => {
    expect(expiryOf("custom", "2027-01-31", NOW)).toBe(new Date(2027, 0, 31, 23, 59, 59).toISOString());
    // Today is still in the future until its end.
    expect(expiryOf("custom", "2026-12-19", NOW)).toBe(new Date(2026, 11, 19, 23, 59, 59).toISOString());
    expect(expiryOf("custom", "2026-12-19", new Date(2026, 11, 20, 0, 0, 1))).toBeUndefined();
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

  it("refuses an unsendable expiry the way the server would", () => {
    expect(expiryToSend("never", "")).toBeNull();
    let err: unknown;
    try {
      expiryToSend("custom", "2020-01-01");
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 422, code: "validation", fields: { expires_at: "in_past" } });
  });

  it("starts an expiry change from the share's current expiry", () => {
    expect(choiceOf(null)).toEqual({ choice: "never", day: "" });
    expect(choiceOf(new Date(2027, 0, 31, 23, 59, 59).toISOString())).toEqual({ choice: "custom", day: "2027-01-31" });
  });
});

describe("PDF file name", () => {
  it("always ends in .pdf, from the server's name or the title", () => {
    expect(pdfName("Report.pdf", "t")).toBe("Report.pdf");
    expect(pdfName("Report.PDF", "t")).toBe("Report.PDF");
    expect(pdfName("evil.html", "t")).toBe("evil.html.pdf");
    expect(pdfName(null, "a/b\\c")).toBe("a-b-c.pdf");
    expect(pdfName(null, "  ")).toBe("document.pdf");
  });
});
