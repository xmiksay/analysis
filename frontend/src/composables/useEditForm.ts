import { computed, ref, type Ref } from "vue";
import { sameValue } from "@/forms/patch";
import { useForm } from "./useForm";
import { useUnsavedGuard } from "./useUnsavedGuard";

const clone = <M>(m: M): M => JSON.parse(JSON.stringify(m)) as M;

/**
 * An edit form's state: the model it started from, the edited model, the unsaved-changes guard and the submit
 * action (field errors via `useForm`). Models are plain JSON values. `compared` maps a model to what makes it
 * different (e.g. a keyword list, not its spacing); the model itself by default.
 */
export function useEditForm<M extends object>(compared: (m: M) => unknown = (m) => m) {
  const form = useForm();
  const original = ref(null) as Ref<M | null>;
  const model = ref(null) as Ref<M | null>;
  /** Set once saved: the navigation away must not ask. */
  const done = ref(false);
  const dirty = computed(
    () =>
      !done.value &&
      original.value !== null &&
      model.value !== null &&
      !sameValue(compared(original.value), compared(model.value)),
  );
  useUnsavedGuard(dirty);

  function start(m: M): void {
    original.value = clone(m);
    model.value = clone(m);
    done.value = false;
  }

  /** Runs `save` with the edited model; on success disarms the guard and runs `then` (usually a navigation). */
  async function submit(save: (m: M, original: M) => Promise<unknown>, then: () => unknown): Promise<void> {
    const m = model.value;
    const o = original.value;
    if (!m || !o) return;
    if (await form.run(() => save(m, o))) {
      done.value = true;
      await then();
    }
  }

  return { ...form, original, model, dirty, start, submit };
}
