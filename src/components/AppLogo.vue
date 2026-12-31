<script setup lang="ts">
import { useId } from 'vue';
const color = useId();
</script>

<template>
  <svg width="36" height="36" aria-hidden="true" viewBox="0 0 36 36">
    <defs><linearGradient :id="color" x1="0" y1="0" x2=".8" y2="1">
      <stop stop-color="#6698ff"/><stop offset="1" stop-color="#364feb"/>
    </linearGradient></defs>
    <rect width="36" height="36" rx="11" :fill="`url(#${color})`"/>
    <path d="M11 11.6 17.9 18.5 25 11.6" fill="none" stroke="#a6c7ff" stroke-width="3.6" stroke-linejoin="round" stroke-linecap="round"/>
    <path d="M11 18.5 17.9 25.4 25 18.5" fill="none" stroke="white" stroke-width="3.6" stroke-linejoin="round" stroke-linecap="round"/>
  </svg>
</template>
