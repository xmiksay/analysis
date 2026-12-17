import { describe, expect, it } from "vitest";
import { baseOrigin } from "./host";

describe("baseOrigin", () => {
  it("drops the space label, keeping the port", () => {
    expect(baseOrigin({ protocol: "http:", host: "acme.analysis.localhost:5173" })).toBe(
      "http://analysis.localhost:5173",
    );
  });

  it("keeps a host without a label to drop", () => {
    expect(baseOrigin({ protocol: "https:", host: "localhost" })).toBe("https://localhost");
  });
});
