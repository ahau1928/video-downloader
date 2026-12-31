// Run on Windows after tauri build. Compile only the upgrade callbacks into a
// disposable NSIS fixture. It has no uninstall code, real payload, registry
// access, process termination, shortcut creation or application launch.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync, copyFileSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = f => readFileSync(f, 'utf8').replaceAll('\r\n', '\n');
const nsi = read(path.join(root, 'src-tauri/target/release/nsis/x64/installer.nsi'));
const version = JSON.parse(read(path.join(root,'package.json'))).version;
function fn(name) {
  const start = nsi.indexOf('Function ' + name + '\n');
  const end = nsi.indexOf('\nFunctionEnd', start);
  assert.ok(start >= 0 && end > start, 'Missing NSIS function ' + name);
  return nsi.slice(start, end + 12);
}
function define(key) {
  const line = nsi.split('\n').find(l => l.startsWith('!define ' + key + ' '));
  assert.ok(line, 'Missing definition ' + key);
  return line;
}
assert.equal(define('VERSION'), '!define VERSION "' + version + '"');
assert.ok(nsi.includes('!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowUpgradeWelcome'));
assert.ok(nsi.includes('!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckUpgradeReady'));
assert.ok(nsi.includes('!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowUpgradeFinish'));
assert.ok(nsi.includes('!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfUpgrading\n!insertmacro MUI_PAGE_DIRECTORY'));
assert.match(fn('PageLeaveReinstall'), /^Function PageLeaveReinstall\n  .*UpgradeFrom != "" .*Return/);
for (const name of ['CreateOrUpdateStartMenuShortcut','CreateOrUpdateDesktopShortcut']) {
  assert.match(fn(name).split('\n')[1], /UpgradeFrom != "" .*Return/);
}
const install = nsi.slice(nsi.indexOf('Section Install\n'), nsi.indexOf('; Copy resources'));
assert.match(install, /UpgradeFrom != ""\s+Call CheckUpgradeReady\s+SetOverwrite on\s+.*Else.*\s+!insertmacro CheckIfAppIsRunning/);
assert.ok(install.includes('File "${MAINBINARYSRCPATH}"'));
assert.doesNotMatch(install, /ExecWait|Delete|RmDir/);
const plugin = define('ADDITIONALPLUGINSPATH').split('"')[1];
const compiler = path.resolve(plugin, '../../..', 'makensis.exe');
const dest = path.join(root, '.review');
mkdirSync(dest, {recursive:true});
const dir = mkdtempSync(path.join(dest, 'nsis-test-'));

// Feed synthetic installation records to the actual version and path checks.
const init = fn('.onInit').replace('!insertmacro SetContext','')
  .replaceAll('$LOCALAPPDATA', '$EXEDIR');
const restore = fn('RestorePreviousInstallLocation')
  .replace(/ReadRegStr [^\n]+/, 'StrCpy $4 "$EXEDIR\\旧版 目录"');
const detect = fn('DetectUpgrade')
  .replace(/ReadRegStr (\$\d) SHCTX "\$\{UNINSTKEY\}" "(\w+)"/g,
    (_, reg, key) => 'ReadINIStr ' + reg + ' "$EXEDIR\\state.ini" "app" "' + key + '"');
const busy = fn('CheckUpgradeReady')
  .replace(/nsis_tauri_utils::FindProcessCurrentUser [^\n]+\n  Pop \$0/,
    'ReadINIStr $0 "$EXEDIR\\state.ini" "app" "inUse"');
const gate = fn('PageReinstall').split('; Uninstall previous WiX')[0];
assert.ok(gate.includes('UpgradeFrom') && gate.includes('Abort'));

const fixture = `Unicode true
RequestExecutionLevel user
Name "Upgrade test"
OutFile "check.exe"
InstallDir "placeholder\\test"
!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!define PLACEHOLDER_INSTALL_DIR "placeholder\\test"
${['ADDITIONALPLUGINSPATH','PRODUCTNAME','MAINBINARYNAME','MANUFACTURER','VERSION','ARCH','DISPLAYLANGUAGESELECTOR','INSTALLMODE'].map(define).join('\n')}
!addplugindir "\${ADDITIONALPLUGINSPATH}"
Var PassiveMode
Var NoShortcutMode
Var UpdateMode
Var UpgradeFrom
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW TestWelcome
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckUpgradeReady
!insertmacro MUI_PAGE_WELCOME
Page custom PageReinstall
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfUpgrading
!define MUI_PAGE_CUSTOMFUNCTION_SHOW UnexpectedPage
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION NeverLaunch
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION NeverLaunch
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW TestFinish
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"

${init}
${restore}
${detect}
${busy}
${fn('SkipIfPassive')}
${fn('SkipIfUpgrading')}
${fn('ShowUpgradeWelcome')}
${fn('ShowUpgradeFinish')}

${gate}
  ; Reaching the original maintenance logic is an error during upgrade.
  SetErrorLevel 41
  Quit
FunctionEnd

Function UnexpectedPage
  SetErrorLevel 42
  Quit
FunctionEnd

Function NeverLaunch
  SetErrorLevel 43
  Quit
FunctionEnd

Function TestWelcome
  Call ShowUpgradeWelcome
  \${If} $UpgradeFrom != ""
    \${NSD_GetText} $mui.Button.Next $0
    StrCmp $0 "立即升级" +3
    SetErrorLevel 44
    Quit
    WriteINIStr "$EXEDIR\\state.ini" "test" "welcome" "$UpgradeFrom"
  \${EndIf}
  System::Call 'user32::PostMessageW(p $HWNDPARENT, i 0x408, p 1, p 0)'
FunctionEnd

Function TestFinish
  Call ShowUpgradeFinish
  \${NSD_GetState} $mui.FinishPage.ShowReadme $0
  WriteINIStr "$EXEDIR\\state.ini" "test" "shortcut" $0
  \${NSD_Uncheck} $mui.FinishPage.Run
  System::Call 'user32::PostMessageW(p $HWNDPARENT, i 0x408, p 1, p 0)'
FunctionEnd

Section Install
  StrCmp $UpgradeFrom "" invalid
  StrCmp $INSTDIR "$EXEDIR\\旧版 目录" 0 invalid
  Call CheckUpgradeReady
  SetOutPath "$EXEDIR\\旧版 目录"
  SetOverwrite on
  File "/oname=\${MAINBINARYNAME}.exe" "new.txt"
  SetAutoClose true
  Goto done
  invalid:
    SetErrorLevel 45
    Quit
  done:
SectionEnd
`;
assert.doesNotMatch(fixture, /\b(?:Exec\w*|ReadReg\w+|WriteReg\w+|Delete\w*|RmDir|CreateShortcut|KillProcess\w*|WriteUninstaller)\b/i);
writeFileSync(path.join(dir,'check.nsi'), '\ufeff' + fixture);
writeFileSync(path.join(dir,'new.txt'), 'new');
const compile = spawnSync(compiler, ['/V2','check.nsi'], {cwd:dir,encoding:'utf8',windowsHide:true,timeout:20000});
assert.equal(compile.status,0, [compile.error,compile.stdout,compile.stderr].join('\n'));

function test(id, expected, overrides = {}, flags = [], missing = false) {
  const work = path.join(dir, id);
  const old = path.join(work, '旧版 目录');
  mkdirSync(old, {recursive:true});
  const exe = path.join(work,'check.exe');
  copyFileSync(path.join(dir,'check.exe'),exe);
  const main = path.join(old, define('MAINBINARYNAME').split('"')[1] + '.exe');
  if (!missing) writeFileSync(main, 'old');
  writeFileSync(path.join(old,'queue.json'), 'keep');
  const fields = {
    DisplayName:define('PRODUCTNAME').split('"')[1],
    Publisher:define('MANUFACTURER').split('"')[1],
    MainBinaryName:path.basename(main), InstallLocation:'"' + old + '"',
    DisplayVersion:'0.6.6', inUse:1, ...overrides,
  };
  const ini = path.join(work, 'state.ini');
  const settings = Object.entries(fields).map(([k,v])=>k+'='+v).join('\r\n');
  writeFileSync(ini,'\ufeff[app]\r\n'+settings+'\r\n','utf16le');
  const result = spawnSync(exe, flags, {cwd:work,windowsHide:true,timeout:12000});
  assert.equal(result.status, expected, id + ' ' + (result.error||''));
  assert.equal(read(path.join(old,'queue.json')), 'keep');
  if (missing) assert.ok(!existsSync(main));
  else assert.equal(read(main), expected === 0 ? 'new' : 'old');
  if (expected === 0 && !flags.length) {
    const log = readFileSync(ini,'utf16le');
    assert.ok(log.includes('welcome='+fields.DisplayVersion) && log.includes('shortcut=0'), log);
  }
  console.log('PASS', id);
}
test('upgrade',0);
test('last-patch',0,{DisplayVersion:'0.6.7'});
test('silent',0,{},['/S']);
test('passive',0,{},['/P']);
test('running',32,{inUse:0},['/S']);
test('running-passive',32,{inUse:0},['/P']);
test('same-version',41,{DisplayVersion:version});
test('downgrade',41,{DisplayVersion:'99.1.0'});
test('fresh',41,{DisplayName:'',DisplayVersion:''},[],true);
test('other-app',41,{Publisher:'other'});
test('other-path',41,{InstallLocation:'other'});
test('missing-binary',41,{},[],true);
