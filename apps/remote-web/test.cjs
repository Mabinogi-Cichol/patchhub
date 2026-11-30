const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
class Element {
  constructor() { this.children = []; this.events = {}; this.dataset = {}; this.value = ''; this.hidden = false; this.files = []; }
  addEventListener(name, cb) { this.events[name] = cb; }
  append(...items) { this.children.push(...items); }
  insertBefore(item, before) { this.children.splice(before ? this.children.indexOf(before) : this.children.length, 0, item); }
  replaceChildren(...items) { this.children = items; }
  showModal() { this.open = true; }
  close() { this.open = false; }
  setAttribute() {}
  removeAttribute() {}
  focus() {}
  select() { this.selected = true; }
  reportValidity() { return true; }
  click() { this.events.click?.({ target: this }); }
}
const elements = new Map();
const nodes = function* (element) {
  yield element;
  for (const child of element.children ?? []) yield* nodes(child);
};
let copied;
let copyAllowed = true;
const document = {
  getElementById(id) { if (!elements.has(id)) elements.set(id, new Element()); return elements.get(id); },
  createElement() { return new Element(); },
  createTextNode(text) { return { textContent: text }; },
  execCommand(command) {
    assert.equal(command, 'copy');
    const prompt = elements.get('prompt');
    assert.equal(prompt.selected, true);
    if (!copyAllowed) return false;
    copied = prompt.value;
    return true;
  }
};
const calls = [];
const timers = new Map();
let nextTimer = 0;
const clock = {
  setTimeout(callback, delay) { timers.set(++nextTimer, {callback, delay}); return nextTimer; },
  clearTimeout(id) { timers.delete(id); }
};
function fireTimers(delay) {
  for (const [id, timer] of [...timers]) {
    if (timer.delay !== delay) continue;
    timers.delete(id);
    timer.callback();
  }
}
let readError = false;
let snapshot;
let failImport = true;
let failFirstUpdate = false;
let failRefresh = false;
let currentInstallation = null;
let installSnapshot;
let xhr;
class FakeXHR {
  constructor() { this.upload = {}; this.headers = {}; xhr = this; }
  open(method, path) { this.method = method; this.path = path; }
  setRequestHeader(name, value) { this.headers[name] = value; }
  send(file) { this.file = file; }
  abort() { this.onabort(); }
}
const source = { id:'one', name:'示例', role:'publisher', origin:'builtin', enabled:true, status:'fresh', page_hosts:['example.com'], download_hosts:[], entry_count:1, interval_hours:24, script:{api_version:1,sha256:'a'} };
const imported = { ...source, id:'two', name:'自定义来源', origin:'added' };
const failed = { ...imported, id:'three' };
let sources = [source];
const prompt = '完整 AI 提示词\n第二行';
const fetch = async (path, options) => {
  calls.push({path, ...options});
  if (path === '/api/games') return {ok:true,json:async()=>({games:[{game_id:'game-1',appid:42,name:'游戏',library:'D:/Steam'}]})};
  if (path === '/api/games/installations/current') return {ok:true,json:async()=>({installation:currentInstallation})};
  if (path === '/api/tasks/install-1') return {ok:true,json:async()=>({task_id:'install-1',...installSnapshot})};
  if (path === '/api/tasks/install-1/cancel') return {ok:true,json:async()=>({task_id:'install-1',...installSnapshot,cancel_requested:true})};
  if (path === '/api/sources' && options.method === 'GET' && failRefresh) throw new Error('offline');
  if (path === '/api/sources/one/updates') return {ok:true,json:async()=>({task_id:'manual'})};
  if (path === '/api/tasks/manual') {
    if (readError) throw Error('offline');
    return {ok:true,json:async()=>({task_id:'manual',...snapshot})};
  }
  if (path === '/api/script-prompt') return {ok:true,json:async()=>({prompt})};
  if (path === '/api/updates') return {ok:true,json:async()=>({tasks:[{source_id:'one',task_id:'task-1'}]})};
  if (path === '/api/tasks/task-1') { failRefresh = true; return {ok:true,json:async()=>({task_id:'task-1',running:false,cancel_requested:true,progress:null,result:null,error:{code:'task_cancelled'},control_error:null})}; }
  if (path === '/api/tasks/task-2') return {ok:true,json:async()=>({task_id:'task-2',running:false,error:null,control_error:null})};
  if (path === '/api/sources' && options.method === 'GET') return {ok:true, json:async()=>({sources,settings_revision:1})};
  if (path === '/api/sources' && options.method === 'POST') {
    if (failImport) return {ok:false,status:400,json:async()=>({code:'invalid_script',detail:'错误'})};
    if (failFirstUpdate) {
      sources.push(failed);
      return {ok:true,json:async()=>({rule:{id:failed.id},task_error:{code:'busy'}})};
    }
    sources = [source, imported];
    return {ok:true,json:async()=>({rule:{id:imported.id},task_id:'task-2'})};
  }
  return {ok:true,json:async()=>({})};
};
const script = fs.readFileSync('apps/remote-web/app.js','utf8').replace(/export \{\};?\s*$/, '');
vm.runInNewContext(script, {document, fetch, window:clock, navigator:{}, CSS:{escape:s=>s}, confirm:()=>true, console, Error, Map, encodeURIComponent, XMLHttpRequest:FakeXHR, crypto:{getRandomValues:data=>data.fill(7)}, Uint8Array});
const tick = () => new Promise(resolve => setTimeout(resolve, 0));
const slot = id => [...nodes(elements.get("publisher").children.find(card => card.dataset.source === id))].find(node => node.className === "source-caption");
(async()=>{
  document.getElementById('key').value='012345';
  elements.get('login-form').events.submit({preventDefault(){}});
  await tick();
  assert.equal(calls[0].headers.Authorization,'Bearer 012345');
  assert.equal(document.getElementById('workspace').hidden,false);
  elements.get('import').click();
  assert.equal(elements.get('editor').open,true);
  await tick();
  elements.get('prompt-copy').click();
  assert.equal(copied,prompt);
  assert.match(elements.get('prompt-copy').textContent,/已复制/);
  assert.equal(elements.get('prompt-box').open,false);
  copyAllowed = false;
  elements.get('prompt-copy').click();
  assert.equal(elements.get('prompt-box').open,true);
  assert.match(elements.get('prompt-feedback').textContent,/手动复制/);
  elements.get('code').value='return {}';
  elements.get('save').click();
  await tick();
  assert.equal(elements.get('code').value,'return {}');
  assert.match(elements.get('editor-notice').textContent,/invalid_script/);
  assert.equal(JSON.parse(calls.find(call => call.method === 'POST').body).code,'return {}');
  assert.equal(elements.get('editor').open,true);
  failImport=false;
  elements.get('save').click();
  await tick(); await tick();
  assert.equal(elements.get('editor').open,false);
  assert.equal(calls.at(-1).path,'/api/sources');
  assert.equal(slot('two').textContent,'已更新');
  assert.equal(slot('one').textContent,'尚未检查');
  failFirstUpdate = true;
  elements.get('import').click();
  elements.get('save').click();
  await tick();
  assert.equal(slot('three').textContent,'首次更新未启动');
  assert.equal(elements.get('notice').textContent,'脚本已保存');
  elements.get('update-all').click();
  await tick(); await tick();
  assert.match(elements.get('notice').textContent,/任务已结束，但刷新来源失败/);
  assert.equal(slot('one').textContent,'已取消');
  assert.equal(slot('two').textContent,'已更新');
  failRefresh = false;
  const card = elements.get('publisher').children[0];
  const action = [...nodes(card)].find(n => n.className?.includes('source-action'));
  const label = slot('one');
  snapshot = {running:true,progress:{phase:'index',completed:0,total:0,running:false}};
  action.click();
  await tick();
  assert.equal(label.textContent,'正在读取索引');
  assert.equal(action.textContent,'取消');
  snapshot.progress = {phase:'matched',completed:2,total:4};
  fireTimers(1000);
  await tick();
  assert.equal(label.textContent,'匹配游戏 2/4');
  snapshot.progress.total = 0;
  fireTimers(1000);
  await tick();
  assert.equal(label.textContent,'匹配游戏');
  readError = true;
  fireTimers(1000);
  await tick();
  assert.equal(action.textContent,'重查');
  readError = false;
  snapshot = {running:false,result:{status:{code:'source_offline_cached'}}};
  action.click();
  await tick();
  fireTimers(3000);
  assert.equal(label.textContent,'来源离线，已保留缓存');
  assert.equal(action.textContent,'更新');
  assert.equal(slot('two').textContent,'尚未检查');
  elements.get('games-tab').click();
  await tick();
  assert.equal(elements.get('sources-page').hidden,true);
  assert.equal(elements.get('games-list').children.length,1);
  elements.get('games-search').value='42';
  elements.get('games-search').events.input();
  elements.get('games-list').children[0].click();
  elements.get('patch-file').files=[{name:'patch.ZIP',size:4096}];
  elements.get('patch-file').events.change();
  elements.get('install-submit').click();
  assert.equal(xhr.path,'/api/games/game-1/installations');
  assert.equal(xhr.headers['Content-Type'],'application/octet-stream');
  assert.equal(xhr.headers['X-Patch-Format'],'zip');
  assert.equal(xhr.file.name,'patch.ZIP');
  xhr.upload.onprogress({loaded:2048,total:4096,lengthComputable:true});
  assert.match(elements.get('install-detail').textContent,/2.0 KiB \/ 4.0 KiB/);
  xhr.upload.onload();
  assert.equal(elements.get('install-label').textContent,'正在提交');
  const id=xhr.headers['X-Submission-Id'];
  currentInstallation={submission_id:id,game:{game_id:'game-1',appid:42,name:'游戏'},format:'zip',state:'started',task_id:'install-1'};
  installSnapshot={running:true,cancel_requested:false,progress:{stage:'applying',bytes_done:10,total_bytes:20,files_done:1,total_files:2},result:null,error:null,control_error:null};
  xhr.onerror();
  await tick(); await tick();
  assert.equal(elements.get('install-label').textContent,'正在写入文件');
  assert.match(elements.get('install-detail').textContent,/文件 1 \/ 2/);
  assert.equal(elements.get('install-action').textContent,'取消安装');
  elements.get('install-action').click();
  await tick();
  assert.equal(elements.get('install-label').textContent,'正在取消');
  installSnapshot={running:false,cancel_requested:true,progress:null,result:{disposition:'cancelled',state:'failed',error:null},error:null,control_error:null};
  fireTimers(1000);
  await tick();
  assert.equal(elements.get('install-label').textContent,'安装已取消');
  assert.match(elements.get('install-detail').textContent,/已写入文件/);
  elements.get('install-submit').click();
  const secondUpload = xhr;
  currentInstallation={...currentInstallation,submission_id:'another-browser'};
  secondUpload.onerror();
  await tick();
  assert.equal(elements.get('install-label').textContent,'未找到本次上传回执');
  assert.equal(xhr,secondUpload);
  elements.get('sources-tab').click();
  assert.equal(elements.get('sources-page').hidden,false);
  console.log('remote web protocol interaction: passed');
})().catch(error=>{console.error(error);process.exitCode=1});
