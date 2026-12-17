<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { Role } from "@/api/types";

defineProps<{ roles: Role[]; disabled?: boolean }>();
const model = defineModel<Role>({ required: true });
const { t } = useI18n();
</script>

<template>
  <select v-model="model" :disabled="disabled" class="input">
    <option v-for="r in roles" :key="r" :value="r">{{ t(`roles.${r}`) }}</option>
  </select>
</template>
