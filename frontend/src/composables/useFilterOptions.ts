import { computed, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { TopicNode } from "@/content/tree";
import { useTagsStore } from "@/stores/tags";
import { useTopicsStore } from "@/stores/topics";

type Option = { value: string; label: string };

function flatten(nodes: TopicNode[], depth = 0): Option[] {
  return nodes.flatMap((n) => [
    { value: n.topic.slug, label: `${"  ".repeat(depth)}${n.topic.title}` },
    ...flatten(n.children, depth + 1),
  ]);
}

/** Select options shared by the list filters: topics (indented tree order), tags, and enum values by message prefix. */
export function useFilterOptions() {
  const { t } = useI18n();
  const topics = useTopicsStore();
  const tags = useTagsStore();

  const topicOptions = computed(() => flatten(topics.tree));
  const tagOptions = computed(() => tags.tags.map((tag) => ({ value: tag.slug, label: tag.name })));
  const enumOptions = (values: readonly string[], prefix: string): Option[] =>
    values.map((value) => ({ value, label: t(`${prefix}.${value}`) }));

  onMounted(() => {
    topics.load().catch(() => undefined);
    tags.load().catch(() => undefined);
  });

  return { topicOptions, tagOptions, enumOptions };
}
