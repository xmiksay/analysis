import { onBeforeUnmount, onMounted, type Ref } from "vue";
import { useI18n } from "vue-i18n";
import { onBeforeRouteLeave, onBeforeRouteUpdate } from "vue-router";

/**
 * Asks before leaving a form with unsaved changes: in-app navigation (route leave, or another record on the same
 * form, `/topics/a/edit` → `/topics/b/edit`, which reloads it) and closing / reloading the tab (`beforeunload`,
 * the browser's own prompt). A successful save clears `dirty` before navigating away.
 */
export function useUnsavedGuard(dirty: Ref<boolean>) {
  const { t } = useI18n();

  const leave = () => !dirty.value || window.confirm(t("forms.unsaved"));
  onBeforeRouteLeave(leave);
  // The forms reload on a path change only; a query / hash change keeps the edits.
  onBeforeRouteUpdate((to, from) => to.path === from.path || leave());

  function onBeforeUnload(event: BeforeUnloadEvent) {
    if (!dirty.value) return;
    event.preventDefault();
    // Older browsers show the prompt only when returnValue is set.
    event.returnValue = "";
  }
  onMounted(() => window.addEventListener("beforeunload", onBeforeUnload));
  onBeforeUnmount(() => window.removeEventListener("beforeunload", onBeforeUnload));
}
