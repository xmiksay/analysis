<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { baseOrigin } from "@/host";
import { goTo } from "@/navigate";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";
import McpSettings from "./McpSettings.vue";

const { t } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const rename = useAction();
const remove = useAction();

const name = ref(context.space?.name ?? "");
const renamed = ref(false);
const confirmSlug = ref("");

async function submitRename() {
  renamed.value = await rename.run(() => store.rename(name.value));
}

async function submitDelete() {
  // The space host is gone with the space: land on the base host's landing page.
  if (await remove.run(() => store.deleteSpace(confirmSlug.value))) goTo(baseOrigin(window.location));
}
</script>

<template>
  <div class="space-y-8">
    <form class="space-y-2" data-test="rename-form" @submit.prevent="submitRename">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("settings.name") }}
        <input v-model="name" required class="input max-w-sm" @input="renamed = false" />
      </label>
      <button type="submit" class="btn-primary" :disabled="rename.busy.value">{{ t("common.save") }}</button>
      <p v-if="rename.message.value" class="error">{{ rename.message.value }}</p>
      <p v-else-if="renamed" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</p>
    </form>

    <McpSettings />

    <form
      v-if="context.role === 'owner'"
      class="space-y-2 rounded border border-red-300 p-4 dark:border-red-900"
      data-test="delete-form"
      @submit.prevent="submitDelete"
    >
      <h2 class="text-xl font-semibold text-red-700 dark:text-red-400">{{ t("settings.deleteTitle") }}</h2>
      <p class="text-sm">{{ t("settings.deleteWarning", { slug: context.space?.slug }) }}</p>
      <input v-model="confirmSlug" data-test="confirm-slug" class="input max-w-sm" autocomplete="off" />
      <div>
        <button
          type="submit"
          class="btn-danger"
          data-test="delete"
          :disabled="remove.busy.value || confirmSlug !== context.space?.slug"
        >
          {{ t("settings.delete") }}
        </button>
      </div>
      <p v-if="remove.message.value" class="error">{{ remove.message.value }}</p>
    </form>
  </div>
</template>
