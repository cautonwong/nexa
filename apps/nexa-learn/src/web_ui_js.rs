//! Client-side interaction engine for Nexa Learn's editorial study studio.
//! Features: localized phase/status labels, clickable step inspection, lightweight Markdown
//! prose renderer, single-editor coding workspace, provider-aware Settings visibility,
//! loading feedback on submission, interactive Command Palette navigation, and zero native dialogs.

pub const WEB_UI_JS: &str = r##"
const TOKEN = new URLSearchParams(location.search).get('token') || '';
let activeSessionId = null, activeSideThread = 'default', filterKind = '', selectedConfidence = 3;
let activeStepsCache = [], viewedStepIdx = -1;
let strokes = [], drawing = false, curPath = [], inkColor = '#e8e8e8', activeAbort = null;
let imgDataUrl = '', imgStrokes = [], imgDrawing = false, imgCur = [];
let flashcardsCache = [], cardIdx = 0, cardFlipped = false, modalHandler = null;

const PHASE_LABEL = {predict:'直觉预测', intuition:'概念建构', verify:'推导验证', transfer:'迁移应用'};
const STATUS_LABEL = {active:'进行中', verified:'已掌握', repairing:'修复中', pending:'待解锁'};
function phaseZh(p){ return PHASE_LABEL[p] || p; }
function statusZh(s){ return STATUS_LABEL[s] || s; }

function renderMd(raw){
  let s = esc(raw||'');
  s = s.replace(/```([\s\S]*?)```/g, (_,c)=>`<pre><code>${c.trim()}</code></pre>`);
  s = s.replace(/`([^`]+)`/g, '<code>$1</code>');
  s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  const lines = s.split('\n');
  let out = [], inUl = false;
  for(const ln of lines){
    if(ln.startsWith('- ')){
      if(!inUl){ out.push('<ul>'); inUl=true; }
      out.push(`<li>${ln.slice(2)}</li>`);
    }else{
      if(inUl){ out.push('</ul>'); inUl=false; }
      if(ln.trim()) out.push(`<p>${ln}</p>`);
    }
  }
  if(inUl) out.push('</ul>');
  return out.join('');
}

function toast(msg){
  const wrap = document.getElementById('toastWrap');
  const el = document.createElement('div');
  el.className = 'toast'; el.textContent = msg;
  wrap.appendChild(el);
  setTimeout(()=>{ el.style.opacity='0'; setTimeout(()=>el.remove(), 220); }, 2600);
}

async function api(path, method='GET', body=null, signal=null){
  const headers = {'Content-Type':'application/json'};
  if(TOKEN) headers['Authorization'] = 'Bearer ' + TOKEN;
  const r = await fetch(path, {method, headers, body: body?JSON.stringify(body):null, signal});
  if(!r.ok) throw new Error(await r.text());
  const ct = r.headers.get('content-type') || '';
  return ct.includes('application/json') ? r.json() : r.text();
}

function switchView(name){
  document.querySelectorAll('.tab').forEach(b=>b.classList.toggle('active', b.dataset.view===name));
  document.querySelectorAll('.view').forEach(v=>v.classList.toggle('active', v.id==='view-'+name));
  if(name==='graph') reloadGraph();
  if(name==='flashcards') loadFlashcards();
  if(name==='coding') loadCoding();
  if(name==='drawing'){ loadDrawings(); loadImages(); }
  if(name==='notes') loadNote();
  if(name==='settings') loadSettings();
}
document.querySelectorAll('.tab').forEach(btn=>btn.onclick=()=>switchView(btn.dataset.view));

document.querySelectorAll('.snav-btn').forEach(btn=>btn.onclick=()=>{
  document.querySelectorAll('.snav-btn').forEach(b=>b.classList.remove('active'));
  document.querySelectorAll('.spane').forEach(p=>p.classList.remove('active'));
  btn.classList.add('active');
  document.getElementById('spane-'+btn.dataset.spane).classList.add('active');
});

document.querySelectorAll('.conf-pill').forEach(p=>p.onclick=()=>{
  document.querySelectorAll('.conf-pill').forEach(x=>x.classList.remove('active'));
  p.classList.add('active');
  selectedConfidence = parseInt(p.dataset.c, 10);
});

function toggleSideDrawer(){ document.getElementById('appMain').classList.toggle('side-collapsed'); }
function toggleFilesPanel(){ const el=document.getElementById('filesPanel'); el.style.display = el.style.display==='none'?'block':'none'; }
function closeModals(){ document.querySelectorAll('.modal-bg').forEach(m=>m.classList.remove('open')); }
function toggleShortcuts(){ const m=document.getElementById('shortcutsModal'); const open=m.classList.contains('open'); closeModals(); if(!open) m.classList.add('open'); }
function openCmdPalette(){ closeModals(); document.getElementById('cmdModal').classList.add('open'); const i=document.getElementById('cmdInput'); i.value=''; i.focus(); runCmdSearch(''); }

function openActionModal(title, placeholder, defaultVal, onConfirm){
  closeModals();
  document.getElementById('actionModalTitle').textContent = title;
  const inp = document.getElementById('actionModalInput');
  inp.placeholder = placeholder; inp.value = defaultVal||'';
  modalHandler = onConfirm;
  document.getElementById('actionModal').classList.add('open');
  inp.focus(); inp.select();
}
async function confirmActionModal(){
  const v = document.getElementById('actionModalInput').value.trim();
  const fn = modalHandler; closeModals();
  if(v && fn) await fn(v);
}
function openNewLessonModal(){
  openActionModal('新建学习课程', '输入你想攻克的硬核学习目标...', '理解卡尔曼滤波如何融合预测与观测不确定性', async goal=>{
    const r = await api('/api/v1/sessions','POST',{goal});
    activeSessionId = r.session_id; viewedStepIdx = -1;
    toast('已生成 4 阶段学习路径');
    await loadSessions(); await loadSessionDetail(activeSessionId);
  });
}
function openSteerModal(){
  if(!activeSessionId) return;
  openActionModal('纠偏指令（Steer）', '例如：跳过抽象推导，直接给一个嵌入式工程反例', '', async instruction=>{
    await api(`/api/v1/sessions/${activeSessionId}/steer`,'POST',{instruction});
    toast('纠偏指令已生效');
    await loadSessionDetail(activeSessionId);
  });
}
function openNewThreadModal(){
  if(!activeSessionId) return;
  openActionModal('新建侧边追问支线', '输入支线锚定主题...', '边界反例追问', async anchor_label=>{
    const r = await api(`/api/v1/sessions/${activeSessionId}/side-threads`,'POST',{anchor_label});
    activeSideThread = r.thread_id;
    toast('已创建支线：' + anchor_label);
    loadSideThreads();
  });
}

async function boot(){ await loadSettings(); await loadSessions(); }

async function loadSessions(){
  const data = await api('/api/v1/sessions' + (filterKind ? '?kind='+filterKind : ''));
  const a = data.analytics;
  document.getElementById('costPill').innerHTML = `<span>${a.total_propositions} 命题</span><span>${a.total_tokens} tok · $${a.estimated_cost_usd.toFixed(4)}</span>`;
  const wrap = document.getElementById('sessionList'); wrap.innerHTML = '';
  data.sessions.forEach(s=>{
    const el = document.createElement('div');
    el.className = 'sess-item' + (s.id===activeSessionId?' active':'');
    el.innerHTML = `<div class="sess-title">${esc(s.title)}</div>
      <div class="sess-sub"><span>${esc(phaseZh(s.phase))}</span><span>${s.mastery_pct}% · ${s.verified_steps}/${s.step_count}</span></div>
      <div class="mini-bar"><span style="width:${s.mastery_pct}%"></span></div>`;
    el.onclick = ()=>{ activeSessionId = s.id; viewedStepIdx = -1; loadSessionDetail(s.id); loadSessions(); };
    wrap.appendChild(el);
  });
  if(!activeSessionId && data.sessions.length){ activeSessionId = data.sessions[0].id; loadSessionDetail(activeSessionId); }
}

function renderStepTrackAndSheet(){
  const stp = document.getElementById('stepper'); stp.innerHTML='';
  const defaultIdx = Math.max(0, activeStepsCache.findIndex(x=>x.status==='active'||x.status==='repairing'));
  const curIdx = (viewedStepIdx >= 0 && viewedStepIdx < activeStepsCache.length) ? viewedStepIdx : defaultIdx;
  activeStepsCache.forEach((st, idx)=>{
    const b = document.createElement('button');
    b.className = 'step-node ' + st.status + (idx===curIdx ? ' selected' : '');
    b.innerHTML = `<div class="step-head"><span class="step-head-l"><span class="dot ${st.status}"></span><span>${esc(phaseZh(st.phase))}</span></span><span>${esc(statusZh(st.status))}</span></div><div class="step-caption">${esc(st.title)}</div>`;
    b.onclick = ()=>{ viewedStepIdx = idx; renderStepTrackAndSheet(); };
    stp.appendChild(b);
  });
  const step = activeStepsCache[curIdx];
  document.getElementById('activeStepCard').innerHTML = step ? `
    <div class="between"><h2 style="font-size:18px">${esc(step.title)}</h2><span class="muted">${esc(phaseZh(step.phase))} · ${esc(statusZh(step.status))}</span></div>
    <div class="callout"><div class="callout-label">先预测再看结论</div><div class="md-prose">${renderMd(step.prediction_prompt)}</div></div>
    <div class="check-box"><strong style="color:var(--fg)">检验问题：</strong>${renderMd(step.check_question)}</div>` : '<div class="muted">暂无步骤</div>';
}

async function loadSessionDetail(id){
  const d = await api(`/api/v1/sessions/${id}`);
  document.getElementById('sessTitle').textContent = d.session.title;
  document.getElementById('sessGoal').textContent = `${d.session.goal} · 掌握度 ${d.session.mastery_pct}%`;
  activeStepsCache = d.steps || [];
  renderStepTrackAndSheet();
  document.getElementById('turnHistory').innerHTML = d.turns.map(t=>`
    <div class="turn-item">
      <div class="turn-meta"><span>思考轮次 · 置信度 ${t.confidence}/5</span><span>${t.repaired_misconception?'触发概念修复':'验证通过'} · ${t.tokens_used} tok</span></div>
      <div class="turn-user md-prose">${renderMd(t.thinking_out_loud)}</div>
      <div class="turn-ai md-prose">${renderMd(t.ai_feedback)}</div>
    </div>`).join('');
  const qCount = d.side_questions.length;
  document.getElementById('sideToggleBtn').textContent = qCount ? `侧边追问 (${qCount})` : '侧边追问';
  document.getElementById('sideQList').innerHTML = qCount ? d.side_questions.map(q=>`
    <div style="padding:12px 0;border-bottom:1px solid var(--line)">
      <div style="font-weight:600;margin-bottom:6px">${esc(q.question)}</div>
      <div class="md-prose" style="font-size:13.5px;color:var(--fg-soft)">${renderMd(q.answer)}</div>
    </div>`).join('') : '<div class="muted">暂无侧边追问，随时在下方输入疑问。</div>';
  loadSideThreads();
}

async function loadPlanTree(){
  if(!activeSessionId) return;
  const card = document.getElementById('planTreeCard');
  if(card.style.display==='block'){ card.style.display='none'; return; }
  const pt = await api(`/api/v1/sessions/${activeSessionId}/plan-tree`);
  card.style.display = 'block';
  card.innerHTML = `<div class="between"><strong>计划树与 Mermaid 大纲</strong><button class="ghost" onclick="document.getElementById('planTreeCard').style.display='none'">收起</button></div><pre class="code">${esc(pt.mermaid)}</pre>`;
}
async function loadDemo(){
  if(!activeSessionId) return;
  document.getElementById('demoCard').style.display = 'block';
  const freq = parseFloat(document.getElementById('demoFreq').value||'2');
  const gain = parseFloat(document.getElementById('demoGain').value||'1');
  document.getElementById('demoVal').textContent = `f=${freq} Hz · |H|=${gain}`;
  const r = await api(`/api/v1/sessions/${activeSessionId}/demo`,'POST',{freq,gain});
  document.getElementById('demoSvgWrap').innerHTML = r.svg;
}

function setFilter(k, btn){
  filterKind=k;
  document.querySelectorAll('#filterSeg button').forEach(b=>b.classList.remove('active'));
  if(btn) btn.classList.add('active');
  loadSessions();
}
async function genPractice(){
  const r = await api('/api/v1/practice/generate','POST',{});
  activeSessionId = r.session_id; viewedStepIdx = -1;
  toast('已基于知识图谱生成无标签迁移题');
  await loadSessions(); await loadSessionDetail(activeSessionId);
}
async function submitTurn(){
  if(!activeSessionId) return;
  const thinking = document.getElementById('thinkInput').value.trim();
  if(!thinking){ toast('请先写下你的推导或直觉预测'); return; }
  activeAbort = new AbortController();
  const subBtn = document.getElementById('submitTurnBtn');
  subBtn.disabled = true; subBtn.textContent = '验证中...';
  document.getElementById('abortBtn').style.display='inline-block';
  const path = document.getElementById('filePathInput').value.trim();
  try{
    const res = await api(`/api/v1/sessions/${activeSessionId}/turn`,'POST',{thinking_out_loud:thinking,confidence:selectedConfidence,attached_paths:path?[path]:[]},activeAbort.signal);
    document.getElementById('thinkInput').value='';
    toast(res.needs_repair ? '置信度偏低或存疑：已触发概念修复' : '验证通过，已写入知识图谱');
    await loadSessions(); await loadSessionDetail(activeSessionId);
  }catch(e){ if(e.name!=='AbortError') toast(e.message); }
  finally{ activeAbort = null; subBtn.disabled = false; subBtn.textContent = '提交思考 ⌘↵'; document.getElementById('abortBtn').style.display='none'; }
}
async function abortTurn(){
  if(activeAbort) activeAbort.abort();
  if(activeSessionId) await api(`/api/v1/sessions/${activeSessionId}/abort`,'POST',{});
  toast('已中止当前请求');
}
async function exportSessionMd(){
  if(!activeSessionId) return;
  const md = await api(`/api/v1/sessions/${activeSessionId}/markdown`);
  downloadText(`nexa-learn-session-${activeSessionId}.md`, md);
  toast('已导出课程 Markdown');
}

async function loadSideThreads(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/side-threads`);
  document.getElementById('sideThreadBar').innerHTML = list.map(t=>`<button class="${t.id===activeSideThread?'primary':'ghost'}" style="padding:4px 8px;font-size:12px" onclick="selectSideThread('${t.id}')">${esc(t.anchor_label)}${t.stopped?' · 已停':''}</button>`).join('');
  if(list.length){
    const cur = list.find(x=>x.id===activeSideThread) || list[0];
    activeSideThread = cur.id;
    const pct = Math.min(100, Math.round((cur.used_tokens / Math.max(1,cur.budget_tokens))*100));
    document.getElementById('sideBudgetWrap').innerHTML = `上下文预算 ${cur.used_tokens}/${cur.budget_tokens} tok<div class="bar-bg"><div class="bar-fg" style="width:${pct}%"></div></div>`;
  } else {
    document.getElementById('sideBudgetWrap').textContent = '默认支线 · 预算 0/4000 tok';
  }
}
function selectSideThread(tid){ activeSideThread=tid; loadSideThreads(); }
async function stopSideThread(){
  if(!activeSessionId || !activeSideThread) return;
  await api(`/api/v1/sessions/${activeSessionId}/side-chats/${activeSideThread}/stop`,'POST',{});
  toast('已停止该支线'); loadSideThreads();
}
async function askSide(){
  if(!activeSessionId) return;
  const q = document.getElementById('sideQInput').value.trim(); if(!q) return;
  await api(`/api/v1/sessions/${activeSessionId}/side-questions`,'POST',{question:q,thread_id:activeSideThread});
  document.getElementById('sideQInput').value='';
  await loadSessionDetail(activeSessionId);
}

async function inspectFile(){
  const p = document.getElementById('filePathInput').value.trim(); if(!p) return;
  const mode = document.getElementById('fileModeSel').value, q = document.getElementById('fileQueryInput').value.trim();
  try{
    const r = await api('/api/v1/files/inspect','POST',{path:p,mode,query:q});
    if(r.kind==='find') document.getElementById('filePreview').textContent = `找到 ${r.matches.length} 项：\n` + r.matches.slice(0,12).join('\n');
    else if(r.kind==='pdf') document.getElementById('filePreview').textContent = `PDF (${r.pages} 页)：` + (r.preview||'').slice(0,260);
    else if(r.kind==='dir') document.getElementById('filePreview').textContent = `目录 ${r.entries.length} 项：` + r.entries.slice(0,10).map(e=>e.name).join(', ');
    else document.getElementById('filePreview').textContent = (r.grep_matches&&r.grep_matches.length ? r.grep_matches.join('\n') : (r.preview||'').slice(0,260));
  }catch(e){ toast(e.message); }
}

async function reloadGraph(){
  const svg = await api('/graph.svg');
  const wrap = document.getElementById('graphSvgWrap'); wrap.innerHTML = svg;
  bindGraphDrag(wrap.querySelector('svg'));
  const g = await api('/api/v1/graph');
  document.getElementById('nodeList').innerHTML = g.nodes.map(n=>`<div class="between" style="padding:9px 0;border-bottom:1px solid var(--line)"><span><span class="muted">P#${n.id} · ${esc(n.domain)}</span> &nbsp;${esc(n.claim)}</span><button class="danger" onclick="delNode(${n.id})">删除</button></div>`).join('');
  document.getElementById('folderList').innerHTML = (g.folders||[]).map(f=>`<div style="padding:4px 0">${esc(f.name)} · ${esc(f.root_path)}（${f.imported_count} 命题 · 覆盖 ${f.coverage_pct}%）</div>`).join('');
}
function bindGraphDrag(svg){
  if(!svg) return;
  let dragG=null, dragId=null, ox=0, oy=0;
  svg.querySelectorAll('g').forEach(g=>{
    const txt = g.querySelector('text'); const m = txt && txt.textContent.match(/P#(\d+)/);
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
      toast(`已保存节点 P#${dragId} 坐标`); reloadGraph();
    };
  });
}
async function delNode(id){ await api(`/api/v1/graph/nodes/${id}`,'DELETE'); toast('已删除节点'); reloadGraph(); }
async function importNotes(){
  const domain = document.getElementById('mdDomain').value.trim()||'notes', markdown = document.getElementById('mdInput').value;
  const r = await api('/api/v1/graph/import','POST',{domain,markdown});
  document.getElementById('mdInput').value=''; toast(`已导入 ${r.imported} 条命题`); reloadGraph(); loadSessions();
}
async function importFolder(){
  const name = document.getElementById('folderName').value.trim()||'local-docs', root_path = document.getElementById('folderPath').value.trim();
  if(!root_path) return;
  const r = await api('/api/v1/graph/sources','POST',{name,root_path});
  toast(`已从来源抽取 ${r.imported} 条命题`); reloadGraph();
}
async function saveGraphSettings(){
  await api('/api/v1/graph/render-settings','POST',{layout:document.getElementById('graphLayoutSel').value,show_edge_labels:true,show_confidence_rings:true,cluster_by_domain:true});
  reloadGraph();
}

async function loadFlashcards(){
  flashcardsCache = await api('/api/v1/flashcards');
  cardIdx = Math.min(cardIdx, Math.max(0, flashcardsCache.length-1));
  cardFlipped = false; renderFlashcardStage();
}
function renderFlashcardStage(){
  const stage = document.getElementById('flashcardStage');
  document.getElementById('flashCounter').textContent = `共 ${flashcardsCache.length} 张 · 当前 ${flashcardsCache.length?cardIdx+1:0}/${flashcardsCache.length} · Space 翻面 · 1-4 评分`;
  if(!flashcardsCache.length){ stage.innerHTML='<div class="panel-block muted">暂无闪卡，点击右上角从知识图谱生成。</div>'; return; }
  const c = flashcardsCache[cardIdx];
  stage.innerHTML = `<div class="flash-stage" onclick="flipCard()">
    <div><div class="muted" style="margin-bottom:10px">间隔 ${c.interval_days} 天 · 难度因子 ${c.ease_factor.toFixed(2)}</div>
    <div class="flash-q">${esc(c.front)}</div>
    ${cardFlipped ? `<div class="flash-a md-prose">${renderMd(c.back)}</div>` : `<div class="muted" style="margin-top:28px">点击卡片或按 Space 查看答案</div>`}</div>
    <div class="row" style="margin-top:24px" onclick="event.stopPropagation()">
      <button onclick="reviewCard(${c.id},'again')">1 · 重来</button>
      <button onclick="reviewCard(${c.id},'hard')">2 · 困难</button>
      <button class="primary" onclick="reviewCard(${c.id},'good')">3 · 掌握</button>
      <button onclick="reviewCard(${c.id},'easy')">4 · 轻松</button>
    </div></div>`;
}
function flipCard(){ cardFlipped = !cardFlipped; renderFlashcardStage(); }
async function reviewCard(id,rating){
  await api(`/api/v1/flashcards/${id}/review`,'POST',{rating});
  cardIdx = (cardIdx + 1) % Math.max(1, flashcardsCache.length);
  toast('已更新 SM-2 复习计划'); loadFlashcards();
}
async function genFlashcards(){ const r = await api('/api/v1/flashcards/generate','POST',{}); toast(`已生成 ${r.added} 张新闪卡`); loadFlashcards(); }

async function loadCoding(){
  const list = await api('/api/v1/coding');
  document.getElementById('codingList').innerHTML = list.map(p=>`
    <div class="panel-block">
      <div class="between" style="margin-bottom:6px"><strong>${esc(p.title)}</strong><span class="muted" style="color:${p.passed?'var(--ok)':'var(--muted)'}">${p.passed?'已通过':'待提交'}</span></div>
      <div class="muted" style="margin-bottom:8px">${esc(p.prompt)}</div>
      <div class="code-editor-wrap">
        <div class="code-editor-bar"><span>${esc(p.language)}</span><div class="row"><button class="ghost" style="padding:4px 8px" onclick="copyCode(${p.id})">复制代码</button><button class="primary" style="padding:5px 10px" onclick="submitCode(${p.id})">运行检查</button></div></div>
        <textarea id="code_${p.id}">${esc(p.last_submission||p.starter_code)}</textarea>
      </div>
      <div class="muted" style="margin-top:8px">${esc(p.feedback)}</div>
    </div>`).join('');
}
function copyCode(id){ navigator.clipboard && navigator.clipboard.writeText(document.getElementById('code_'+id).value); toast('已复制到剪贴板'); }
async function submitCode(id){
  const r = await api(`/api/v1/coding/${id}/submit`,'POST',{code:document.getElementById('code_'+id).value});
  toast(r.passed ? '代码检查全部通过' : '存在缺失要点，请查看反馈'); loadCoding();
}

const pad = document.getElementById('pad'), ctx = pad.getContext('2d');
function setInk(c, btn){ inkColor=c; document.querySelectorAll('.swatch').forEach(b=>b.classList.remove('active')); btn.classList.add('active'); }
function redrawPad(){
  ctx.clearRect(0,0,pad.width,pad.height);
  strokes.forEach(st=>{
    ctx.strokeStyle=st.c; ctx.lineWidth=st.w; ctx.lineCap='round'; ctx.beginPath();
    st.pts.forEach((p,i)=>i?ctx.lineTo(p[0],p[1]):ctx.moveTo(p[0],p[1])); ctx.stroke();
  });
}
pad.onpointerdown = e=>{ drawing=true; const r=pad.getBoundingClientRect(); const sx=pad.width/r.width, sy=pad.height/r.height; curPath={c:inkColor,w:parseInt(document.getElementById('brushWidth').value,10),pts:[[(e.clientX-r.left)*sx,(e.clientY-r.top)*sy]]}; };
pad.onpointermove = e=>{ if(!drawing)return; const r=pad.getBoundingClientRect(); const sx=pad.width/r.width, sy=pad.height/r.height; curPath.pts.push([(e.clientX-r.left)*sx,(e.clientY-r.top)*sy]); strokes.push(curPath); redrawPad(); strokes.pop(); };
pad.onpointerup = ()=>{ if(drawing&&curPath.pts.length>1) strokes.push(curPath); drawing=false; redrawPad(); };
function undoPad(){ strokes.pop(); redrawPad(); }
function clearPad(){ strokes=[]; redrawPad(); }
async function saveDrawing(){
  if(!activeSessionId) return;
  const paths = strokes.map(s=>`<path d="M${s.pts.map(p=>p[0].toFixed(1)+' '+p[1].toFixed(1)).join(' L')}" fill="none" stroke="${s.c}" stroke-width="${s.w}" stroke-linecap="round"/>`).join('');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 880 260">${paths}</svg>`;
  const title = document.getElementById('drawTitle').value.trim()||'推导草图';
  await api(`/api/v1/sessions/${activeSessionId}/drawings`,'POST',{title,svg_data:svg});
  if(document.getElementById('attachToTurn').checked) document.getElementById('thinkInput').value += `\n[附手绘草图：${title}]`;
  clearPad(); toast('草图已保存'); loadDrawings();
}
async function loadDrawings(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/drawings`);
  document.getElementById('drawingList').innerHTML = list.map(x=>`<div class="panel-block"><strong>${esc(x.title)}</strong><div style="margin-top:8px">${x.svg_data}</div></div>`).join('');
}

const imgPad = document.getElementById('imgPad'), ictx = imgPad.getContext('2d');
document.getElementById('imgUpload').onchange = e=>{
  const f = e.target.files[0]; if(!f) return;
  const rd = new FileReader();
  rd.onload = ()=>{ imgDataUrl = rd.result; const im = new Image(); im.onload=()=>{ ictx.clearRect(0,0,imgPad.width,imgPad.height); ictx.drawImage(im,0,0,imgPad.width,imgPad.height); }; im.src=imgDataUrl; };
  rd.readAsDataURL(f);
};
imgPad.onpointerdown = e=>{ imgDrawing=true; const r=imgPad.getBoundingClientRect(); imgCur=[[(e.clientX-r.left)*(imgPad.width/r.width),(e.clientY-r.top)*(imgPad.height/r.height)]]; };
imgPad.onpointermove = e=>{ if(!imgDrawing)return; const r=imgPad.getBoundingClientRect(); const pt=[(e.clientX-r.left)*(imgPad.width/r.width),(e.clientY-r.top)*(imgPad.height/r.height)]; imgCur.push(pt); ictx.strokeStyle='#ef4444'; ictx.lineWidth=2.5; ictx.beginPath(); const prev=imgCur[imgCur.length-2]; ictx.moveTo(prev[0],prev[1]); ictx.lineTo(pt[0],pt[1]); ictx.stroke(); };
imgPad.onpointerup = ()=>{ if(imgDrawing&&imgCur.length>1) imgStrokes.push(imgCur); imgDrawing=false; };
async function saveAnnotatedImage(){
  if(!activeSessionId) return;
  const d = imgStrokes.map(s=>'M'+s.map(p=>p[0].toFixed(1)+' '+p[1].toFixed(1)).join(' L')).join(' ');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 880 240"><path d="${d}" fill="none" stroke="#ef4444" stroke-width="2.5"/></svg>`;
  await api(`/api/v1/sessions/${activeSessionId}/images`,'POST',{title:'图片批注',image_data_url:imgDataUrl,annotation_svg:svg});
  imgStrokes=[]; toast('已保存图片批注'); loadImages();
}
async function loadImages(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/images`);
  document.getElementById('imageList').innerHTML = list.map(x=>`<div style="padding:8px 0;border-top:1px solid var(--line)"><strong>${esc(x.title)}</strong>${x.annotation_svg}</div>`).join('');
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
  toast('随堂笔记已保存');
}
function exportNoteMd(){ downloadText((document.getElementById('noteTitle').value||'session-note')+'.md', document.getElementById('noteBody').value); toast('已导出笔记 .md'); }

function syncProviderFields(){
  const p = document.getElementById('setProvider').value;
  const isLocal = p === 'local_zero_token';
  const isCli = p === 'claude_code_cli';
  const isOllama = p === 'ollama_local';
  document.getElementById('fieldBaseUrl').classList.toggle('hidden', isLocal || isCli);
  document.getElementById('fieldModel').classList.toggle('hidden', isLocal);
  document.getElementById('fieldCliBin').classList.toggle('hidden', !isCli);
  document.getElementById('fieldHeaders').classList.toggle('hidden', isLocal || isCli || isOllama);
  document.getElementById('vaultSection').classList.toggle('hidden', isLocal || isCli || isOllama);
  document.getElementById('btnDiscoverModels').classList.toggle('hidden', isLocal || isCli);
}

async function loadSettings(){
  const s = await api('/api/v1/settings');
  document.body.className = s.theme.active_theme || 'obsidian_dark';
  if(s.theme.active_theme === 'paper_light' && inkColor === '#e8e8e8') inkColor = '#171716';
  if(s.theme.accent_hex && s.theme.accent_hex !== '#38bdf8') document.documentElement.style.setProperty('--acc', s.theme.accent_hex);
  document.documentElement.style.setProperty('--fs', (14 * (s.theme.font_scale||1.0)).toFixed(1) + 'px');
  document.getElementById('setProvider').value = s.ai.provider;
  document.getElementById('setEnabled').value = String(s.ai.enabled);
  document.getElementById('setBaseUrl').value = s.ai.base_url||'';
  document.getElementById('setModel').value = s.ai.model||'';
  document.getElementById('setCliBin').value = s.ai.cli_binary||'claude';
  document.getElementById('setHeaders').value = s.ai.custom_headers_json||'{}';
  syncProviderFields();
  document.getElementById('setTheme').value = s.theme.active_theme||'obsidian_dark';
  document.getElementById('setAccent').value = s.theme.accent_hex||'#e8e8e8';
  document.getElementById('setFontScale').value = s.theme.font_scale||1.0;
  document.getElementById('setSttEngine').value = s.stt.engine||'web_speech';
  document.getElementById('setSttUrl').value = s.stt.endpoint_url||'';
  document.getElementById('graphLayoutSel').value = s.graph_render.layout||'layered';
  document.getElementById('vaultStatus').textContent = `保险库后端：${s.vault_backend} · API Key：${s.api_key_configured ? '已加密保存' : '未配置'}`;
  document.getElementById('providerHint').textContent = s.ai.enabled ? `${s.ai.provider} · ${s.ai.model}` : '本地 0-Token';
  document.getElementById('pluginList').innerHTML = s.plugins.map(p=>`<div class="between" style="padding:10px 0;border-bottom:1px solid var(--line)"><div><strong>${esc(p.name)}</strong><div class="muted">${esc(p.description)} · v${esc(p.version)}</div></div><input type="checkbox" style="width:auto" ${p.enabled?'checked':''} onchange="togglePlugin('${p.id}',this.checked)"/></div>`).join('');
  document.getElementById('promptList').innerHTML = s.prompts.map(pr=>`<div style="margin-bottom:16px"><div class="between" style="margin-bottom:6px"><strong>${esc(pr.title)}</strong><div class="row"><button class="ghost" onclick="resetPrompt('${pr.role_key}')">恢复默认</button><button onclick="savePrompt('${pr.role_key}')">保存</button></div></div><textarea id="pr_${pr.role_key}" style="min-height:68px">${esc(pr.content)}</textarea></div>`).join('');
  const c = await api('/api/v1/costs');
  document.getElementById('costTableWrap').innerHTML = `<table><tr><th>课程</th><th>阶段</th><th>Tokens</th><th>估算费用</th></tr>` + c.sessions.map(x=>`<tr><td>${esc(x.title)}</td><td class="muted">${esc(phaseZh(x.phase))}</td><td>${x.total_tokens}</td><td>$${x.estimated_cost_usd.toFixed(4)}</td></tr>`).join('') + `</table>`;
}
function onProviderChange(){
  const p = document.getElementById('setProvider').value;
  if(p==='anthropic_claude'){ document.getElementById('setBaseUrl').value='https://api.anthropic.com/v1'; document.getElementById('setModel').value='claude-sonnet-4-20250514'; }
  if(p==='open_ai_compat'){ document.getElementById('setBaseUrl').value='https://api.openai.com/v1'; document.getElementById('setModel').value='gpt-4.1-mini'; }
  if(p==='google_gemini'){ document.getElementById('setBaseUrl').value='https://generativelanguage.googleapis.com/v1beta/openai'; document.getElementById('setModel').value='gemini-2.5-flash'; }
  if(p==='ollama_local'){ document.getElementById('setBaseUrl').value='http://127.0.0.1:11434/v1'; document.getElementById('setModel').value='qwen2.5:7b'; }
  if(p==='claude_code_cli'){ document.getElementById('setBaseUrl').value=''; document.getElementById('setCliBin').value='claude'; document.getElementById('setModel').value='sonnet'; }
  syncProviderFields();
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
  await loadSettings(); toast('已保存 Provider 设置');
}
async function saveApiKey(){
  const k = document.getElementById('setApiKey').value.trim(); if(!k) return;
  const r = await api('/api/v1/settings/keys','POST',{api_key:k});
  document.getElementById('setApiKey').value=''; toast(r.message); await loadSettings();
}
async function testProvider(){ const r = await api('/api/v1/settings/test-provider','POST',{}); document.getElementById('providerTestMsg').textContent = r.message; toast(r.message); }
async function discoverModels(){
  const r = await api('/api/v1/settings/discover-models','POST',{});
  if(r.models&&r.models.length){ document.getElementById('setModel').value=r.models[0]; toast(`发现 ${r.models.length} 个模型`); }
}
async function saveAppearanceAndStt(){
  await api('/api/v1/settings','POST',{
    theme:{active_theme:document.getElementById('setTheme').value,accent_hex:document.getElementById('setAccent').value,font_scale:parseFloat(document.getElementById('setFontScale').value||'1')},
    stt:{engine:document.getElementById('setSttEngine').value,endpoint_url:document.getElementById('setSttUrl').value,model:'whisper-1',language:'zh-CN'}
  });
  await loadSettings(); toast('已保存外观与语音配置');
}
async function togglePlugin(id,enabled){ await api(`/api/v1/plugins/${id}`,'POST',{enabled}); toast('已更新插件状态'); }
async function registerPlugin(){
  const id=document.getElementById('newPlugId').value.trim(), name=document.getElementById('newPlugName').value.trim();
  if(!id||!name) return;
  await api('/api/v1/plugins','POST',{id,name,description:'自定义扩展插件',version:'0.1.0'});
  document.getElementById('newPlugId').value=''; document.getElementById('newPlugName').value='';
  toast('已注册插件：' + name); loadSettings();
}
async function savePrompt(key){ await api(`/api/v1/settings/prompts/${key}`,'POST',{content:document.getElementById('pr_'+key).value}); toast('提示词已保存'); }
async function resetPrompt(key){ await api(`/api/v1/settings/prompts/${key}/reset`,'POST',{}); toast('已恢复默认提示词'); loadSettings(); }

let recog = null;
async function toggleDictation(){
  const eng = document.getElementById('setSttEngine').value;
  if(eng !== 'web_speech'){
    const r = await api('/api/v1/stt/transcribe','POST',{audio_base64:''});
    if(r.text) document.getElementById('thinkInput').value += r.text;
    else toast(r.error || r.note || '已调用后端 STT 接口');
    return;
  }
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if(!SR){ toast('浏览器不支持 Web Speech，可在设置中切换 Whisper 或本地 STT'); return; }
  if(recog){ recog.stop(); recog=null; document.getElementById('sttBtn').textContent='语音'; return; }
  recog = new SR(); recog.lang='zh-CN'; recog.continuous=true;
  recog.onresult = e=>{ document.getElementById('thinkInput').value += Array.from(e.results).map(r=>r[0].transcript).join(''); };
  recog.start(); document.getElementById('sttBtn').textContent='听写中...';
}

function jumpSearchHit(kind){
  closeModals();
  if(kind==='命题' || kind==='node') switchView('graph');
  else if(kind==='随堂笔记' || kind==='note') switchView('notes');
  else switchView('learn');
}
async function runCmdSearch(q){
  const wrap = document.getElementById('cmdResults');
  if(!q.trim()){ wrap.innerHTML='<div class="muted" style="padding:10px">输入关键词搜索课程、命题、对话正文、侧边追问或随堂笔记...</div>'; return; }
  const hits = await api('/api/v1/search?q='+encodeURIComponent(q));
  wrap.innerHTML = hits.length ? hits.map(h=>`<div class="cmd-hit" onclick="jumpSearchHit('${esc(h.kind)}')"><div><strong>${esc(h.title)}</strong><div class="muted">${esc(h.snippet).slice(0,80)}</div></div><span class="muted">${esc(h.kind)}</span></div>`).join('') : '<div class="muted" style="padding:10px">无匹配结果</div>';
}
document.getElementById('cmdInput').addEventListener('input', e=>runCmdSearch(e.target.value));
document.getElementById('actionModalInput').addEventListener('keydown', e=>{ if(e.key==='Enter') confirmActionModal(); });

document.addEventListener('keydown', e=>{
  const inField = e.target.tagName==='INPUT' || e.target.tagName==='TEXTAREA';
  if((e.metaKey||e.ctrlKey) && e.key.toLowerCase()==='k'){ e.preventDefault(); openCmdPalette(); return; }
  if(e.key==='Escape'){ closeModals(); return; }
  if(!inField && e.key==='/'){ e.preventDefault(); openCmdPalette(); return; }
  if(!inField && e.key==='?'){ e.preventDefault(); toggleShortcuts(); return; }
  if(!inField && document.getElementById('view-flashcards').classList.contains('active')){
    if(e.key===' '){ e.preventDefault(); flipCard(); return; }
    const map={'1':'again','2':'hard','3':'good','4':'easy'};
    if(map[e.key] && flashcardsCache[cardIdx]){ reviewCard(flashcardsCache[cardIdx].id, map[e.key]); return; }
  }
  if(!inField && e.key>='1' && e.key<='7'){ document.querySelectorAll('.tab')[parseInt(e.key,10)-1]?.click(); }
  if((e.ctrlKey||e.metaKey) && e.key==='Enter'){ submitTurn(); }
});
function downloadText(name, txt){ const a=document.createElement('a'); a.href=URL.createObjectURL(new Blob([txt],{type:'text/markdown'})); a.download=name; a.click(); }
function esc(s){ return String(s||'').replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }
boot();
"##;
