//! Client-side JavaScript for Nexa Learn Web Canvas (1:1 parity across all 8 modules).

pub const WEB_UI_JS: &str = r##"
const TOKEN = new URLSearchParams(location.search).get('token') || '';
let activeSessionId = null, activeSideThread = 'default', filterKind = '';
let strokes = [], drawing = false, curPath = [], activeAbort = null;
let imgDataUrl = '', imgStrokes = [], imgDrawing = false, imgCur = [];

async function api(path, method='GET', body=null, signal=null){
  const headers = {'Content-Type':'application/json'};
  if(TOKEN) headers['Authorization'] = 'Bearer ' + TOKEN;
  const r = await fetch(path, {method, headers, body: body?JSON.stringify(body):null, signal});
  if(!r.ok) throw new Error(await r.text());
  const ct = r.headers.get('content-type') || '';
  return ct.includes('application/json') ? r.json() : r.text();
}

document.querySelectorAll('.tab').forEach(btn=>btn.onclick=()=>{
  document.querySelectorAll('.tab').forEach(b=>b.classList.remove('active'));
  document.querySelectorAll('.view').forEach(v=>v.classList.remove('active'));
  btn.classList.add('active');
  document.getElementById('view-'+btn.dataset.view).classList.add('active');
  if(btn.dataset.view==='graph') reloadGraph();
  if(btn.dataset.view==='flashcards') loadFlashcards();
  if(btn.dataset.view==='coding') loadCoding();
  if(btn.dataset.view==='drawing'){ loadDrawings(); loadImages(); }
  if(btn.dataset.view==='notes') loadNote();
  if(btn.dataset.view==='settings') loadSettings();
});
function openSettings(){ document.querySelector('[data-view="settings"]').click(); }
function toggleShortcuts(){ document.getElementById('shortcutsModal').classList.toggle('open'); }

async function boot(){ await loadSettings(); await loadSessions(); }

async function loadSessions(){
  const data = await api('/api/v1/sessions' + (filterKind ? '?kind='+filterKind : ''));
  const a = data.analytics;
  document.getElementById('costPill').textContent = `${a.total_propositions} 命题 · ${a.total_tokens} tok · $${a.estimated_cost_usd.toFixed(4)}`;
  const wrap = document.getElementById('sessionList'); wrap.innerHTML = '';
  data.sessions.forEach(s=>{
    const el = document.createElement('div');
    el.className = 'sess-item' + (s.id===activeSessionId?' active':'');
    el.innerHTML = `<div><strong>#${s.id} ${esc(s.title)}</strong></div><div class="muted">${s.phase} · 掌握 ${s.mastery_pct}% · ${s.verified_steps}/${s.step_count}</div>`;
    el.onclick = ()=>{ activeSessionId = s.id; loadSessionDetail(s.id); loadSessions(); };
    wrap.appendChild(el);
  });
  if(!activeSessionId && data.sessions.length){ activeSessionId = data.sessions[0].id; loadSessionDetail(activeSessionId); }
}

async function loadSessionDetail(id){
  const d = await api(`/api/v1/sessions/${id}`);
  document.getElementById('sessTitle').textContent = `#${d.session.id} ${d.session.title}`;
  document.getElementById('sessGoal').textContent = `目标：${d.session.goal} · 掌握度 ${d.session.mastery_pct}%`;
  const stp = document.getElementById('stepper'); stp.innerHTML='';
  let activeStep = d.steps.find(x=>x.status==='active'||x.status==='repairing') || d.steps[0];
  d.steps.forEach(st=>{
    const b = document.createElement('div');
    b.className = 'step-box ' + st.status;
    b.innerHTML = `<div><strong>#${st.ord} ${esc(st.phase)}</strong></div><div class="muted">${esc(st.title)}</div>`;
    stp.appendChild(b);
  });
  document.getElementById('activeStepCard').innerHTML = activeStep ? `
    <div class="between"><strong>当前节点：${esc(activeStep.title)}</strong><span class="badge">${esc(activeStep.status)}</span></div>
    <p><strong>预测引导：</strong>${esc(activeStep.prediction_prompt)}</p>
    <p class="muted"><strong>检验问题：</strong>${esc(activeStep.check_question)}</p>` : '暂无步骤';
  document.getElementById('turnHistory').innerHTML = d.turns.map(t=>`
    <div class="card"><div class="between"><strong>置信度 ${t.confidence}/5</strong><span class="muted">${t.repaired_misconception?'触发修复':'验证通过'} · ${t.tokens_used} tok</span></div>
    <div style="margin:4px 0">${esc(t.thinking_out_loud)}</div><div class="muted">${esc(t.ai_feedback)}</div></div>`).join('');
  document.getElementById('sideQList').innerHTML = d.side_questions.map(q=>`
    <div class="card"><div><strong>问：</strong>${esc(q.question)}</div><div class="muted" style="margin-top:4px"><strong>答：</strong>${esc(q.answer)}</div></div>`).join('');
  loadSideThreads();
}

async function loadPlanTree(){
  if(!activeSessionId) return;
  const pt = await api(`/api/v1/sessions/${activeSessionId}/plan-tree`);
  const card = document.getElementById('planTreeCard');
  card.style.display = card.style.display==='none' ? 'block' : 'none';
  card.innerHTML = `<strong>交互计划树 & Mermaid 大纲</strong><pre class="code" style="margin-top:6px">${esc(pt.mermaid)}</pre>`;
}

async function loadDemo(){
  if(!activeSessionId) return;
  const card = document.getElementById('demoCard');
  card.style.display = 'block';
  const freq = parseFloat(document.getElementById('demoFreq').value||'2');
  const gain = parseFloat(document.getElementById('demoGain').value||'1');
  document.getElementById('demoVal').textContent = `f=${freq} Hz · |H|=${gain}`;
  const r = await api(`/api/v1/sessions/${activeSessionId}/demo`,'POST',{freq,gain});
  document.getElementById('demoSvgWrap').innerHTML = r.svg;
}

function setFilter(k){ filterKind=k; loadSessions(); }
async function createLesson(){
  const goal = prompt('输入你想攻克的硬核学习目标：','理解卡尔曼滤波如何融合预测与观测不确定性');
  if(!goal) return;
  const r = await api('/api/v1/sessions','POST',{goal});
  activeSessionId = r.session_id;
  await loadSessions(); await loadSessionDetail(activeSessionId);
}
async function genPractice(){
  const r = await api('/api/v1/practice/generate','POST',{});
  activeSessionId = r.session_id;
  await loadSessions(); await loadSessionDetail(activeSessionId);
}
async function submitTurn(){
  if(!activeSessionId) return;
  activeAbort = new AbortController();
  const thinking = document.getElementById('thinkInput').value.trim();
  const confidence = parseInt(document.getElementById('confidenceSel').value,10);
  const path = document.getElementById('filePathInput').value.trim();
  try{
    await api(`/api/v1/sessions/${activeSessionId}/turn`,'POST',{thinking_out_loud:thinking,confidence,attached_paths:path?[path]:[]},activeAbort.signal);
    document.getElementById('thinkInput').value='';
    await loadSessions(); await loadSessionDetail(activeSessionId);
  }catch(e){ if(e.name!=='AbortError') alert(e.message); }
  finally{ activeAbort = null; }
}
async function abortTurn(){
  if(activeAbort) activeAbort.abort();
  if(activeSessionId) await api(`/api/v1/sessions/${activeSessionId}/abort`,'POST',{});
}
async function steerSession(){
  if(!activeSessionId) return;
  const dir = prompt('输入纠偏指令（例如：跳过推导直接给工程反例）：');
  if(!dir) return;
  await api(`/api/v1/sessions/${activeSessionId}/steer`,'POST',{instruction:dir});
  await loadSessionDetail(activeSessionId);
}
async function exportSessionMd(){
  if(!activeSessionId) return;
  const md = await api(`/api/v1/sessions/${activeSessionId}/markdown`);
  downloadText(`nexa-learn-session-${activeSessionId}.md`, md);
}

async function loadSideThreads(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/side-threads`);
  const bar = document.getElementById('sideThreadBar');
  bar.innerHTML = list.map(t=>`<button class="${t.id===activeSideThread?'primary':''}" onclick="selectSideThread('${t.id}',${t.used_tokens},${t.budget_tokens},${t.stopped})">${esc(t.anchor_label)}${t.stopped?'(已停)':''}</button>`).join('');
  if(list.length){
    const cur = list.find(x=>x.id===activeSideThread) || list[0];
    activeSideThread = cur.id;
    const pct = Math.min(100, Math.round((cur.used_tokens / Math.max(1,cur.budget_tokens))*100));
    document.getElementById('sideBudgetWrap').innerHTML = `支线上下文预算：${cur.used_tokens}/${cur.budget_tokens} tok (${pct}%)<div class="bar-bg"><div class="bar-fg" style="width:${pct}%"></div></div>`;
  } else {
    document.getElementById('sideBudgetWrap').textContent = '默认支线 · 预算 0/4000 tok';
  }
}
function selectSideThread(tid){ activeSideThread=tid; loadSideThreads(); }
async function createSideThread(){
  if(!activeSessionId) return;
  const anchor = prompt('输入支线锚定主题：','边界反例追问');
  if(!anchor) return;
  const r = await api(`/api/v1/sessions/${activeSessionId}/side-threads`,'POST',{anchor_label:anchor});
  activeSideThread = r.thread_id;
  loadSideThreads();
}
async function stopSideThread(){
  if(!activeSessionId || !activeSideThread) return;
  await api(`/api/v1/sessions/${activeSessionId}/side-chats/${activeSideThread}/stop`,'POST',{});
  loadSideThreads();
}
async function askSide(){
  if(!activeSessionId) return;
  const q = document.getElementById('sideQInput').value.trim();
  if(!q) return;
  await api(`/api/v1/sessions/${activeSessionId}/side-questions`,'POST',{question:q,thread_id:activeSideThread});
  document.getElementById('sideQInput').value='';
  await loadSessionDetail(activeSessionId);
}

async function inspectFile(){
  const p = document.getElementById('filePathInput').value.trim();
  if(!p) return;
  const mode = document.getElementById('fileModeSel').value;
  const q = document.getElementById('fileQueryInput').value.trim();
  try{
    const r = await api('/api/v1/files/inspect','POST',{path:p,mode,query:q});
    if(r.kind==='find') document.getElementById('filePreview').textContent = `找到 ${r.matches.length} 项：\n` + r.matches.slice(0,12).join('\n');
    else if(r.kind==='pdf') document.getElementById('filePreview').textContent = `PDF (${r.pages} 页)：` + (r.preview||'').slice(0,260);
    else if(r.kind==='dir') document.getElementById('filePreview').textContent = `目录共 ${r.entries.length} 项：` + r.entries.slice(0,10).map(e=>e.name).join(', ');
    else document.getElementById('filePreview').textContent = (r.grep_matches&&r.grep_matches.length ? r.grep_matches.join('\n') : (r.preview||'').slice(0,260));
  }catch(e){ document.getElementById('filePreview').textContent = e.message; }
}

async function reloadGraph(){
  const svg = await api('/graph.svg');
  const wrap = document.getElementById('graphSvgWrap');
  wrap.innerHTML = svg;
  bindGraphDrag(wrap.querySelector('svg'));
  const g = await api('/api/v1/graph');
  document.getElementById('nodeList').innerHTML = g.nodes.map(n=>`<div class="between" style="padding:4px 0;border-bottom:1px solid var(--line)"><span>P#${n.id} [${esc(n.domain)}] ${esc(n.claim)}</span><button class="danger" onclick="delNode(${n.id})">删除</button></div>`).join('');
  document.getElementById('folderList').innerHTML = (g.folders||[]).map(f=>`<div>${esc(f.name)} · ${esc(f.root_path)} (${f.imported_count} 命题 · 覆盖 ${f.coverage_pct}%)</div>`).join('');
}
function bindGraphDrag(svg){
  if(!svg) return;
  let dragG=null, dragId=null, ox=0, oy=0;
  svg.querySelectorAll('g').forEach(g=>{
    const txt = g.querySelector('text');
    const m = txt && txt.textContent.match(/P#(\d+)/);
    if(!m) return;
    g.style.cursor='grab';
    g.onpointerdown = e=>{ dragG=g; dragId=parseInt(m[1],10); ox=e.clientX; oy=e.clientY; g.setPointerCapture(e.pointerId); };
    g.onpointermove = e=>{ if(!dragG) return; dragG.setAttribute('transform',`translate(${e.clientX-ox},${e.clientY-oy})`); };
    g.onpointerup = async e=>{
      if(!dragG) return;
      const rect = dragG.querySelector('rect');
      const nx = parseFloat(rect.getAttribute('x')) + 115 + (e.clientX-ox);
      const ny = parseFloat(rect.getAttribute('y')) + 32 + (e.clientY-oy);
      dragG=null;
      await api('/api/v1/graph/positions','POST',{id:dragId,x:nx,y:ny});
      reloadGraph();
    };
  });
}
async function delNode(id){ await api(`/api/v1/graph/nodes/${id}`,'DELETE'); reloadGraph(); }
async function importNotes(){
  const domain = document.getElementById('mdDomain').value.trim()||'notes';
  const markdown = document.getElementById('mdInput').value;
  await api('/api/v1/graph/import','POST',{domain,markdown});
  document.getElementById('mdInput').value=''; reloadGraph(); loadSessions();
}
async function importFolder(){
  const name = document.getElementById('folderName').value.trim()||'local-docs';
  const root_path = document.getElementById('folderPath').value.trim();
  if(!root_path) return;
  await api('/api/v1/graph/sources','POST',{name,root_path}); reloadGraph();
}
async function saveGraphSettings(){
  await api('/api/v1/graph/render-settings','POST',{layout:document.getElementById('graphLayoutSel').value,show_edge_labels:true,show_confidence_rings:true,cluster_by_domain:true});
  reloadGraph();
}

async function loadFlashcards(){
  const list = await api('/api/v1/flashcards');
  document.getElementById('flashcardList').innerHTML = list.map(c=>`
    <div class="card"><div><strong>Q:</strong> ${esc(c.front)}</div>
    <details style="margin:6px 0"><summary class="muted">点击翻面查看答案</summary><div style="margin-top:4px">${esc(c.back)}</div></details>
    <div class="row"><span class="muted">间隔 ${c.interval_days} 天 · EF ${c.ease_factor.toFixed(2)}</span>
      <button onclick="reviewCard(${c.id},'again')">重来</button><button onclick="reviewCard(${c.id},'hard')">困难</button>
      <button class="primary" onclick="reviewCard(${c.id},'good')">掌握</button><button onclick="reviewCard(${c.id},'easy')">轻松</button>
    </div></div>`).join('');
}
async function reviewCard(id,rating){ await api(`/api/v1/flashcards/${id}/review`,'POST',{rating}); loadFlashcards(); }
async function genFlashcards(){ await api('/api/v1/flashcards/generate','POST',{}); loadFlashcards(); }

async function loadCoding(){
  const list = await api('/api/v1/coding');
  document.getElementById('codingList').innerHTML = list.map(p=>`
    <div class="card"><div class="between"><strong>${esc(p.title)} (${esc(p.language)})</strong><div class="row"><button onclick="copyCode(${p.id})">一键复制</button><span class="badge">${p.passed?'已通过':'待提交'}</span></div></div>
    <p class="muted">${esc(p.prompt)}</p>
    <pre class="code">${esc(p.last_submission||p.starter_code)}</pre>
    <textarea id="code_${p.id}" style="font-family:monospace;min-height:96px">${esc(p.last_submission||p.starter_code)}</textarea>
    <div class="between" style="margin-top:6px"><span class="muted">${esc(p.feedback)}</span><button class="primary" onclick="submitCode(${p.id})">运行检查</button></div></div>`).join('');
}
function copyCode(id){ navigator.clipboard && navigator.clipboard.writeText(document.getElementById('code_'+id).value); }
async function submitCode(id){ const code=document.getElementById('code_'+id).value; await api(`/api/v1/coding/${id}/submit`,'POST',{code}); loadCoding(); }

const pad = document.getElementById('pad'), ctx = pad.getContext('2d');
pad.onpointerdown = e=>{ drawing=true; const r=pad.getBoundingClientRect(); curPath=[[e.clientX-r.left,e.clientY-r.top]]; };
pad.onpointermove = e=>{ if(!drawing)return; const r=pad.getBoundingClientRect(); const pt=[e.clientX-r.left,e.clientY-r.top]; curPath.push(pt); ctx.strokeStyle='#38bdf8'; ctx.lineWidth=2; ctx.beginPath(); const prev=curPath[curPath.length-2]; ctx.moveTo(prev[0],prev[1]); ctx.lineTo(pt[0],pt[1]); ctx.stroke(); };
pad.onpointerup = ()=>{ if(drawing&&curPath.length>1) strokes.push(curPath); drawing=false; };
function clearPad(){ ctx.clearRect(0,0,pad.width,pad.height); strokes=[]; }
async function saveDrawing(){
  if(!activeSessionId) return;
  const d = strokes.map(s=>'M'+s.map(p=>p[0].toFixed(1)+' '+p[1].toFixed(1)).join(' L')).join(' ');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 240"><path d="${d}" fill="none" stroke="#38bdf8" stroke-width="2"/></svg>`;
  const title = document.getElementById('drawTitle').value.trim()||'推导草图';
  await api(`/api/v1/sessions/${activeSessionId}/drawings`,'POST',{title,svg_data:svg});
  if(document.getElementById('attachToTurn').checked){
    document.getElementById('thinkInput').value += `\n[附手绘草图：${title}]`;
  }
  clearPad(); loadDrawings();
}
async function loadDrawings(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/drawings`);
  document.getElementById('drawingList').innerHTML = list.map(x=>`<div class="card"><strong>${esc(x.title)}</strong><div style="margin-top:6px">${x.svg_data}</div></div>`).join('');
}

const imgPad = document.getElementById('imgPad'), ictx = imgPad.getContext('2d');
document.getElementById('imgUpload').onchange = e=>{
  const f = e.target.files[0]; if(!f) return;
  const rd = new FileReader();
  rd.onload = ()=>{ imgDataUrl = rd.result; const im = new Image(); im.onload=()=>{ ictx.clearRect(0,0,imgPad.width,imgPad.height); ictx.drawImage(im,0,0,imgPad.width,imgPad.height); }; im.src=imgDataUrl; };
  rd.readAsDataURL(f);
};
imgPad.onpointerdown = e=>{ imgDrawing=true; const r=imgPad.getBoundingClientRect(); imgCur=[[e.clientX-r.left,e.clientY-r.top]]; };
imgPad.onpointermove = e=>{ if(!imgDrawing)return; const r=imgPad.getBoundingClientRect(); const pt=[e.clientX-r.left,e.clientY-r.top]; imgCur.push(pt); ictx.strokeStyle='#f85149'; ictx.lineWidth=2.5; ictx.beginPath(); const prev=imgCur[imgCur.length-2]; ictx.moveTo(prev[0],prev[1]); ictx.lineTo(pt[0],pt[1]); ictx.stroke(); };
imgPad.onpointerup = ()=>{ if(imgDrawing&&imgCur.length>1) imgStrokes.push(imgCur); imgDrawing=false; };
async function saveAnnotatedImage(){
  if(!activeSessionId) return;
  const d = imgStrokes.map(s=>'M'+s.map(p=>p[0].toFixed(1)+' '+p[1].toFixed(1)).join(' L')).join(' ');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 240"><path d="${d}" fill="none" stroke="#f85149" stroke-width="2.5"/></svg>`;
  await api(`/api/v1/sessions/${activeSessionId}/images`,'POST',{title:'图片批注',image_data_url:imgDataUrl,annotation_svg:svg});
  imgStrokes=[]; loadImages();
}
async function loadImages(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/images`);
  document.getElementById('imageList').innerHTML = list.map(x=>`<div class="card"><strong>${esc(x.title)}</strong>${x.annotation_svg}</div>`).join('');
}

async function loadNote(){
  if(!activeSessionId) return;
  const n = await api(`/api/v1/sessions/${activeSessionId}/notes`);
  document.getElementById('noteTitle').value = n.title||'';
  document.getElementById('noteBody').value = n.markdown||'';
}
async function saveNote(){
  if(!activeSessionId) return;
  await api(`/api/v1/sessions/${activeSessionId}/notes`,'POST',{title:document.getElementById('noteTitle').value,markdown:document.getElementById('noteBody').value});
}
function exportNoteMd(){ downloadText((document.getElementById('noteTitle').value||'session-note')+'.md', document.getElementById('noteBody').value); }

async function loadSettings(){
  const s = await api('/api/v1/settings');
  document.body.className = s.theme.active_theme || 'obsidian_dark';
  document.documentElement.style.setProperty('--acc', s.theme.accent_hex || '#38bdf8');
  document.documentElement.style.setProperty('--fs', (13 * (s.theme.font_scale||1.0)).toFixed(1) + 'px');
  document.getElementById('setProvider').value = s.ai.provider;
  document.getElementById('setEnabled').value = String(s.ai.enabled);
  document.getElementById('setBaseUrl').value = s.ai.base_url||'';
  document.getElementById('setModel').value = s.ai.model||'';
  document.getElementById('setCliBin').value = s.ai.cli_binary||'claude';
  document.getElementById('setHeaders').value = s.ai.custom_headers_json||'{}';
  document.getElementById('setTheme').value = s.theme.active_theme||'obsidian_dark';
  document.getElementById('setAccent').value = s.theme.accent_hex||'#38bdf8';
  document.getElementById('setFontScale').value = s.theme.font_scale||1.0;
  document.getElementById('setSttEngine').value = s.stt.engine||'web_speech';
  document.getElementById('setSttUrl').value = s.stt.endpoint_url||'';
  document.getElementById('graphLayoutSel').value = s.graph_render.layout||'layered';
  document.getElementById('vaultStatus').textContent = `保险库后端：${s.vault_backend} · API Key 状态：${s.api_key_configured ? '已加密保存' : '未配置'}`;
  document.getElementById('providerHint').textContent = `当前引擎：${s.ai.enabled ? s.ai.provider + ' / ' + s.ai.model : '本地 0-Token 引擎'}`;
  document.getElementById('pluginList').innerHTML = s.plugins.map(p=>`<div class="between" style="padding:4px 0"><span>${esc(p.name)} <span class="muted">v${esc(p.version)}</span></span><input type="checkbox" style="width:auto" ${p.enabled?'checked':''} onchange="togglePlugin('${p.id}',this.checked)"/></div>`).join('');
  document.getElementById('promptList').innerHTML = s.prompts.map(pr=>`<div style="margin-bottom:8px"><div class="between"><strong>${esc(pr.title)}</strong><div class="row"><button onclick="resetPrompt('${pr.role_key}')">恢复默认</button><button onclick="savePrompt('${pr.role_key}')">保存</button></div></div><textarea id="pr_${pr.role_key}" style="min-height:54px;margin-top:4px">${esc(pr.content)}</textarea></div>`).join('');
  const c = await api('/api/v1/costs');
  document.getElementById('costTableWrap').innerHTML = `<table><tr><th>课程</th><th>阶段</th><th>Tokens</th><th>估算费用</th></tr>` + c.sessions.map(x=>`<tr><td>#${x.id} ${esc(x.title)}</td><td>${esc(x.phase)}</td><td>${x.total_tokens}</td><td>$${x.estimated_cost_usd.toFixed(4)}</td></tr>`).join('') + `</table>`;
}
function onProviderChange(){
  const p = document.getElementById('setProvider').value;
  if(p==='anthropic_claude'){ document.getElementById('setBaseUrl').value='https://api.anthropic.com/v1'; document.getElementById('setModel').value='claude-sonnet-4-20250514'; }
  if(p==='open_ai_compat'){ document.getElementById('setBaseUrl').value='https://api.openai.com/v1'; document.getElementById('setModel').value='gpt-4.1-mini'; }
  if(p==='google_gemini'){ document.getElementById('setBaseUrl').value='https://generativelanguage.googleapis.com/v1beta/openai'; document.getElementById('setModel').value='gemini-2.5-flash'; }
  if(p==='ollama_local'){ document.getElementById('setBaseUrl').value='http://127.0.0.1:11434/v1'; document.getElementById('setModel').value='qwen2.5:7b'; }
  if(p==='claude_code_cli'){ document.getElementById('setBaseUrl').value=''; document.getElementById('setCliBin').value='claude'; document.getElementById('setModel').value='sonnet'; }
}
async function saveProviderSettings(){
  await api('/api/v1/settings/providers','POST',{
    enabled: document.getElementById('setEnabled').value==='true',
    provider: document.getElementById('setProvider').value,
    base_url: document.getElementById('setBaseUrl').value.trim(),
    model: document.getElementById('setModel').value.trim(),
    cli_binary: document.getElementById('setCliBin').value.trim(),
    custom_headers_json: document.getElementById('setHeaders').value.trim()||'{}'
  });
  await loadSettings();
  document.getElementById('providerTestMsg').textContent='已保存 Provider 设置';
}
async function saveApiKey(){
  const k = document.getElementById('setApiKey').value.trim(); if(!k) return;
  const r = await api('/api/v1/settings/keys','POST',{api_key:k});
  document.getElementById('setApiKey').value='';
  document.getElementById('vaultStatus').textContent = r.message;
  await loadSettings();
}
async function testProvider(){ const r = await api('/api/v1/settings/test-provider','POST',{}); document.getElementById('providerTestMsg').textContent = r.message; }
async function discoverModels(){
  const r = await api('/api/v1/settings/discover-models','POST',{});
  if(r.models&&r.models.length){ document.getElementById('setModel').value=r.models[0]; document.getElementById('providerTestMsg').textContent=`发现 ${r.models.length} 个模型：${r.models.slice(0,4).join(', ')}`; }
}
async function saveAppearanceAndStt(){
  await api('/api/v1/settings','POST',{
    theme:{active_theme:document.getElementById('setTheme').value,accent_hex:document.getElementById('setAccent').value,font_scale:parseFloat(document.getElementById('setFontScale').value||'1')},
    stt:{engine:document.getElementById('setSttEngine').value,endpoint_url:document.getElementById('setSttUrl').value,model:'whisper-1',language:'zh-CN'}
  });
  await loadSettings();
}
async function togglePlugin(id,enabled){ await api(`/api/v1/plugins/${id}`,'POST',{enabled}); }
async function registerPlugin(){
  const id=document.getElementById('newPlugId').value.trim(), name=document.getElementById('newPlugName').value.trim();
  if(!id||!name) return;
  await api('/api/v1/plugins','POST',{id,name,description:'自定义扩展插件',version:'0.1.0'});
  document.getElementById('newPlugId').value=''; document.getElementById('newPlugName').value='';
  loadSettings();
}
async function savePrompt(key){ await api(`/api/v1/settings/prompts/${key}`,'POST',{content:document.getElementById('pr_'+key).value}); }
async function resetPrompt(key){ await api(`/api/v1/settings/prompts/${key}/reset`,'POST',{}); loadSettings(); }

let recog = null;
async function toggleDictation(){
  const eng = document.getElementById('setSttEngine').value;
  if(eng !== 'web_speech'){
    const r = await api('/api/v1/stt/transcribe','POST',{audio_base64:''});
    if(r.text) document.getElementById('thinkInput').value += r.text;
    else alert(r.error || r.note || '已调用后端 STT 转写接口');
    return;
  }
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if(!SR){ alert('浏览器不支持 Web Speech API，请在设置中心切换到 Whisper 或本地 STT'); return; }
  if(recog){ recog.stop(); recog=null; document.getElementById('sttBtn').textContent='语音听写 STT'; return; }
  recog = new SR(); recog.lang='zh-CN'; recog.continuous=true;
  recog.onresult = e=>{ const t = Array.from(e.results).map(r=>r[0].transcript).join(''); document.getElementById('thinkInput').value += t; };
  recog.start(); document.getElementById('sttBtn').textContent='停止听写...';
}

document.getElementById('globalSearch').addEventListener('keydown', async e=>{
  if(e.key==='Enter'){
    const hits = await api('/api/v1/search?q='+encodeURIComponent(e.target.value));
    document.getElementById('searchResults').innerHTML = hits.map(h=>`<div class="card"><span class="badge">${esc(h.kind)}</span> <strong>${esc(h.title)}</strong><div class="muted">${esc(h.snippet)}</div></div>`).join('') || '<div class="muted">无匹配结果</div>';
  }
});
document.addEventListener('keydown', e=>{
  const inField = e.target.tagName==='INPUT' || e.target.tagName==='TEXTAREA';
  if(e.key==='Escape'){ document.getElementById('shortcutsModal').classList.remove('open'); abortTurn(); }
  if(!inField && e.key==='/'){ e.preventDefault(); document.getElementById('globalSearch').focus(); }
  if(!inField && e.key==='?'){ e.preventDefault(); toggleShortcuts(); }
  if(!inField && e.key>='1' && e.key<='7'){ const tabs=document.querySelectorAll('.tab'); tabs[parseInt(e.key,10)-1]?.click(); }
  if((e.ctrlKey||e.metaKey) && e.key==='Enter'){ submitTurn(); }
});
function downloadText(name, txt){ const a=document.createElement('a'); a.href=URL.createObjectURL(new Blob([txt],{type:'text/markdown'})); a.download=name; a.click(); }
function esc(s){ return String(s||'').replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }
boot();
"##;
