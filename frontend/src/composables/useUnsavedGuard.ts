import { onBeforeUnmount, onMounted, type Ref } from "vue";
import { useI18n } from "vue-i18n";
import { onBeforeRouteLeave } from "vue-router";

/**
 * Asks before leaving a form with unsaved changes: in-app navigation (route leave) and closing / reloading the
 * tab (`beforeunload`, the browser's own prompt). A successful save clears `dirty` before navigating away.
 */
export function useUnsavedGuard(dirty: Ref<boolean>) {
  const { t } = useI18n();

  onBeforeRouteLeave(() => !dirty.value || window.confirm(t("forms.unsaved")));

  function onBeforeUnload(event: BeforeUnloadEvent) {
    if (!dirty.value) return;
    event.preventDefault();
    // Older browsers show the prompt only when returnValue is set.
    event.returnValue = "";
  }
  onMounted(() => window.addEventListener("beforeunload", onBeforeUnload));
  onBeforeUnmount(() => window.removeEventListener("beforeunload", onBeforeUnload));
}
