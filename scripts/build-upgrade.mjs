// Run after "tauri build --bundles nsis". Reuse Tauri's complete resource
// inventory (including uninstall entries) and the exact same app executable.
import { spawnSync } from 'node:child_process';
import { copyFileSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { compilerPath } from './nsis-compiler.mjs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../src-tauri/', import.meta.url));
const { version, productName } = JSON.parse(readFileSync(path.join(root, 'tauri.conf.json'), 'utf8'));
const release = path.join(root, 'target', 'release');
const dir = path.join(release, 'nsis', 'x64');
const script = readFileSync(path.join(dir, 'installer.nsi'), 'utf8');
function definition(name) {
  const value = script.match(new RegExp('^!define ' + name + ' "([^"]+)"', 'm'))?.[1];
  if (!value) throw new Error('NSIS 脚本缺少 ' + name);
  return value;
}
if (definition('VERSION') !== version || definition('PRODUCTNAME') !== productName ||
    definition('ARCH') !== 'x64' || !script.includes('!ifdef LIGHT_UPGRADE') ||
    !script.includes('Call CheckBundledTools')) {
  throw new Error('请先重新构建当前版本的完整 NSIS 安装包。');
}
const packagePath = path.join(release, 'bundle', 'nsis', productName + '_' + version + '_x64-');
const full = statSync(packagePath + 'setup.exe');
for (const file of [path.join(dir, 'installer.nsi'), path.join(root, 'windows', 'installer.nsi')]) {
  if (statSync(file).mtimeMs > full.mtimeMs) throw new Error('安装文件已变更，请重新构建完整包。');
}
// The CLI restores the original EXE after packaging (even changing its mtime).
// Match the NSIS bundle marker in a private staging copy for the light build.
const program = definition('MAINBINARYSRCPATH');
if (statSync(program).mtimeMs > full.mtimeMs + 2000) throw new Error('主程序已重新编译，请先构建完整包。');
const marker = '__TAURI_BUNDLE_TYPE_VAR_';
const data = readFileSync(program);
const unknown = data.indexOf(marker + 'UNK');
if (unknown >= 0) data.write(marker + 'NSS', unknown, 'ascii');
if (!data.includes(marker + 'NSS')) throw new Error('主程序缺少 NSIS 标识，无法生成精简包。');
const staged = path.join(dir, path.basename(program));
writeFileSync(staged, data);
writeFileSync(path.join(dir, 'upgrade.nsi'), script.replace(program, () => staged));
const compiler = compilerPath(definition('ADDITIONALPLUGINSPATH'));
const result = spawnSync(compiler, ['/V2', '/INPUTCHARSET', 'UTF8', '/DLIGHT_UPGRADE', 'upgrade.nsi'],
  { cwd: dir, windowsHide: true, timeout: 120_000, stdio: 'inherit' });
if (result.error) throw result.error;
if (result.status !== 0) throw new Error('生成精简包失败，退出码 ' + result.status);

const output = path.join(dir, 'nsis-upgrade.exe');
const bytes = statSync(output).size;
if (bytes >= full.size / 2) throw new Error('精简包体积异常，请检查是否意外包含了工具。');
const destination = packagePath + 'upgrade.exe';
copyFileSync(output, destination);
console.log(destination + ' (' + (bytes / 1048576).toFixed(2) + ' MiB)');
