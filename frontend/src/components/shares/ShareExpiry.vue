<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ShareSummary } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import { isExpired } from "@/content/shares";
import { formatDate } from "@/format";

/** A share's expiry: the time, "never", or an "expired" badge (listed until the cleanup deletes it). */
const props = defineProps<{ share: Pick<ShareSummary, "expires_at"> }>();
const { t, locale } = useI18n();
const expired = computed(() => isExpired(props.share));
</script>

<template>
  <Badge v-if="expired" tone="red" data-test="expired">{{ t("shares.expired") }}</Badge>
  <span v-else-if="share.expires_at" data-test="expires">{{ formatDate(share.expires_at, locale) }}</span>
  <span v-else data-test="never">{{ t("shares.never") }}</span>
</template>
