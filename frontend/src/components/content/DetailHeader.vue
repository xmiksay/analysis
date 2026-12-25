<script setup lang="ts">
/** A record's heading: title, a meta line, a `share` slot (every member's share / export) and an `actions` slot (edit actions). */
defineProps<{ title: string }>();
</script>

<template>
  <header class="space-y-2 border-b border-slate-200 pb-4 dark:border-slate-800">
    <div class="flex flex-wrap items-start gap-3">
      <!--
        A real basis (16rem), not `flex-1`'s 0: with 0 the title always shared its line with the buttons and on a phone
        was squeezed to a letter's width, wrapping letter by letter. Now the buttons wrap below a title that does not
        leave them room; `break-words` breaks only a word longer than the line.
      -->
      <h1 class="min-w-0 grow basis-64 text-2xl font-bold break-words" data-test="heading">{{ title }}</h1>
      <div v-if="$slots.share" class="flex max-w-full flex-wrap gap-2"><slot name="share" /></div>
      <div v-if="$slots.actions" class="flex max-w-full flex-wrap gap-2" data-test="actions"><slot name="actions" /></div>
    </div>
    <div v-if="$slots.default" class="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-slate-500">
      <slot />
    </div>
  </header>
</template>
