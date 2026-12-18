import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ApiError } from "@/api/client";

/** Runs a user action, tracking `busy` and turning an API failure into a localized message. */
export function useAction() {
  const { t, te } = useI18n();
  const busy = ref(false);
  const error = ref<ApiError | null>(null);

  const message = computed(() => {
    const e = error.value;
    if (!e) return "";
    // A validation error: the most specific message we have for its first field's reason.
    const [field, reason] = Object.entries(e.fields)[0] ?? [];
    if (field && te(`errors.fields.${field}.${reason}`)) return t(`errors.fields.${field}.${reason}`);
    if (reason && te(`errors.reasons.${reason}`)) return t(`errors.reasons.${reason}`);
    return te(`errors.${e.code}`) ? t(`errors.${e.code}`) : t("errors.generic");
  });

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
      if (mine === seq) error.value = e instanceof ApiError ? e : new ApiError(0, "generic");
      return false;
    } finally {
      if (mine === seq) busy.value = false;
    }
  }

  return { busy, error, message, run };
}
