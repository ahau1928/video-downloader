import type { ToolStatus } from './types';

export interface ToolReport {
  name: string;
  version: string;
  available: boolean;
  updated: boolean;
  comparable: boolean;
}

export function toolVersion(display?: string | null) {
  return display?.replace(/^(?:ffmpeg version|ffprobe version|deno)\s+/i, '').split(/\s/)[0]
    .replace(/-(?:essentials|full)_build.*$/i, '');
}

// Only reconcile the displayed versions. Installation and downgrade policy
// remain with the native updater. Deno tags include "v", FFmpeg may omit ".0".
function compare(running: string, release: string) {
  const parts = (value: string) => /^v?\d+(?:\.\d+){1,3}$/.test(value)
    ? value.replace(/^v/, '').split('.').map(Number) : null;
  const a = parts(running), b = parts(release);
  if (!a || !b) return undefined;
  for (let i = 0; i < 4; ++i) {
    const difference = (a[i] ?? 0) - (b[i] ?? 0);
    if (difference) return difference;
  }
  return 0;
}

export function toolState(env?: ToolStatus, report?: ToolReport, probe?: ToolStatus) {
  const version = toolVersion(env?.version);
  const mismatch = probe?.available && env?.available && version !== toolVersion(probe.version);
  const error = env?.message || probe?.message || (mismatch ? 'FFmpeg 和 FFprobe 的版本不一致' : '');
  const healthy = !!env?.available && !!version && (!probe || probe.available) && !mismatch;
  type Phase = 'unknown' | 'broken' | 'ready' | 'custom' | 'updated' | 'current' | 'newer' | 'inactive' | 'available';
  let phase: Phase = healthy ? 'ready' : env ? 'broken' : 'unknown';
  if (healthy && version && report) {
    // A check may have started before an automatic update changed the active
    // executable. Report success only for a version we can actually run.
    const diff = compare(version, report.version);
    if (report.comparable === false || diff === undefined) phase = 'custom';
    else if (diff === 0) phase = report.updated ? 'updated' : 'current';
    else if (diff > 0) phase = 'newer';
    else if (report.updated) phase = 'inactive';
    else if (report.available) phase = 'available';
  }
  const status = {
    unknown: '', broken: '待修复', ready: '可用', custom: '无法比较版本，已保留当前工具',
    updated: '已更新', current: '已是最新', newer: '本机版本较新', inactive: '新版未启用',
    available: '可更新至 ' + report?.version,
  }[phase];
  const attention = phase === 'available' || phase === 'inactive' || phase === 'custom';
  return { version, phase, status, attention, error, healthy };
}
