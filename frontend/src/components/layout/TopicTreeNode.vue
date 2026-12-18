<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { TopicNode } from "@/content/tree";
import { topicPath } from "@/content/links";

const props = defineProps<{ node: TopicNode; collapsed: ReadonlySet<string>; current: string | null }>();
const emit = defineEmits<{ toggle: [id: string] }>();
const { t } = useI18n();

const id = computed(() => props.node.topic.id);
const open = computed(() => !props.collapsed.has(id.value));
const isCurrent = computed(() => props.node.topic.slug === props.current);
</script>

<template>
  <li :data-test="`topic-${node.topic.slug}`">
    <div class="flex items-center gap-1">
      <button
        v-if="node.children.length"
        type="button"
        class="w-5 shrink-0 text-slate-500"
        data-test="toggle"
        :aria-expanded="open"
        :aria-label="t(open ? 'topics.collapse' : 'topics.expand', { title: node.topic.title })"
        @click="emit('toggle', id)"
      >
        {{ open ? "▾" : "▸" }}
      </button>
      <span v-else class="w-5 shrink-0"></span>
      <RouterLink
        :to="topicPath(node.topic.slug)"
        class="min-w-0 flex-1 truncate rounded px-1 py-0.5 hover:bg-slate-200 dark:hover:bg-slate-800"
        :class="{ 'bg-slate-200 font-semibold dark:bg-slate-800': isCurrent }"
        :aria-current="isCurrent ? 'page' : undefined"
        :title="node.topic.title"
      >
        {{ node.topic.title }}
      </RouterLink>
    </div>
    <ul v-if="node.children.length && open" class="ml-3 border-l border-slate-200 pl-1 dark:border-slate-800">
      <TopicTreeNode
        v-for="child in node.children"
        :key="child.topic.id"
        :node="child"
        :collapsed="collapsed"
        :current="current"
        @toggle="emit('toggle', $event)"
      />
    </ul>
  </li>
</template>
