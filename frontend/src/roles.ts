import type { Role } from "@/api/types";

/** Ascending: every role can do what the ones before it can. */
export const ROLES: readonly Role[] = ["viewer", "editor", "admin", "owner"];

const rank = (role: Role) => ROLES.indexOf(role);

export function atLeast(role: Role | null | undefined, min: Role): boolean {
  return role != null && rank(role) >= rank(min);
}

/** Roles up to and including `max`. */
export function rolesUpTo(max: Role): Role[] {
  return ROLES.slice(0, rank(max) + 1);
}

export function lower(a: Role, b: Role): Role {
  return rank(a) <= rank(b) ? a : b;
}
