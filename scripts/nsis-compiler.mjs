import { existsSync } from 'node:fs';
import path from 'node:path';

// The pinned Tauri CLI caches NSIS separately from its versioned plugins.
export function compilerPath(plugin) {
  const root = path.resolve(plugin, '../../../..');
  const compiler = path.join(root, 'NSIS-3.13', 'makensis.exe');
  if (existsSync(compiler)) return compiler;
  const legacy = path.resolve(plugin, '../../..', 'makensis.exe');
  if (existsSync(legacy)) return legacy;
  throw new Error('找不到 Tauri 的 NSIS 编译器，请先运行完整构建。');
}
