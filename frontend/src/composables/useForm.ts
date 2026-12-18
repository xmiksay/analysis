import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "./useAction";

/** `useAction` for a form: a `validation` error's reasons go next to their fields, the form gets a summary. */
export function useForm() {
  const action = useAction();
  const { t, te } = useI18n();

  /** The localized reason of a field (`name`, or a path inside it such as `sources[0].url`); "" when fine. */
  function fieldError(name: string): string {
    const reason = action.error.value?.fields[name];
    if (!reason) return "";
    if (te(`errors.fields.${name}.${reason}`)) return t(`errors.fields.${name}.${reason}`);
    return te(`errors.reasons.${reason}`) ? t(`errors.reasons.${reason}`) : t("errors.reasons.invalid");
  }

  /** Field paths with an error that start with `prefix` (the rows of a list editor). */
  function fieldErrors(prefix: string): Record<string, string> {
    const fields = action.error.value?.fields ?? {};
    return Object.fromEntries(Object.keys(fields).filter((k) => k.startsWith(prefix)).map((k) => [k, fieldError(k)]));
  }

  const formMessage = computed(() => {
    const e = action.error.value;
    if (e && Object.keys(e.fields).length) return t("errors.validation");
    return action.message.value;
  });

  return { ...action, fieldError, fieldErrors, formMessage };
}

export type FormAction = ReturnType<typeof useForm>;
