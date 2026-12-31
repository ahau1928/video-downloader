<script setup lang="ts">
import { ShieldCheck } from '@lucide/vue';
import { settings, snapshot, saveSettings, showError } from '../store';

const fields = [
  { key:'bili_batch_size', label:'每下载', unit:'项', max:1000 },
  { key:'bili_rest_minutes', label:'休息', unit:'分钟', max:1440 },
  { key:'bili_concurrency', label:'同时最多下载', unit:'项', max:4 },
] as const;

async function change(event: Event, field: typeof fields[number]) {
  // Do not let a temporary empty value leak into other settings or new tasks.
  const input = event.target as HTMLInputElement;
  const previous = settings[field.key];
  if (!input.validity.valid || !Number.isInteger(input.valueAsNumber)) {
    input.value = String(previous);
    showError('请输入 1 到 ' + field.max + ' 之间的整数。');
    return;
  }
  settings[field.key] = input.valueAsNumber;
  try { await saveSettings(); }
  catch (e) {
    settings[field.key] = previous;
    showError(e);
  }
}
</script>

<template>
  <div class="setting bili-settings" role="group" aria-label="B 站下载保护">
    <div class="inline spread">
      <strong><ShieldCheck :size="17"/>B 站下载保护</strong>
      <span>今日已下载 {{ snapshot.bili_guard.today }} 项
        <template v-if="snapshot.bili_guard.blocked"> · HTTP 412 已暂停</template>
        <template v-else-if="snapshot.bili_guard.rest_until"> · 休息中</template>
        <template v-else> · 本批 {{ snapshot.bili_guard.completed }} / {{ settings.bili_batch_size }}</template>
      </span>
    </div>
    <div class="inline guard-fields">
      <label v-for="f in fields" :key="f.key">{{ f.label }}
        <input type="number" min="1" :max="f.max" required :value="settings[f.key]"
          :aria-label="'B 站' + f.label + '（' + f.unit + '）'" @change="change($event,f)"
          @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"/>
        {{ f.unit }}
      </label>
    </div>
    <p>只统计新下载的视频和音频，同时下载数量受全局上限约束。休息结束后自动继续。遇到 HTTP 412 时，所有 B 站任务会暂停，需在下载页手动恢复。</p>
  </div>
</template>

<style scoped>
.bili-settings { display:block; }
.bili-settings strong, .guard-fields label { display:inline-flex; align-items:center; gap:8px; }
.bili-settings strong svg { color:var(--accent); }
.bili-settings span { font-size:12px; color:var(--muted); }
.guard-fields { margin:13px 0 8px; gap:12px; font-size:13px; }
.guard-fields label:last-child { margin-left:auto; }
.guard-fields input[type=number] { width:82px; padding:7px 8px 7px 11px; }
@media(max-width:1050px) { .guard-fields label:last-child { margin-left:0; } }
</style>
