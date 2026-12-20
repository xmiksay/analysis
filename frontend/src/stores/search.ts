import { defineStore } from "pinia";
import { get } from "@/api/client";
import type { SearchQuery } from "@/api/types";
import { pagedList } from "./paged";

export const SEARCH_PAGE = 20;

export const useSearchStore = defineStore("search", () =>
  pagedList((query: SearchQuery) => get("/api/search", { query }), (h) => `${h.space}:${h.kind}:${h.key}`, SEARCH_PAGE),
);
