<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import Field from "@/components/form/Field.vue";
import { CONNECTOR_KINDS, KIND_PARAMS, TRANSFORMS, type ConnectorModel } from "@/content/connectors";

/**
 * The connector of the series form: its kind, the kind's params and the transform; `fieldError` places the server's
 * `connector.params.{name}` / `connector.{field}` reasons. "None" is offered only while no connector is stored:
 * removing one is the series page's confirmed action.
 */
const model = defineModel<ConnectorModel>({ required: true });
const props = defineProps<{ allowNone: boolean; fieldError: (name: string) => string }>();
const { t } = useI18n();

const params = computed(() => (model.value.kind ? KIND_PARAMS[model.value.kind] : []));
</script>

<template>
  <fieldset class="space-y-4 rounded border border-slate-200 p-4 dark:border-slate-800" data-test="connector-fields">
    <legend class="px-1 text-sm font-semibold">{{ t("connector.title") }}</legend>
    <p class="text-xs text-slate-500">{{ t("connector.formHint") }}</p>
    <Field v-slot="{ control }" :label="t('connector.kind')" :error="props.fieldError('connector.kind')" name="connector.kind">
      <select v-bind="control" v-model="model.kind" class="input max-w-sm" data-test="connector-kind">
        <option v-if="allowNone" value="">{{ t("connector.none") }}</option>
        <option v-for="k in CONNECTOR_KINDS" :key="k" :value="k">{{ t(`connector.kinds.${k}`) }}</option>
      </select>
    </Field>
    <template v-if="model.kind">
      <p v-if="!params.length" class="text-xs text-slate-500" data-test="no-params">{{ t("connector.noParams") }}</p>
      <Field
        v-for="p in params"
        :key="p.name"
        v-slot="{ control }"
        :label="t(`connector.params.${p.name}`)"
        :hint="t(`connector.paramHints.${p.name}`)"
        :error="props.fieldError(`connector.params.${p.name}`)"
        :name="`connector.params.${p.name}`"
      >
        <select v-if="p.options" v-bind="control" v-model="model.params[p.name]" class="input max-w-xs" :data-test="`param-${p.name}`">
          <option v-for="o in p.options" :key="o" :value="o">{{ o }}</option>
        </select>
        <input v-else v-bind="control" v-model="model.params[p.name]" class="input max-w-sm font-mono" :placeholder="p.placeholder" :data-test="`param-${p.name}`" />
      </Field>
      <Field v-slot="{ control }" :label="t('connector.transform')" :hint="t('connector.transformHint')" :error="props.fieldError('connector.transform')" name="connector.transform">
        <select v-bind="control" v-model="model.transform" class="input max-w-xs" data-test="connector-transform">
          <option v-for="x in TRANSFORMS" :key="x" :value="x">{{ t(`connector.transforms.${x}`) }}</option>
        </select>
      </Field>
    </template>
  </fieldset>
</template>
