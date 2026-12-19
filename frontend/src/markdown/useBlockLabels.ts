import { useI18n } from "vue-i18n";
import type { BlockLabels } from "./blocks";

/** The localized texts of a drawn block (read when a block mounts, so a locale switch applies to the next one). */
export function useBlockLabels(): () => BlockLabels {
  const { t } = useI18n();
  return () => ({ chart: t("render.chart"), mermaid: t("render.mermaid"), loading: t("render.loading"), failed: t("render.failed") });
}
