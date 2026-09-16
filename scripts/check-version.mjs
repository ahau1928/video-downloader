import { readFileSync } from 'node:fs';
const read = path => readFileSync(new URL('../' + path, import.meta.url), 'utf8');
const json = path => JSON.parse(read(path));
const version = json('src-tauri/tauri.conf.json').version;
const lock = json('package-lock.json');
const versions = {
  'package.json': json('package.json').version,
  'package-lock.json': lock.version,
  'package-lock.json root': lock.packages[''].version,
  'Cargo.toml': read('src-tauri/Cargo.toml').match(/\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m)?.[1],
  'Cargo.lock': read('src-tauri/Cargo.lock').match(/name = "lumen-video-downloader"\r?\nversion = "([^"]+)"/)?.[1],
};
for (const [file, value] of Object.entries(versions)) {
  if (value !== version) throw new Error(`${file}: ${value}; expected ${version} from tauri.conf.json`);
}
console.log(`Version verified: ${version} (sidebar and installer share tauri.conf.json)`);
