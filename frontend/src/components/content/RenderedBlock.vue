<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import type { RenderKind } from "@/api/types";
import { mountBlock } from "@/markdown/blocks";
import { useBlockLabels } from "@/markdown/useBlockLabels";

/** One chart or diagram drawn from its block source outside a markdown text (series pages, topic series). */
const props = defineProps<{ kind: RenderKind; source: string }>();
const el = ref<HTMLElement | null>(null);
const labels = useBlockLabels();
let release = () => {};

watch(
  [el, () => props.kind, () => props.source],
  ([target, kind, source]) => {
    // Subscribed before the old one lets go: an unchanged source keeps its request.
    const old = release;
    release = () => {};
    if (target) {
      target.replaceChildren();
      release = mountBlock(target, kind, source, labels());
    }
    old();
  },
  { flush: "post" },
);
onBeforeUnmount(() => release());
</script>

<template>
  <div ref="el" class="md-render" :data-render="kind" data-test="rendered-block"></div>
</template>
