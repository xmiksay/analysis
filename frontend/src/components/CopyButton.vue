<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";

const props = defineProps<{ text: string }>();
const { t } = useI18n();
const copied = ref(false);

async function copy() {
  try {
    await navigator.clipboard.writeText(props.text);
    copied.value = true;
  } catch {
    // No clipboard access (insecure context, denied): the text stays selectable on the page.
  }
}
</script>

<template>
  <button type="button" class="btn" @click="copy">{{ copied ? t("common.copied") : t("common.copy") }}</button>
</template>
