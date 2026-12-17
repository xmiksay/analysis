import { createI18n } from "vue-i18n";
import cs from "@/locales/cs.json";
import en from "@/locales/en.json";

export const LOCALES = ["cs", "en"] as const;
export type Locale = (typeof LOCALES)[number];

const STORAGE_KEY = "analysis.locale";

const isLocale = (v: string | null | undefined): v is Locale => LOCALES.includes(v as Locale);

/** The stored choice, else the first browser language we have, else English. */
export function detectLocale(stored: string | null, languages: readonly string[]): Locale {
  if (isLocale(stored)) return stored;
  for (const lang of languages) {
    const base = lang.toLowerCase().split("-")[0];
    if (isLocale(base)) return base;
  }
  return "en";
}

// Storage can throw (privacy mode, blocked site data): the choice is then just not remembered.
function readStored(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

export const i18n = createI18n({
  legacy: false,
  locale: detectLocale(readStored(), navigator.languages ?? []),
  fallbackLocale: "en",
  messages: { cs, en },
});

export function setLocale(locale: Locale): void {
  i18n.global.locale.value = locale;
  document.documentElement.lang = locale;
  try {
    localStorage.setItem(STORAGE_KEY, locale);
  } catch {
    // See readStored.
  }
}
