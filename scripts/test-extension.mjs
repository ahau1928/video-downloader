import vm from 'node:vm';
import fs from 'node:fs';
import assert from 'node:assert/strict';
const source=fs.readFileSync(new URL('../extension/popup.js',import.meta.url),'utf8');
async function run({url='https://www.youtube.com/watch?v=test',permission=true,nativeError=false}={}){
 const calls=[],elements={};
 const get=id=>elements[id]??=( {textContent:'',disabled:true,classList:{toggle(){}},addEventListener(name,cb){this[name]=cb}} );
 const chrome={tabs:{async query(){return [{id:7,url,title:'测试视频'}]}},permissions:{async request(value){calls.push(['permission',value]);return permission}},cookies:{async getAllCookieStores(){return [{id:'correct-profile',tabIds:[7]},{id:'other-profile',tabIds:[8]}]},async getAll(query){calls.push(['cookies',query]);return [{domain:'.youtube.com',path:'/',name:'test',value:'synthetic',secure:true,httpOnly:true,hostOnly:false}]}},runtime:{async sendNativeMessage(host,msg){calls.push(['native',host,msg]);if(nativeError)throw Error('Native host not found');return {ok:true,message:'发送成功'}}}};
 vm.runInNewContext(source,{chrome,document:{getElementById:get},URL});
 await new Promise(setImmediate);
 return {calls,get};
}
let t=await run();assert.equal(t.get('site').textContent,'YouTube');assert.equal(t.calls.length,0,'must not read cookies on popup open');await t.get('send').click();
assert.deepEqual(t.calls[0][1].origins[0],'https://*.youtube.com/*');assert.equal(t.calls[1][1].storeId,'correct-profile');assert.equal(t.calls[2][2].action,'send');
t=await run({permission:false});await t.get('authorize').click();assert.equal(t.calls.length,1,'permission refusal must stop access');
t=await run({url:'https://youtube.com.evil.test/video'});assert.equal(t.get('send').disabled,true);assert.equal(t.calls.length,0);
t=await run({nativeError:true});await t.get('send').click();assert.match(t.get('status').textContent,/启用浏览器连接/);
console.log('Extension tests passed: explicit permission, site scope, active profile, denial, unsupported URLs, connection guidance');

// The playback worker only signals readiness. The visible popup handles a
// short-lived, pre-authorized request on the matching foreground tab.
const watchUrl = 'https://www.youtube.com/watch?v=abcdefghijk#vd-verify='+'b'.repeat(32);
const automatic = watchUrl.replace('#vd-verify=', '#vd-verify-auto=');
const legacyId='vd-youtube-verify', currentId='vd-youtube-verify-v2';
for (const url of [watchUrl,automatic]) {
  const manual=await run({url});
  await manual.get('send').click();
  assert.equal(manual.calls.at(-1)[2].url,watchUrl.split('#')[0], 'queue links never contain verification markers');
}
async function verifiedPopup({optIn=true, legacy=false, url=watchUrl, readyUrl=url,
    focused=true, permission=true, age=10, approved=true, other=false, privateTab=false, ready=true}={}) {
  const elements={},calls=[];
  const registrations=new Set();
  if(optIn) registrations.add(currentId);
  if(legacy) registrations.add(legacyId);
  const get=id=>elements[id]??={classList:{toggle(){}},addEventListener(n,fn){this[n]=fn}};
  const tab={id:8,url,incognito:privateTab,active:true};
  const chrome={
    tabs:{async query(){return [tab]}},
    permissions:{async contains(){return permission},async request(){calls.push('consent');return permission}},
    scripting:{
      async getRegisteredContentScripts({ids}){return ids.filter(id=>registrations.has(id)).map(id=>({id}))},
      async registerContentScripts([item]){assert.equal(item.id,currentId);assert.equal(item.matches[0],'https://www.youtube.com/watch*');registrations.add(item.id);},
      async unregisterContentScripts({ids}){ids.forEach(id=>registrations.delete(id))}
    },
    storage:{session:{
      async get(){return ready?{vdReady:{tabId:other?9:8,url:readyUrl,at:Date.now()-age}}:{}},
      async remove(){ready=false}
    }},
    runtime:{async sendNativeMessage(host,msg){
      calls.push(msg.action);
      if(msg.action==='sync_check') assert.equal(msg.cookies,undefined);
      if(msg.action==='sync_check'||msg.action==='verified') assert.equal(msg.url,url);
      assert.equal(host,'com.jasonpan.video_downloader');
      return {ok:approved,verification:true};
    }},
    cookies:{
      async getAllCookieStores(){return [{id:'mock',tabIds:[8]}]},
      async getAll(opts){
        assert.equal(opts.domain,'youtube.com'); assert.equal(opts.storeId,'mock'); calls.push('allowed-site');
        return [{domain:'.youtube.com',name:'sample',value:'synthetic',path:'/'}]
      }
    }
  };
  vm.runInNewContext(source,{URL,chrome,document:{hasFocus:()=>focused,visibilityState:'visible',getElementById:get},
    setTimeout:fn=>setImmediate(fn)});
  await new Promise(setImmediate); await new Promise(setImmediate);
  return {calls,get,registrations};
}
for(const url of [watchUrl,automatic]){
  for(const invalid of [{optIn:false},{optIn:false,legacy:true},{age:20000},{other:true},{privateTab:true},{permission:false},
    {focused:false},{approved:false},{ready:false},{readyUrl:url===automatic?watchUrl:automatic}]){
    const {calls}=await verifiedPopup({url,...invalid});
    assert.ok(!calls.includes('allowed-site')&&!calls.includes('verified'));
  }
  const allowed=await verifiedPopup({url});
  assert.deepEqual(allowed.calls,['sync_check','allowed-site','verified']);
}
const malformed=await verifiedPopup({url:automatic.replace('-auto=', '-auto-auto=')});
assert.deepEqual(malformed.calls,[]);
const refused=await verifiedPopup({optIn:false,legacy:true,permission:false,url:automatic});
refused.get('auto').checked=true;
await refused.get('auto').change();
assert.equal(refused.get('auto').checked,false);
assert.deepEqual(refused.calls,['consent']);
assert.ok(!refused.registrations.has(currentId));
const setup=await verifiedPopup({optIn:false,legacy:true,url:automatic});
assert.equal(setup.get('auto').checked,false);
assert.deepEqual(setup.calls,[]);
setup.get('auto').checked=true;
await setup.get('auto').change();
assert.equal(setup.get('auto').checked,true);
assert.deepEqual(setup.calls,['consent','ping']);
assert.deepEqual([...setup.registrations],[currentId]);
setup.get('auto').checked=false;
await setup.get('auto').change();
assert.equal(setup.get('auto').checked,false);
assert.equal(setup.registrations.size,0);
console.log('Manual and automatic markers, enrollment upgrade, consent, opt-out, stale tab and request rejection passed');
