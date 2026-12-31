# Verify the actual bytes inside both solid NSIS files, never run an installer.
from pathlib import Path
import hashlib, zlib, lzma, json, os, re, zipfile

if not __debug__:
    raise RuntimeError("Run without -O to enable the package assertions.")
os.chdir(Path(__file__).resolve().parents[1])
target=Path("src-tauri/target/release")
cfg=json.loads(Path("src-tauri/tauri.conf.json").read_text(encoding="utf8"))
version=cfg["version"]
root=Path('release')/version
assert cfg['plugins']['updater']['requireSignedVersion'] is True
def digest(b):
    return hashlib.sha256(b).hexdigest().upper()
def h(p):
    return digest(p.read_bytes())
bundle=target/'nsis'/'x64'/'lumen-video-downloader.exe'
program=bundle.read_bytes()
candidate=(target/bundle.name).read_bytes()
assert candidate.replace(b'__TAURI_BUNDLE_TYPE_VAR_UNK', b'__TAURI_BUNDLE_TYPE_VAR_NSS', 1)==program
assert b'__TAURI_BUNDLE_TYPE_VAR_NSS' in program
assert b'VIDEOTOOL_SIGNED_TEST' not in program
assert b'VIDEOTOOL_SELF_TEST' not in program
assert b'api.github.com/repos/ahau1928/video-downloader/releases/latest' in program
for pat in [os.environ["USERPROFILE"],str(Path.cwd()),"C:\\Users\\","C:/Users/"]:
    for enc in ['utf8','utf-16-le']:
        assert pat.lower().encode(enc) not in program.lower()
tools=Path('src-tauri/resources/bin')
groups=[f for f in tools.rglob('*') if f.is_file()]
nsis=(target/'nsis/x64/installer.nsi').read_text(encoding='utf-8-sig')
inventory={name.replace('\\','/') for name in re.findall(r'!insertmacro InstallResource "bin\\([^"]+)"',nsis)}
assert inventory=={p.relative_to(tools).as_posix() for p in groups}
manifest=json.loads((tools/'bundled-tools.json').read_text(encoding='utf-8-sig'))
store=tools.parent/'tool-store'
cached=json.loads((store/'active.json').read_text(encoding='utf-8-sig'))
# A successful --version probe alone cannot detect stale Python libraries
# left in the distribution when the upstream ZIP changes its runtime.
for group in ['yt-dlp','deno','ffmpeg']:
    archive=store/cached[group]['directory']/'package.zip'
    assert h(archive)==manifest[group]['sha256'].upper(),group
    assert manifest[group]['directory']=='@bundled'
    with zipfile.ZipFile(archive) as z:
        if group=='yt-dlp':
            names={n:n for n in z.namelist() if not n.endswith('/')}
            assert set(names)=={f for f in inventory if f.startswith('_internal/') or f=='yt-dlp.exe'}
        elif group=='ffmpeg':
            names={n:('LICENSE-FFmpeg.txt' if n.endswith('/LICENSE') else Path(n).name)
                   for n in z.namelist() if n.endswith(('/ffmpeg.exe','/ffprobe.exe','/LICENSE'))}
            assert len(names)==3
        else:
            names={'deno.exe':'deno.exe'}
        for name,relative in names.items():
            assert digest(z.read(name))==h(tools/relative), name
        print('Verified',group,manifest[group]['version'],len(names),'files')
for entry in json.loads((tools/'checksums.json').read_text(encoding="utf-8-sig")):
    assert h(tools/entry['file'])==entry['sha256']
components=[p for p in Path('extension').glob('*') if p.is_file()]+[Path('src-tauri/resources/fetch-tools.ps1'),bundle]
assert (components[-2]).read_bytes()==Path('scripts/fetch-tools.ps1').read_bytes()
for kind in ['setup','upgrade']:
    installer=target/'bundle'/'nsis'/f"{cfg['productName']}_{version}_x64-{kind}.exe"
    data=installer.read_bytes()
    assert data.startswith(b'MZ')
    assert zlib.crc32(data[512:-4])==int.from_bytes(data[-4:],'little')
    offset=data.find(b'NullsoftInst')+20
    assert offset>20 and data[offset]==93
    decomp=lzma.LZMADecompressor(format=lzma.FORMAT_RAW,filters=[{'id':lzma.FILTER_LZMA1,'dict_size':int.from_bytes(data[offset+1:offset+5],'little'),'lc':3,'lp':0,'pb':2}])
    s=decomp.decompress(data[offset+5:-4],max_length=600000000)
    i=0
    hashes=set()
    while i<len(s):
        size=int.from_bytes(s[i:i+4],'little')
        assert size<=len(s)-i-4, (i,size,len(s))
        hashes.add(digest(s[i+4:i+4+size]))
        i+=size+4
    for p in components:
        assert h(p) in hashes, (kind, p)
    for p in groups:
        if kind=='setup':
            assert h(p) in hashes, (kind,p)
        elif p.suffix.lower()=='.exe' or p.name=='base_library.zip':
            assert h(p) not in hashes, (kind,p)
    print('Checked',kind, len(data), 'bytes',len(hashes),'payloads','SHA256',digest(data))
    f=root/f"video-downloader_{version}_x64-{kind}.exe"
    assert f.is_file() and digest(data)==h(f)
    assert (digest(data)+'  '+f.name) in (root/'SHA256.txt').read_text(encoding="utf-8-sig").splitlines()
print('Matching app, tools, extension, script, CRCs verified. Bundled resources:',len(groups))
