import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ApiError } from "@/api/client";

type Translate = { t: (key: string) => string; te: (key: string) => boolean };

/** The localized message of an API failure: a validation error's first field reason, else its code. */
export function errorMessage(e: ApiError, { t, te }: Translate): string {
  const [field, reason] = Object.entries(e.fields)[0] ?? [];
  if (field && te(`errors.fields.${field}.${reason}`)) return t(`errors.fields.${field}.${reason}`);
  if (reason && te(`errors.reasons.${reason}`)) return t(`errors.reasons.${reason}`);
  return te(`errors.${e.code}`) ? t(`errors.${e.code}`) : t("errors.generic");
}

/** Any thrown value as an `ApiError` (a non-API failure is `generic`). */
export const asApiError = (e: unknown): ApiError => (e instanceof ApiError ? e : new ApiError(0, "generic"));

/** Runs a user action, tracking `busy` and turning an API failure into a localized message. */
export function useAction() {
  const i18n = useI18n();
  const busy = ref(false);
  const error = ref<ApiError | null>(null);

  const message = computed(() => (error.value ? errorMessage(error.value, i18n) : ""));

  let seq = 0;

  /**
   * Resolves to false when the action failed (the error is then in `message`). A run superseded by a later one
   * leaves `busy` and `error` to that later run.
   */
  async function run(action: () => Promise<unknown>): Promise<boolean> {
    const mine = ++seq;
    busy.value = true;
    error.value = null;
    try {
      await action();
      return true;
    } catch (e) {
      if (mine === seq) error.value = asApiError(e);
      return false;
    } finally {
      if (mine === seq) busy.value = false;
    }
  }

  /** Forgets the state (another record opened): a run still in flight then leaves `busy` and `error` alone. */
  function reset(): void {
    seq++;
    busy.value = false;
    error.value = null;
  }

  return { busy, error, message, run, reset };
}
