<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import VersionHistory from "@/components/content/VersionHistory.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSkillsStore } from "@/stores/skills";

const props = defineProps<{ slug: string }>();
const { t, locale } = useI18n();
const store = useSkillsStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const remove = useAction();

const s = computed(() => (store.detail?.slug === props.slug ? store.detail : null));
const history = computed(() => store.versions(props.slug));

async function onDelete() {
  if (await remove.run(() => store.remove(props.slug))) await router.push("/skills");
}

watch(() => props.slug, (slug) => void load.run(() => store.loadDetail(slug)), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!s">
    <article v-if="s" class="space-y-6">
      <DetailHeader :title="s.name">
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="`/skills/${slug}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <ConfirmButton :message="t('skills.confirmDelete', { name: s.name })" :disabled="remove.busy.value" data-test="delete" @confirm="onDelete">
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="remove.message.value" class="error w-full" role="alert">{{ remove.message.value }}</p>
        </template>
        <code>{{ s.slug }}</code>
        <span>{{ t("content.updated", { at: formatDate(s.updated_at, locale) }) }}</span>
        <span data-test="author">{{ s.author.label }}</span>
      </DetailHeader>
      <p class="rounded bg-slate-100 p-4 text-sm dark:bg-slate-900" data-test="description">{{ s.description }}</p>
      <Markdown :source="s.body" data-test="body" />
      <VersionHistory :source="history">
        <template #rendered="{ version }">
          <p class="font-semibold">{{ version.name }}</p>
          <p class="text-sm">{{ version.description }}</p>
          <Markdown :source="version.body" />
        </template>
      </VersionHistory>
    </article>
  </LoadState>
</template>
