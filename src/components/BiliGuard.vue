<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { Clock3, ShieldAlert, SlidersHorizontal } from '@lucide/vue';
import { vDialog } from '../dialog';
import { command, openSettings, showError, snapshot } from '../store';

const state = computed(() => snapshot.bili_guard);
const confirming = ref(false);
const busy = ref(false);
const now = ref(Date.now());
const remaining = computed(() => {
  const seconds = Math.max(0, Math.ceil(state.value.rest_until - now.value / 1000));
  const hh = Math.floor(seconds / 3600);
  const parts = [Math.floor(seconds / 60) % 60, seconds % 60];
  if (hh) parts.unshift(hh);
  return parts.map(value => String(value).padStart(2, '0')).join(':');
});
let timer: ReturnType<typeof setInterval> | undefined;
watch(() => state.value.blocked, blocked => {
  clearInterval(timer);
  if (!blocked) {
    confirming.value = false;
    now.value = Date.now();
    timer = setInterval(() => { now.value = Date.now(); }, 1000);
  }
}, {immediate:true});
onBeforeUnmount(() => clearInterval(timer));

async function resume() {
  if (busy.value || !state.value.blocked) return;
  busy.value = true;
  try {
    await command('resume_bili');
    confirming.value = false;
  } catch (e) { showError(e); }
  finally { busy.value = false; }
}
</script>

<template>
  <div class="bili-hold" :class="{blocked:state.blocked}">
    <component :is="state.blocked ? ShieldAlert : Clock3" :size="20"/>
    <div class="hold-details">
      <strong v-if="state.blocked" role="alert">B 站已暂停 · 网站拒绝请求（HTTP 412）</strong>
      <strong v-else>B 站休息中 · 剩余 <span role="timer">{{ remaining }}</span></strong>
      <p v-if="state.blocked">不会自动重试。请确认浏览器已能正常播放后再恢复，其他网站不受影响。</p>
      <p v-else>今日已下载 {{ state.today }} 项。{{ snapshot.paused ? '队列已暂停，休息结束后仍需继续队列。' : '休息结束后自动继续，其他网站不受影响。' }}<template v-if="state.today >= 100">今日下载较多，建议暂停一段时间。</template></p>
    </div>
    <div class="inline">
      <button class="link-button" @click="openSettings('general')"><SlidersHorizontal :size="14"/>调整设置</button>
      <button v-if="state.blocked" class="button" :disabled="busy" @click="confirming=true">手动恢复 B 站</button>
    </div>
  </div>
  <div v-if="confirming" v-dialog class="modal-backdrop" @click.self="confirming=false" @keydown.esc="confirming=false">
    <section class="modal" role="dialog" aria-modal="true" aria-label="恢复 B 站任务">
      <h2>浏览器里能正常播放 B 站视频了吗？</h2>
      <p class="muted">请先确认网站已恢复访问。若再次收到 HTTP 412，B 站任务会再次暂停。</p>
      <p class="fine">{{ snapshot.paused ? '全局队列仍会保持暂停。' : state.rest_until ? '排队中的 B 站任务将在休息结束后继续。' : '排队中的 B 站任务将继续。' }}等待开始和待恢复的任务仍需手动启动。</p>
      <footer class="modal-actions">
        <button class="button" :disabled="busy" @click="confirming=false">保持暂停</button>
        <button class="button primary" :disabled="busy" @click="resume">已确认，恢复 B 站</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.bili-hold {
  display:flex; align-items:center; flex-wrap:wrap; gap:12px;
  padding:14px 16px; margin:16px 20px 0; border-radius:11px;
  border:1px solid #dce6ff; background:#f2f6ff; color:#254586; font-size:13px;
}
.bili-hold.blocked { background:#fff6ea; color:#884d0a; border-color:#f8dfbe; }
.bili-hold .hold-details { flex:1 1 255px; min-width:0; }
.hold-details p { margin-top:4px; line-height:1.65; }
.bili-hold .inline { margin-left:auto; gap:16px; }
.bili-hold .link-button { font-size:12px; }
</style>
