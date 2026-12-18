<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import { useAction } from "@/composables/useAction";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSourcesStore } from "@/stores/sources";

/** A domain's source record, or its defaults (`configured: false`); editors edit, delete and refetch its articles. */
const props = defineProps<{ domain: string }>();
const { t, locale } = useI18n();
const store = useSourcesStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const remove = useAction();
const refetch = useAction();
/** How many articles the last domain-wide refetch queued. */
const queued = ref<number | null>(null);

const s = computed(() => (store.detail?.domain === props.domain ? store.detail : null));

async function onRefetch() {
  queued.value = null;
  await refetch.run(async () => (queued.value = await store.refetch(props.domain)));
}

/** A typed domain (`www.`, case, IDN) is shown under its normalized name, the one the API answers with. */
async function open(domain: string): Promise<void> {
  queued.value = null;
  if (!(await load.run(() => store.loadDetail(domain)))) return;
  const normalized = store.detail?.domain;
  if (normalized && normalized !== domain && domain === props.domain) await router.replace({ name: "source", params: { domain: normalized } });
}

watch(() => props.domain, (domain) => void open(domain), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!s">
    <article v-if="s" class="space-y-6">
      <DetailHeader :title="s.domain">
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="`/sources/${s.domain}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <ConfirmButton :message="t('sources.confirmRefetch', { domain: s.domain })" :danger="false" :disabled="refetch.busy.value" data-test="refetch" @confirm="onRefetch">
            {{ t("sources.refetch") }}
          </ConfirmButton>
          <ConfirmButton
            v-if="s.configured"
            :message="t('sources.confirmDelete', { domain: s.domain })"
            :disabled="remove.busy.value"
            data-test="delete"
            @confirm="remove.run(() => store.remove(domain))"
          >
            {{ t("sources.delete") }}
          </ConfirmButton>
          <p v-if="refetch.message.value || remove.message.value" class="error w-full" role="alert" data-test="action-error">
            {{ refetch.message.value || remove.message.value }}
          </p>
          <p v-else-if="queued !== null" class="w-full text-sm" role="status" data-test="refetch-result">{{ t("sources.refetched", { n: queued }) }}</p>
        </template>
        <Badge :tone="TONES.sourceRelevance[s.relevance]" data-test="relevance">{{ t(`sourceRelevance.${s.relevance}`) }}</Badge>
        <span v-if="!s.configured" data-test="defaults">{{ t("sources.notConfigured") }}</span>
        <span v-else-if="s.updated_at">{{ t("content.updated", { at: formatDate(s.updated_at, locale) }) }}</span>
        <RouterLink :to="{ path: '/news', query: { domain: s.domain } }" class="link" data-test="source-news">{{ t("sources.news") }}</RouterLink>
      </DetailHeader>

      <dl class="grid gap-x-6 gap-y-3 text-sm sm:grid-cols-[auto_1fr]" data-test="settings">
        <dt class="text-slate-500">{{ t("sources.fetchArticles") }}</dt>
        <dd data-test="fetch">{{ s.fetch_articles && s.relevance !== "ignore" ? t("sources.yes") : t("sources.no") }}</dd>
        <dt class="text-slate-500">{{ t("sources.images") }}</dt>
        <dd>
          {{ t(`sources.imagesMode.${s.images}`) }}
          <span class="block text-xs text-slate-500">{{ t(`sources.imagesExplain.${s.images}`) }}</span>
        </dd>
        <dt class="text-slate-500">{{ t("sources.tryMd") }}</dt>
        <dd>{{ s.try_md_variant ? t("sources.yes") : t("sources.no") }}</dd>
        <dt class="text-slate-500">{{ t("sources.include") }}</dt>
        <dd>
          <code v-for="(sel, i) in s.include" :key="i" class="mr-2 inline-block">{{ sel }}</code>
          <span v-if="!s.include.length" class="text-slate-500">{{ t("sources.wholePage") }}</span>
        </dd>
        <dt class="text-slate-500">{{ t("sources.exclude") }}</dt>
        <dd>
          <code v-for="(sel, i) in s.exclude" :key="i" class="mr-2 inline-block">{{ sel }}</code>
          <span v-if="!s.exclude.length" class="text-slate-500">—</span>
        </dd>
        <dt class="text-slate-500">{{ t("sources.userAgent") }}</dt>
        <dd><code v-if="s.user_agent">{{ s.user_agent }}</code><span v-else class="text-slate-500">{{ t("sources.defaultHeader") }}</span></dd>
        <dt class="text-slate-500">{{ t("sources.acceptLanguage") }}</dt>
        <dd><code v-if="s.accept_language">{{ s.accept_language }}</code><span v-else class="text-slate-500">—</span></dd>
      </dl>
    </article>
  </LoadState>
</template>
