<script setup lang="ts" generic="D extends VersionItem">
import { computed, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Badge from "@/components/content/Badge.vue";
import { useAction } from "@/composables/useAction";
import { VERSIONS_PAGE, type VersionItem, type VersionSource } from "@/content/versions";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useNoticeStore } from "@/stores/notice";
import { pagedList } from "@/stores/paged";
import DiffView from "./DiffView.vue";

/** A record's version history: the list, one version as a diff against its predecessor or rendered (the slot), and for editors its restore. */
const props = defineProps<{ source: VersionSource<D> }>();
defineSlots<{ rendered(props: { version: D }): unknown }>();
const { t, locale } = useI18n();
const context = useContextStore();
const notice = useNoticeStore();
const route = useRoute();
const list = useAction();
const more = useAction();
const open = useAction();
const restoring = useAction();

const versions = pagedList<VersionItem, object>((q) => props.source.list(q.offset, q.limit), (v) => v.id, VERSIONS_PAGE);
/** Version bodies by id; their texts never change, their `current` does: that is read from the list. */
let bodies = new Map<string, D>();

const selected = shallowRef<D | null>(null);
/** The version before the selected one (the list is newest first); null for the first version. */
const previous = shallowRef<D | null>(null);
const mode = ref<"rendered" | "diff">("diff");

const selectedIndex = computed(() => versions.items.value.findIndex((v) => v.id === selected.value?.id));
/** Whether the selected version is the current one, as the latest list says (a cached body's flag goes stale on a restore). */
const selectedCurrent = computed(() => versions.items.value[selectedIndex.value]?.current ?? selected.value?.current ?? false);

/** Bumped by every selection and source change: only the latest selection lands. */
let selecting = 0;

function body(id: string): Promise<D> {
  const cached = bodies.get(id);
  if (cached) return Promise.resolve(cached);
  return props.source.get(id).then((v) => (bodies.set(id, v), v));
}

/** The id of the version at `offset` (newest first), for the predecessor of the last one loaded. */
async function idAt(offset: number): Promise<string | null> {
  const page = await props.source.list(offset, 1);
  return page.items[0]?.id ?? null;
}

async function select(id: string): Promise<void> {
  const mine = ++selecting;
  const items = versions.items.value;
  const index = items.findIndex((v) => v.id === id);
  await open.run(async () => {
    // Past the loaded list's end the predecessor is fetched by its offset; there is none for the oldest version.
    let prevId = items[index + 1]?.id ?? null;
    if (!prevId && index + 1 < versions.total.value) prevId = await idAt(index + 1);
    const [v, p] = await Promise.all([body(id), prevId ? body(prevId) : Promise.resolve(null)]);
    if (mine !== selecting) return;
    selected.value = v;
    previous.value = p;
  });
}

const close = () => (selected.value = null);

function reload(): Promise<boolean> {
  selecting++;
  selected.value = null;
  return list.run(() => versions.load({}));
}

async function onRestore(id: string): Promise<void> {
  const at = route.path;
  const ok = await restoring.run(async () => notice.show(at, await props.source.restore(id)));
  if (ok) await reload();
}

watch(
  () => props.source.key,
  (key, old) => {
    if (key !== old) {
      bodies = new Map();
      versions.items.value = [];
      versions.total.value = 0;
    }
    void reload();
  },
  { immediate: true },
);
</script>

<template>
  <section class="space-y-3" data-test="history">
    <h2 class="text-lg font-semibold">{{ t("history.title") }}</h2>
    <p v-if="list.message.value" class="error">{{ list.message.value }}</p>
    <ul class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="(v, i) in versions.items.value" :key="v.id" class="flex flex-wrap items-baseline gap-x-3 py-2" :data-test="`version-${v.id}`">
        <button
          type="button"
          class="link"
          :class="{ 'font-semibold': selectedIndex === i }"
          :aria-pressed="selectedIndex === i"
          @click="select(v.id)"
        >
          {{ formatDate(v.created_at, locale) }}
        </button>
        <span class="text-slate-500">{{ v.author.label }}</span>
        <Badge v-if="v.current" tone="green">{{ t("history.current") }}</Badge>
      </li>
    </ul>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button
      v-if="versions.hasMore.value"
      type="button"
      class="btn"
      data-test="more-versions"
      :disabled="more.busy.value || list.busy.value"
      @click="more.run(versions.more)"
    >
      {{ t("common.loadMore") }}
    </button>
    <p v-if="open.message.value" class="error">{{ open.message.value }}</p>
    <p v-if="restoring.message.value" class="error" role="alert" data-test="restore-error">{{ restoring.message.value }}</p>

    <div v-if="selected" class="space-y-3 rounded border border-slate-200 p-4 dark:border-slate-800" data-test="version">
      <div class="flex flex-wrap items-center gap-2 text-sm">
        <span class="font-semibold">{{ t("history.version", { at: formatDate(selected.created_at, locale) }) }}</span>
        <span class="text-slate-500">{{ selected.author.label }}</span>
        <div class="ml-auto flex flex-wrap gap-2">
          <ConfirmButton
            v-if="context.can('editor') && !selectedCurrent"
            :message="t('history.confirmRestore')"
            :confirm-label="t('history.restore')"
            :danger="false"
            :disabled="restoring.busy.value"
            data-test="restore"
            @confirm="onRestore(selected.id)"
          >
            {{ t("history.restore") }}
          </ConfirmButton>
          <button type="button" class="btn" data-test="show-diff" :aria-pressed="mode === 'diff'" @click="mode = 'diff'">
            {{ t("history.diff") }}
          </button>
          <button type="button" class="btn" data-test="show-rendered" :aria-pressed="mode === 'rendered'" @click="mode = 'rendered'">
            {{ t("history.rendered") }}
          </button>
          <button type="button" class="btn" @click="close">{{ t("common.close") }}</button>
        </div>
      </div>
      <template v-if="mode === 'diff'">
        <p class="text-xs text-slate-500">{{ previous ? t("history.againstPrevious") : t("history.first") }}</p>
        <DiffView :before="previous ? source.text(previous) : ''" :after="source.text(selected)" />
      </template>
      <slot v-else name="rendered" :version="selected" />
    </div>
  </section>
</template>
