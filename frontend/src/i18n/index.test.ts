import { describe, expect, it } from "vitest";
import { detectLocale } from ".";

describe("detectLocale", () => {
  it("prefers the stored choice", () => {
    expect(detectLocale("cs", ["en-US"])).toBe("cs");
  });

  it("ignores an unknown stored value", () => {
    expect(detectLocale("de", ["cs-CZ"])).toBe("cs");
  });

  it("takes the first supported browser language", () => {
    expect(detectLocale(null, ["de-DE", "CS", "en"])).toBe("cs");
  });

  it("falls back to English", () => {
    expect(detectLocale(null, ["de-DE"])).toBe("en");
    expect(detectLocale(null, [])).toBe("en");
  });
});
