<script setup lang="ts">
import { vDialog } from '../dialog';
import { ref, computed, watch, nextTick, onMounted, onBeforeUnmount } from 'vue';
import {
  ArrowDownToLine, FolderOpen, ExternalLink, ShieldCheck, Clock3, Link2, X, LoaderCircle, ChevronDown, ClipboardPaste, RefreshCw,
  SlidersHorizontal, ListPlus, Video, CheckCircle2, FileUp, FileVideo, MonitorPlay, TriangleAlert,
} from '@lucide/vue';
import { audioFor, orderedVideos, canMp4, hasAudio, codecLabel, sizeLabel, groupFormats, audioLabel, audioIdentity, languageLabel } from '../formats';
import { settings, command, showError, addTasks, desktop, ready, chooseDirectory, saveSettings, activePage, openSettings, youtube, snapshot, heldByYouTube, youtubeGrantChanged } from '../store';
import { useVerification } from '../useVerification';
import { usePreview } from '../usePreview';
import { isBiliLink, isBiliSeason, linkKey, parseLinks } from '../links';
import { biliHeld } from '../store';
import BiliGuard from './BiliGuard.vue';
import BiliSeason from './BiliSeason.vue';

const batch = ref(false);
const links = ref('');
const adding = ref(false);
const advanced = ref(false);
const input = ref<HTMLInputElement>();
const batchInput = ref<HTMLTextAreaElement>();
const seasonPanel = ref<InstanceType<typeof BiliSeason>>();
const video = ref('');
const audio = ref('');
const audioLanguage = ref('');
const quality = ref(settings.quality_height);
const mode = ref(settings.output_mode);
const changedStream = ref(false);
const { url, valid, season, held, biliOnHold, metadata, probing, detailsLoading, cached, probeError, analyze, pasteUrl, stop, previewId } =
  usePreview(details => {
    if (!details) { changedStream.value = false; selectAuto(); }
    else if (!changedStream.value) selectAuto();
  });

const waiting = computed(() => snapshot.tasks.filter(heldByYouTube));
const isRateLimit = computed(() => youtube.value.reason === 'rate');
const holding = computed(() => held.value || waiting.value.length > 0);
const { opening, pendingSync, cancelSync, waitingForSlot, retryBusy, openYouTube, resumeYouTube, cooldown } =
  useVerification(url, previewId, held, waiting, analyze, downloadVerified);
const afterSync = computed(() => {
  if (pendingSync.value?.taskId) return '继续原下载';
  return settings.download_after_verification && !snapshot.paused ? '按当前设置解析并下载' : '继续解析';
});

watch(() => settings.quality_height, v => quality.value = v);
watch(() => settings.output_mode, v => mode.value = v);
watch(quality, selectAuto);
watch(mode, (v, old) => {
  if (v === 'audio' || old === 'audio') selectAuto();
});
const parsed = computed(() => parseLinks(links.value));
const batchSeason = computed(() => parsed.value.valid.find(isBiliSeason));
const batchHeld = computed(() => biliHeld.value && parsed.value.valid.some(isBiliLink));
function readBatchSeason() {
  const source = batchSeason.value;
  if (!source || parsed.value.valid.length !== 1 || adding.value || biliHeld.value) return;
  closeBatch();
  links.value = '';
  pasteUrl(source);
}
function submitInput() {
  if (adding.value || held.value || biliOnHold.value) return;
  if (season.value) {
    if (!seasonPanel.value?.loading) seasonPanel.value?.primary();
  } else if (metadata.value) void add(true);
  else void analyze();
}
const videoMode = computed(() => !['audio','subtitles'].includes(mode.value));
const videos = computed(() => orderedVideos(metadata.value?.formats || []));
const audios = computed(() => (metadata.value?.formats || []).filter(f => hasAudio(f) && (!f.vcodec || f.vcodec === 'none')).sort((a,b) => (b.abr || 0) - (a.abr || 0)));
const audioLanguages = computed(() => [...new Set(audios.value.map(f => f.language || 'unknown'))]);
const videoGroups = computed(() => groupFormats(videos.value,'video'));
const matchingAudio = computed(() => audios.value.filter(f => !audioLanguage.value || (f.language || 'unknown') === audioLanguage.value));
const audioGroups = computed(() => groupFormats(matchingAudio.value, 'audio'));
const autoVideo = computed(() => videos.value.find(f => quality.value === null || (f.height || 0) <= quality.value));
const selected = computed(() => videos.value.find(f => f.format_id === video.value) || autoVideo.value);
const combined = computed(() => hasAudio(selected.value) && (mode.value !== 'audio' || audios.value.length === 0));
const selectedAudio = computed(() => combined.value ? selected.value :
  audios.value.find(f => f.format_id === audio.value) || audioFor(matchingAudio.value, mode.value === 'audio' ? undefined : selected.value));
const formatsLabel = computed(() => {
  if (!metadata.value) return '';
  if (mode.value === 'subtitles') return '仅字幕 · UTF-8 SRT';
  if (mode.value === 'audio') return '提取音频 · MP3';
  const v = selected.value;
  if (!v) return '下载时由源站确定可用清晰度';
  const a = selectedAudio.value;
  const container = canMp4(v, a) ? 'MP4' : 'MKV';
  return [
    v.height && `${v.height}p`,
    v.fps && `${v.fps} fps`,
    codecLabel(v.vcodec) + (a ? ' + ' + (a.acodec ? codecLabel(a.acodec) : '音频') : '（无音轨）'),
    a && audioIdentity(a),
    mode.value === 'compatible' ? '输出 H.264 MP4' : container,
  ].filter(Boolean).join(' · ');
});

function selectAuto() {
  video.value = autoVideo.value?.format_id || '';
  selectAudio();
}
function selectAudio() {
  const v = mode.value === 'audio' && audios.value.length ? undefined : selected.value;
  const f = audioFor(metadata.value?.formats || [], v);
  audio.value = f?.format_id || '';
  audioLanguage.value = f?.language || 'unknown';
}
function changeAudioLanguage() {
  changedStream.value = true;
  audio.value = audioFor(matchingAudio.value, mode.value === 'audio' ? undefined : selected.value)?.format_id || '';
}

async function showBatch(text?: string) {
  if (text !== undefined) links.value = text;
  batch.value = true;
  await nextTick();
  batchInput.value?.focus();
}
function closeBatch() {
  batch.value = false;
  input.value?.focus();
}
function insert(text: string) {
  const result = parseLinks(text);
  if (result.valid.length > 1 || result.duplicates || (!result.valid.length && text.trim().includes('\n'))) {
    void showBatch(text.trim());
  } else {
    pasteUrl(result.valid[0] ?? text.trim());
    input.value?.focus();
  }
}
async function paste() {
  try {
    const text = desktop ? await command<string>('read_clipboard_text') : await navigator.clipboard.readText();
    if (!text.trim()) throw Error('剪贴板中没有链接');
    insert(text);
  } catch (e) {
    input.value?.focus();
    showError(desktop ? e : '请在输入框中按 Ctrl + V 粘贴链接');
  }
}
function pasted(e: ClipboardEvent) {
  if (activePage.value !== 'download' || adding.value || document.querySelector('.download-page [role="dialog"]')) return;
  const target = e.target;
  if (target instanceof HTMLElement && target !== input.value && target.closest('input,textarea,[contenteditable]')) return;
  const text = e.clipboardData?.getData('text') || '';
  if (!text || (!text.includes('\n') && target === input.value && !/https?\\?:\/\//i.test(text))) return;
  e.preventDefault();
  insert(text);
}
function clearUrl() {
  url.value = '';
  input.value?.focus();
}
function shortcut(e: KeyboardEvent) {
  if (activePage.value !== 'download' || e.isComposing || document.querySelector('[role="dialog"]')) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'l') {
    e.preventDefault();
    input.value?.select();
  } else if (e.key === 'Escape' && probing.value) {
    stop();
  } else if (e.key === 'Escape' && seasonPanel.value?.loading) {
    seasonPanel.value.stop();
  } else if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && metadata.value) {
    e.preventDefault();
    void add(true);
  }
}
onMounted(() => {
  window.addEventListener('paste', pasted);
  window.addEventListener('keydown', shortcut);
});
onBeforeUnmount(() => {
  window.removeEventListener('paste', pasted);
  window.removeEventListener('keydown', shortcut);
});
async function downloadVerified() {
  if (!metadata.value || adding.value || batch.value) return;
  const key = linkKey(url.value.trim());
  if (snapshot.tasks.some(t => t.kind === 'download' &&
      ['queued','running','pausing','paused','waiting','awaiting_name','interrupted'].includes(t.status) &&
      linkKey(t.source) === key)) return;
  await add(true);
}
async function add(start: boolean, multi = false) {
  if (multi ? batchSeason.value : season.value) return;
  if (adding.value || !ready.value || (!multi && (!valid.value || (start && (held.value || biliOnHold.value))))) return;
  const sources = multi ? parsed.value.valid : [url.value.trim()];
  if (!sources.length) return;
  adding.value = true;
  try {
    const preview = multi ? null : metadata.value;
    const count = await addTasks(sources, 'download', start, preview,
      preview && videoMode.value ? video.value || null : null,
      preview && mode.value !== 'subtitles' ? selectedAudio.value?.format_id || null : null,
      { quality_height: quality.value, output_mode: mode.value });
    if (count) {
      if (multi) { closeBatch(); links.value = ''; }
      else clearUrl();
    }
  } catch (e) { showError(e); }
  finally { adding.value = false; }
}
async function importTxt() {
  try {
    const value = await command<string | null>('import_links');
    if (value !== null) links.value = value;
  } catch (e) { showError(e); }
}
</script>

<template>
  <section class="composer link-composer" aria-label="添加下载任务">
    <div class="link-banner">
      <h2>新建下载</h2>
      <div class="entry">
        <div class="link-input">
          <Link2 :size="20"/>
          <input ref="input" v-model="url" aria-label="视频链接" type="text" autocomplete="off" spellcheck="false"
            placeholder="粘贴视频链接，自动解析" :disabled="adding"
            @keydown.enter.exact.prevent="submitInput" />
          <kbd v-if="!url">Ctrl + V</kbd>
          <button v-else class="icon-button" aria-label="清空链接" :disabled="adding" @click="clearUrl"><X :size="16"/></button>
          <button v-if="!url.trim()" class="button primary" :disabled="adding" @click="paste">
            <ClipboardPaste :size="17"/>粘贴链接
          </button>
          <button v-else-if="biliOnHold" class="button primary" disabled>
            <Clock3 :size="16"/>{{ snapshot.bili_guard.blocked ? 'B 站已暂停' : 'B 站休息中' }}
          </button>
          <button v-else-if="season" class="button primary" :disabled="!ready || !seasonPanel" @click="seasonPanel?.primary()">
            <LoaderCircle v-if="seasonPanel?.loading || seasonPanel?.adding" class="spin" :size="16"/>
            <ArrowDownToLine v-else :size="17"/>{{ seasonPanel?.label || '读取合集' }}
          </button>
          <button v-else-if="probing" class="button primary cancel-probe" @click="stop" title="取消解析 (Esc)">
            <LoaderCircle class="spin" :size="16"/>取消解析
          </button>
          <button v-else-if="held && (opening || pendingSync)" class="button primary" disabled>
            <ShieldCheck :size="16"/>{{ waitingForSlot ? '等待下载' : '等待验证' }}
          </button>
          <button v-else-if="held" class="button primary" :disabled="retryBusy || youtube.retrying" @click="resumeYouTube">
            <RefreshCw :size="16"/>{{ youtube.retrying ? '重试中' : isRateLimit ? '重试一次' : '验证后重试' }}
          </button>
          <button v-else-if="!metadata" class="button primary" :disabled="!ready || !valid" @click="analyze(true)">
            <RefreshCw :size="16"/>{{ probeError ? '重新解析' : '解析链接' }}
          </button>
          <button v-else class="button primary" :disabled="adding" @click="add(true)" title="开始下载 (Ctrl + Enter)">
            <LoaderCircle v-if="adding" :size="16" class="spin"/><ArrowDownToLine v-else :size="17"/>开始下载
          </button>
        </div>
        <button class="button batch-button" :disabled="adding" @click="showBatch()"><ListPlus :size="19"/>批量添加</button>
      </div>
      <p v-if="url.trim() && !valid" role="alert" class="link-hint"><TriangleAlert :size="15"/>请输入完整的 http 或 https 视频链接</p>
      <p v-else-if="biliOnHold" class="link-hint">B 站暂缓解析，可继续添加其他网站的链接</p>
      <p v-else-if="season" class="link-hint">已识别 B 站合集，可下载全部或跨页选择视频</p>
      <p v-else class="link-hint">支持 YouTube、哔哩哔哩（含合集）、Vimeo 等网站</p>
    </div>

    <BiliGuard v-if="biliHeld"/>
    <div v-if="holding" class="youtube-hold" role="status" aria-live="polite">
      <component :is="isRateLimit ? Clock3 : ShieldCheck" :size="19"/>
      <div class="hold-copy">
        <strong>{{ isRateLimit ? 'YouTube 请求过于频繁' : 'YouTube 需要验证' }}</strong>
        <span v-if="waiting.length"> · {{ waiting.length }} 项等待中</span>
        <p v-if="youtube.retrying">正在重试一项，成功后会继续其他 YouTube 任务。</p>
        <p v-else-if="isRateLimit">已暂停新的 YouTube 请求。请稍后手动重试，无需反复登录。</p>
        <p v-else-if="waitingForSlot">授权已更新，正在等待空闲下载位置。</p>
        <p v-else-if="opening">正在默认浏览器打开对应的视频…</p>
        <p v-else-if="pendingSync">请在 10 分钟内完成验证，保持视频在前台播放。助手 0.4.1 同步后将{{ afterSync }}。</p>
        <p v-else-if="cooldown">刚刚打开过验证页。为避免重复弹窗，本次请手动打开。</p>
        <p v-else-if="youtubeGrantChanged">检测到本机授权变更。完成浏览器验证后，点击重试。</p>
        <p v-else>请在浏览器助手 0.4.1 中开启“验证后自动同步 YouTube 授权”。也可手动更新登录信息。</p>
        <div class="inline" v-if="!youtube.retrying">
          <button v-if="pendingSync" class="link-button" @click="cancelSync">取消本次同步</button>
          <button v-else-if="!isRateLimit" class="link-button" :disabled="opening || (!held && snapshot.paused)" @click="openYouTube">在浏览器验证并同步 <ExternalLink :size="13"/></button>
          <button v-if="pendingSync && !waitingForSlot" class="link-button" :disabled="retryBusy" @click="resumeYouTube">手动重试</button>
          <button v-if="!isRateLimit" class="link-button" @click="openSettings('network')">网络与账号</button>
          <button v-if="held" class="link-button" :disabled="adding" @click="add(false)">仅加入队列</button>
        </div>
      </div>
      <button v-if="!held && waiting.length && !pendingSync" class="button" :disabled="opening || retryBusy || youtube.retrying || snapshot.paused" @click="resumeYouTube">
        {{ snapshot.paused ? '队列已暂停' : youtube.retrying ? '重试中' : isRateLimit ? '重试一项' : '验证后重试' }}
      </button>
    </div>
    <BiliSeason v-if="season" ref="seasonPanel" :key="url.trim()" :url="url.trim()" :quality="quality" :mode="mode"
      @busy="adding=$event" @done="clearUrl" />
    <div v-if="(metadata && !held) || probing" class="probe-preview" aria-live="polite">
      <div class="thumbnail large">
        <img v-if="metadata?.thumbnail?.startsWith('data:')" :src="metadata.thumbnail" alt="视频封面">
        <LoaderCircle v-else-if="probing || detailsLoading" class="spin" :size="22"/>
        <FileVideo v-else :size="26"/>
        <span v-if="metadata?.duration_string">{{ metadata.duration_string }}</span>
      </div>
      <div v-if="metadata" class="probe-copy">
        <strong :title="metadata.title">{{ metadata.title }}</strong>
        <p>{{ formatsLabel }}</p>
        <div class="inline">
          <span class="success-text"><CheckCircle2 :size="13"/>{{ cached ? '已复用最近解析' : '解析完成' }}</span>
          <span class="fine">{{ metadata.extractor }}{{ metadata.anonymous ? ' · 匿名访问' : '' }}</span>
          <button class="link-button" :disabled="adding" @click="analyze(true)"
            :title="metadata.quick ? '补充 HLS 等格式，可能需要多等几秒' : '刷新视频信息'">
            {{ metadata.quick ? '完整解析' : '重新解析' }}
          </button>
        </div>
      </div>
      <div v-else class="probe-copy">
        <strong>正在解析视频…</strong>
        <p>正在获取清晰度、编码和音轨</p>
      </div>
      <button class="button" v-if="metadata" @click="add(false)" :disabled="adding"><ListPlus :size="16"/>仅加入队列</button>
    </div>
    <div v-if="probeError" class="alert error preview-error" role="alert">
      <TriangleAlert :size="18"/><span class="break grow">{{ probeError }}</span>
      <button v-if="!held" class="button" :disabled="adding" @click="add(false)">仅加入队列</button>
      <button v-if="!held" class="button" @click="openSettings('network')">网络与账号</button>
    </div>
    <div class="download-options">
      <label class="option-select" v-if="videoMode">
        <MonitorPlay :size="17"/>
        <select v-model="quality" aria-label="清晰度">
          <option :value="null">最高可用</option>
          <option v-for="n in [2160, 1440, 1080, 720, 480]" :key="n" :value="n">不超过 {{ n }}p</option>
        </select>
        <ChevronDown :size="14"/>
      </label>
      <label class="option-select">
        <Video :size="18"/>
        <select v-model="mode" aria-label="输出方式">
          <option value="original">保留原始画质</option>
          <option value="compatible">转码为 H.264 MP4</option>
          <option value="audio">仅音频 · MP3</option>
          <option value="subtitles">仅字幕 · SRT</option>
        </select>
        <ChevronDown :size="14"/>
      </label>
      <button class="button quiet advanced-toggle" @click="advanced = !advanced" :aria-expanded="advanced">
        <SlidersHorizontal :size="16"/>高级设置<ChevronDown :size="14"/>
      </button>
      <button class="button quiet path" :disabled="!ready" @click="chooseDirectory().catch(showError)" :title="settings.output_dir || '选择保存目录'">
        <FolderOpen :size="17"/><span>{{ settings.output_dir || '选择保存目录' }}</span>
      </button>
    </div>
    <div class="advanced-panel" v-if="advanced && mode !== 'subtitles'">
      <div v-if="audioLanguages.length > 1 && !combined" class="audio-language">
        <label>音轨语言
          <select v-model="audioLanguage" @change="changeAudioLanguage">
            <option v-for="lang in audioLanguages" :key="lang" :value="lang">
              {{ lang === 'unknown' ? '语言未标注' : languageLabel(lang) }}{{ audios.some(f => f.language === lang && (f.language_preference || 0) >= 10) ? ' · 原声' : '' }}
            </option>
          </select>
        </label>
        <span class="muted">优先选择原声，可切换其他语言</span>
      </div>
      <div class="fields">
        <label v-if="videoMode">视频流
          <select v-model="video" :disabled="!videos.length" @change="changedStream = true; selectAudio()">
            <option value="">自动选择</option>
            <optgroup v-for="group in videoGroups" :key="group.codec" :label="group.codec">
              <option v-for="f in group.formats" :key="f.format_id" :value="f.format_id">
                {{ f.height || '未知' }}p · {{ codecLabel(f.vcodec) }} · {{ f.fps || '未知' }} fps · {{ sizeLabel(f) }}{{ hasAudio(f) ? '（含音轨）' : '' }}
              </option>
            </optgroup>
          </select>
        </label>
        <label>音频流
          <select :value="combined ? '' : audio" :disabled="combined || !audios.length"
            @change="audio = ($event.target as HTMLSelectElement).value; changedStream = true">
            <option value="">{{ combined ? '使用视频内置音轨' : '自动选择' }}</option>
            <optgroup v-for="group in audioGroups" :key="group.codec" :label="group.codec">
              <option v-for="f in group.formats" :key="f.format_id" :value="f.format_id">{{ audioLabel(f) }}</option>
            </optgroup>
          </select>
        </label>
      </div>
      <div class="filename-options">
        <label class="filename-option"><input type="checkbox" v-model="settings.filename_suffix" @change="saveSettings().catch(showError)">文件名添加后缀</label>
        <label class="filename-option"><input type="checkbox" v-model="settings.filename_codecs" :disabled="!settings.filename_suffix" @change="saveSettings().catch(showError)">同时添加编码</label>
        <span class="filename-example">示例　{{ settings.filename_codecs && settings.filename_suffix ? '2160p_AV1_AAC' : '2160p' }}</span>
      </div>
    </div>
    <div class="subtitle-options" v-if="advanced || mode === 'subtitles'">
      <label v-if="mode !== 'subtitles'" class="filename-option">
        <input type="checkbox" v-model="settings.subtitles.enabled" @change="saveSettings().catch(showError)">同时下载字幕 · SRT
      </label>
      <template v-if="settings.subtitles.enabled || mode === 'subtitles'">
        <div class="fields">
          <label>字幕语言
            <select aria-label="字幕语言" v-model="settings.subtitles.language" @change="saveSettings().catch(showError)">
              <option value="en">英文</option><option value="zh">中文（优先简体）</option><option value="bilingual">中英双语</option>
            </select>
          </label>
          <label>字幕来源
            <select aria-label="字幕来源" v-model="settings.subtitles.source" @change="saveSettings().catch(showError)">
              <option value="prefer">优先原生，缺失时自动字幕</option><option value="manual">仅原生字幕</option><option value="auto">仅自动生成 / 翻译字幕</option>
            </select>
          </label>
        </div>
        <p class="fine">双语模式分别保存中文、英文和中英双语 SRT。自动翻译取决于网站是否提供。</p>
      </template>
    </div>
  </section>
  <div v-dialog class="modal-backdrop" v-if="batch" @click.self="closeBatch" @keydown.esc="closeBatch">
    <section class="modal" role="dialog" aria-modal="true" aria-label="批量添加链接">
      <header><h2>批量添加链接</h2><button class="icon-button" aria-label="关闭" @click="closeBatch"><X :size="20"/></button></header>
      <p class="muted">可混合粘贴多个网站的链接，自动忽略重复和无效内容。每批最多 1000 条。</p>
      <textarea id="batch-links" ref="batchInput" v-model="links" aria-label="批量视频链接" placeholder="https://www.youtube.com/watch?v=…&#10;https://www.bilibili.com/video/…" />
      <div class="inline spread">
        <button class="button" @click="importTxt"><FileUp :size="16"/>导入 TXT</button>
        <span class="fine" :class="{ 'error-text': parsed.valid.length > 1000 }">有效 {{ parsed.valid.length }} · 重复 {{ parsed.duplicates }} · 无效 {{ parsed.invalid.length }}</span>
      </div>
      <details v-if="parsed.invalid.length"><summary>查看无效内容</summary><pre>{{ parsed.invalid.join('\n') }}</pre></details>
      <div class="output-plan">
        {{ videoMode ? (quality ? '不超过 ' + quality + 'p' : '最高可用') + ' · ' : '' }}
        {{ mode === 'subtitles' ? '仅字幕 SRT' : mode === 'original' ? '保留原始画质' : mode === 'audio' ? '仅音频 MP3' : 'H.264 MP4' }}
        <p class="break" v-if="settings.output_dir">{{ settings.output_dir }}</p>
      </div>
      <p v-if="batchHeld" class="fine">{{ batchSeason ? 'B 站目录读取已暂停，请恢复后再添加。' : 'B 站任务会在队列中等待恢复，其他网站不受影响。' }}</p>
      <template v-if="batchSeason">
        <p v-if="parsed.valid.length > 1" class="fine error-text">请单独粘贴一个 B 站合集链接，以便选择视频或下载全部。</p>
        <footer v-else class="modal-actions">
          <button class="button primary" :disabled="!ready || adding || batchHeld" @click="readBatchSeason">读取合集</button>
        </footer>
      </template>
      <footer v-else class="modal-actions">
        <button class="button" :disabled="!ready || adding || !parsed.valid.length || parsed.valid.length > 1000" @click="add(false,true)">仅加入队列</button>
        <button class="button primary" :disabled="!ready || adding || !parsed.valid.length || parsed.valid.length > 1000" @click="add(true,true)">添加并开始</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.youtube-hold {
  margin: 16px 20px 0;
  display: flex;
  align-items: flex-start;
  gap: 10px;
  background: #f2f6ff;
  border: 1px solid #dce6ff;
  border-radius: 11px;
  padding: 14px;
  color: #254586;
  font-size: 13px;
}
.youtube-hold > svg { flex-shrink: 0; color: #355ccc; }
.hold-copy { flex: 1; min-width: 0; }
.hold-copy p { margin: 4px 0 0; color: #435271; line-height: 1.65; }
.hold-copy .inline { margin-top: 7px; gap: 16px; flex-wrap: wrap; }
.hold-copy .link-button { display: inline-flex; align-items: center; gap: 4px; }
.youtube-hold > button { align-self: center; }
</style>
