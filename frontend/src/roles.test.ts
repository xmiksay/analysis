import { describe, expect, it } from "vitest";
import { atLeast, lower, rolesUpTo } from "./roles";

describe("roles", () => {
  it("orders viewer < editor < admin < owner", () => {
    expect(atLeast("admin", "editor")).toBe(true);
    expect(atLeast("admin", "admin")).toBe(true);
    expect(atLeast("editor", "admin")).toBe(false);
    expect(atLeast(null, "viewer")).toBe(false);
  });

  it("lists the roles up to a maximum", () => {
    expect(rolesUpTo("editor")).toEqual(["viewer", "editor"]);
    expect(rolesUpTo("owner")).toHaveLength(4);
  });

  it("picks the lower role", () => {
    expect(lower("owner", "admin")).toBe("admin");
    expect(lower("viewer", "admin")).toBe("viewer");
  });
});
