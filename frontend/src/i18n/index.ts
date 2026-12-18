import { createI18n } from "vue-i18n";

export const LOCALES = ["cs", "en"] as const;
export type Locale = (typeof LOCALES)[number];

export type Messages = { [key: string]: string | Messages };

/** `locales/{locale}/{namespace}.json`: one file per top-level namespace, merged into one tree per locale. */
const files = import.meta.glob<Messages>("../locales/*/*.json", { eager: true, import: "default" });

export function mergeLocales(found: Record<string, Messages>): Record<string, Messages> {
  const out: Record<string, Messages> = {};
  for (const [path, tree] of Object.entries(found)) {
    const [, locale, ns] = /\/([^/]+)\/([^/]+)\.json$/.exec(path) ?? [];
    if (locale && ns) (out[locale] ??= {})[ns] = tree;
  }
  return out;
}

export const messages = mergeLocales(files) as Record<Locale, Messages>;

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
  messages,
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
