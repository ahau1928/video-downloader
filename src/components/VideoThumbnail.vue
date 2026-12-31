<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { FileVideo } from '@lucide/vue';
import { biliImageUrl, requestCover } from '../biliCovers';
import { biliHeld, proxySettings } from '../store';

const props = defineProps<{ source?: string | null }>();
const frame = ref<HTMLElement>();
const visible = ref(false);
const image = ref('');
const remote = computed(() => biliImageUrl(props.source || ''));
let observer: IntersectionObserver | undefined;

onMounted(() => {
  observer = new IntersectionObserver(([entry]) => {
    visible.value = entry.isIntersecting;
  }, {rootMargin:'80px 0px'});
  observer.observe(frame.value!);
});
onBeforeUnmount(() => observer?.disconnect());

watch(() => props.source, () => { image.value = remote.value ? '' : props.source || ''; }, {immediate:true});
watch([remote,visible,proxySettings,biliHeld], ([url,near], _, onCleanup) => {
  if (!near || !url || image.value) return;
  const cancel = requestCover(url, data => { image.value = data; });
  if (cancel) onCleanup(cancel);
});
</script>

<template>
  <span ref="frame" class="thumbnail" aria-hidden="true">
    <FileVideo :size="22"/>
    <img v-if="image" :key="image" :src="image" alt="" loading="lazy" decoding="async" @error="image=''">
  </span>
</template>
