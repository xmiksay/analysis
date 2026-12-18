<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import { useAction } from "@/composables/useAction";
import { ancestorIds } from "@/content/tree";
import { readJson, writeJson } from "@/storage";
import { useContextStore } from "@/stores/context";
import { useTopicsStore } from "@/stores/topics";
import TopicTreeNode from "./TopicTreeNode.vue";

const COLLAPSED_KEY = "analysis.topics.collapsed";

const { t } = useI18n();
const route = useRoute();
const store = useTopicsStore();
const context = useContextStore();
const { message, run } = useAction();

/** Collapsed topic ids, remembered per browser. */
const collapsed = ref(new Set(readJson<string[]>(COLLAPSED_KEY, [])));

const current = computed(() =>
  route.path.toLowerCase().startsWith("/topics/") && typeof route.params.slug === "string" ? route.params.slug : null,
);

function toggle(id: string) {
  const next = new Set(collapsed.value);
  if (!next.delete(id)) next.add(id);
  collapsed.value = next;
  writeJson(COLLAPSED_KEY, [...next]);
}

// The open topic is always visible: its collapsed ancestors open (not remembered).
watch(
  [current, () => store.topics],
  ([slug]) => {
    if (!slug) return;
    const ancestors = ancestorIds(store.topics, slug);
    if (ancestors.some((id) => collapsed.value.has(id))) {
      collapsed.value = new Set([...collapsed.value].filter((id) => !ancestors.includes(id)));
    }
  },
  { immediate: true },
);

onMounted(() => void run(() => store.load()));
</script>

<template>
  <nav :aria-label="t('topics.title')" class="space-y-2 text-sm" data-test="topic-tree">
    <div class="flex items-center gap-2">
      <h2 class="flex-1 text-xs font-semibold tracking-wide text-slate-500 uppercase">{{ t("topics.title") }}</h2>
      <RouterLink
        v-if="context.can('editor')"
        to="/new/topic"
        class="btn px-2 py-0 text-xs"
        :title="t('topics.new')"
        data-test="new-topic"
      >
        + {{ t("topics.newShort") }}
      </RouterLink>
    </div>
    <p v-if="message" class="error">{{ message }}</p>
    <ul v-if="store.tree.length">
      <TopicTreeNode
        v-for="node in store.tree"
        :key="node.topic.id"
        :node="node"
        :collapsed="collapsed"
        :current="current"
        @toggle="toggle"
      />
    </ul>
    <p v-else-if="!message" class="text-slate-500">{{ t("topics.none") }}</p>
  </nav>
</template>
