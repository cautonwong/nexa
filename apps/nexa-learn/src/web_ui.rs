//! Self-contained Linear/Zed-inspired interactive Web Canvas for Nexa Learn.
//! Covers all 8 LearnHarness modules + dedicated Settings Center:
//! 1) 4-Stage Learning Canvas (Measure -> Plan -> Teach -> Practice, Steer/Abort, STT, Export MD)
//! 2) Persistent Knowledge Graph (SVG canvas, layout switcher, Sources/Folders import, node delete)
//! 3) Flashcards (SM-2 spaced repetition review + Generate from Graph)
//! 4) Coding Questions (Code editor + live static/structural grading)
//! 5) Drawing Pad (HTML5 Canvas freehand sketch pad saved as SVG to session)
//! 6) Session Notes (Live Markdown notes per session)
//! 7) Settings Center (Official API Key Vault + Custom OpenAI-Compat Provider + Ollama/Claude Code CLI Bridge + Prompt Overrides + STT + Themes + Plugins + Shortcuts)

pub const WEB_UI_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Nexa Learn — Agent Harness for Learning</title>
<style>
:root{--bg:#0d1117;--panel:#131922;--card:#18202c;--line:#263244;--fg:#e6edf3;--muted:#8b949e;--acc:#38bdf8;--ok:#3fb950;--warn:#d29922;--err:#f85149}
body.paper_light{--bg:#f6f8fa;--panel:#ffffff;--card:#f0f4f8;--line:#d0d7de;--fg:#1f2328;--muted:#57606a;--acc:#0969da;--ok:#1a7f37;--warn:#9a6700;--err:#cf222e}
body.nord_frost{--bg:#2e3440;--panel:#3b4252;--card:#434c5e;--line:#4c566a;--fg:#eceff4;--muted:#d8dee9;--acc:#88c0d0;--ok:#a3be8c;--warn:#ebcb8b;--err:#bf616a}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:13px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;height:100vh;display:grid;grid-template-rows:46px 1fr;overflow:hidden}
header{display:flex;align-items:center;justify-content:space-between;padding:0 14px;border-bottom:1px solid var(--line);background:var(--panel);gap:10px}
.brand{font-weight:700;font-size:14px;display:flex;align-items:center;gap:8px;white-space:nowrap}
.pill{font-size:11px;padding:2px 8px;border-radius:999px;border:1px solid var(--line);color:var(--muted)}
.tabs{display:flex;gap:4px;overflow-x:auto}
.tab{background:transparent;border:1px solid transparent;color:var(--muted);padding:5px 10px;border-radius:6px;cursor:pointer;font-size:12px;white-space:nowrap}
.tab.active{background:var(--card);border-color:var(--line);color:var(--fg);font-weight:600}
main{display:grid;grid-template-columns:250px 1fr 310px;height:100%;overflow:hidden}
aside,section{overflow-y:auto;padding:12px}
aside.left{border-right:1px solid var(--line);background:var(--panel)}
aside.right{border-left:1px solid var(--line);background:var(--panel)}
.card{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:12px;margin-bottom:10px}
.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.between{display:flex;justify-content:space-between;align-items:center;gap:8px}
input,textarea,select{width:100%;background:var(--bg);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:7px 9px;font:inherit}
textarea{min-height:76px;resize:vertical}
button{background:var(--card);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:6px 10px;cursor:pointer;font:inherit;font-size:12px}
button.primary{background:var(--acc);color:#081018;border-color:var(--acc);font-weight:600}
button.danger{border-color:var(--err);color:var(--err)}
button:hover{filter:brightness(1.08)}
.sess-item{padding:8px 10px;border-radius:6px;border:1px solid transparent;cursor:pointer;margin-bottom:4px}
.sess-item:hover{background:var(--card)}
.sess-item.active{background:var(--card);border-color:var(--acc)}
.muted{color:var(--muted);font-size:12px}
.stepper{display:grid;grid-template-columns:repeat(4,1fr);gap:6px;margin-bottom:10px}
.step-box{padding:8px;border:1px solid var(--line);border-radius:6px;background:var(--panel);font-size:12px}
.step-box.active{border-color:var(--acc)}
.step-box.verified{border-color:var(--ok)}
.step-box.repairing{border-color:var(--warn)}
.view{display:none}.view.active{display:block}
.badge{display:inline-block;font-size:11px;padding:1px 6px;border-radius:4px;border:1px solid var(--line);color:var(--acc)}
.grid2{display:grid;grid-template-columns:1fr 1fr;gap:10px}
canvas#pad{background:#0b0f14;border:1px solid var(--line);border-radius:6px;width:100%;height:260px;cursor:crosshair}
pre{background:var(--bg);border:1px solid var(--line);border-radius:6px;padding:8px;overflow:auto;font-family:ui-monospace,monospace;font-size:12px}
</style>
</head>
<body>
<header>
  <div class="brand">Nexa Learn <span class="pill" id="costPill">0 tok · $0.0000</span></div>
  <div class="tabs" id="navTabs">
    <button class="tab active" data-view="learn">学习画布</button>
    <button class="tab" data-view="graph">知识图谱</button>
    <button class="tab" data-view="flashcards">闪卡复习</button>
    <button class="tab" data-view="coding">代码题</button>
    <button class="tab" data-view="drawing">手绘板</button>
    <button class="tab" data-view="notes">随堂笔记</button>
    <button class="tab" data-view="settings">设置中心</button>
  </div>
  <div class="row">
    <input id="globalSearch" placeholder="全局检索 (/)..." style="width:170px;padding:4px 8px"/>
    <button onclick="openSettings()">模型设置</button>
  </div>
</header>
<main>
  <aside class="left">
    <div class="between" style="margin-bottom:8px">
      <strong>课程与练习</strong>
      <button class="primary" onclick="createLesson()">+ 新建</button>
    </div>
    <div class="row" style="margin-bottom:8px">
      <button onclick="setFilter('')">全部</button>
      <button onclick="setFilter('teaching')">教学</button>
      <button onclick="setFilter('practice')">练习</button>
      <button onclick="genPractice()">图谱出题</button>
    </div>
    <div id="sessionList"></div>
    <div class="card" style="margin-top:12px">
      <strong>Bring Your Files（仅引用路径）</strong>
      <div class="row" style="margin-top:6px">
        <input id="filePathInput" placeholder="输入本地文件或目录路径"/>
        <button onclick="inspectFile()">检视</button>
      </div>
      <div id="filePreview" class="muted" style="margin-top:6px;word-break:break-all"></div>
    </div>
    <div id="searchResults"></div>
  </aside>

  <section>
    <div id="view-learn" class="view active">
      <div class="between card">
        <div>
          <h3 id="sessTitle" style="margin:0 0 4px 0">加载中...</h3>
          <div class="muted" id="sessGoal"></div>
        </div>
        <div class="row">
          <button onclick="steerSession()">纠偏 Steer</button>
          <button onclick="exportSessionMd()">导出 Markdown</button>
        </div>
      </div>
      <div class="stepper" id="stepper"></div>
      <div class="card" id="activeStepCard"></div>
      <div class="card">
        <div class="between" style="margin-bottom:6px">
          <strong>Thinking-Out-Loud（先思考再验证）</strong>
          <div class="row">
            <button id="sttBtn" onclick="toggleDictation()">语音听写 STT</button>
            <select id="confidenceSel" style="width:130px">
              <option value="1">置信度 1/5（猜的）</option>
              <option value="2">置信度 2/5（不稳）</option>
              <option value="3" selected>置信度 3/5（基本懂）</option>
              <option value="4">置信度 4/5（有把握）</option>
              <option value="5">置信度 5/5（可讲给别人）</option>
            </select>
          </div>
        </div>
        <textarea id="thinkInput" placeholder="写出你的预测、推理过程或反例；置信度 <=2 或含不确定词会自动触发概念修复..."></textarea>
        <div class="between" style="margin-top:8px">
          <span class="muted" id="providerHint">引擎：加载中...</span>
          <button class="primary" onclick="submitTurn()">提交思考并验证 (Ctrl+Enter)</button>
        </div>
      </div>
      <div id="turnHistory"></div>
    </div>

    <div id="view-graph" class="view">
      <div class="between card">
        <strong>跨会话持久化知识图谱</strong>
        <div class="row">
          <select id="graphLayoutSel" style="width:120px" onchange="saveGraphSettings()">
            <option value="layered">分层布局</option>
            <option value="radial">环形布局</option>
          </select>
          <button onclick="reloadGraph()">刷新图谱</button>
        </div>
      </div>
      <div class="card" id="graphSvgWrap" style="overflow:auto"></div>
      <div class="grid2">
        <div class="card">
          <strong>导入 Markdown 笔记到图谱</strong>
          <input id="mdDomain" placeholder="领域标签，如：信号与系统" style="margin:6px 0"/>
          <textarea id="mdInput" placeholder="- 每行一条核心命题或笔记..."></textarea>
          <button class="primary" style="margin-top:6px" onclick="importNotes()">提取命题并连边</button>
        </div>
        <div class="card">
          <strong>资料目录来源（Sources & Folders）</strong>
          <input id="folderName" placeholder="来源名称" style="margin:6px 0"/>
          <input id="folderPath" placeholder="本地目录或 .md 文件路径" style="margin-bottom:6px"/>
          <button onclick="importFolder()">绑定并抽取覆盖率</button>
          <div id="folderList" class="muted" style="margin-top:8px"></div>
        </div>
      </div>
      <div class="card">
        <strong>命题节点管理</strong>
        <div id="nodeList" style="margin-top:6px"></div>
      </div>
    </div>

    <div id="view-flashcards" class="view">
      <div class="between card">
        <strong>间隔重复闪卡（SM-2）</strong>
        <button class="primary" onclick="genFlashcards()">从知识图谱生成闪卡</button>
      </div>
      <div id="flashcardList"></div>
    </div>

    <div id="view-coding" class="view">
      <div class="card"><strong>交互代码题（Coding Questions）</strong></div>
      <div id="codingList"></div>
    </div>

    <div id="view-drawing" class="view">
      <div class="card">
        <div class="between" style="margin-bottom:8px">
          <strong>手绘推导板（Drawing Pad）</strong>
          <div class="row">
            <input id="drawTitle" placeholder="草图标题" style="width:180px"/>
            <button onclick="clearPad()">清空</button>
            <button class="primary" onclick="saveDrawing()">保存到当前课程</button>
          </div>
        </div>
        <canvas id="pad" width="760" height="260"></canvas>
      </div>
      <div id="drawingList"></div>
    </div>

    <div id="view-notes" class="view">
      <div class="card">
        <div class="between" style="margin-bottom:8px">
          <strong>随堂结构化笔记（Session Notes）</strong>
          <button class="primary" onclick="saveNote()">保存笔记</button>
        </div>
        <input id="noteTitle" placeholder="笔记标题" style="margin-bottom:8px"/>
        <textarea id="noteBody" style="min-height:260px" placeholder="# 记录你的推导与反例..."></textarea>
      </div>
    </div>

    <div id="view-settings" class="view">
      <div class="card">
        <h3 style="margin:0 0 8px 0">模型接入设置（官方 API 加密保险库 + 自定义兼容 Provider + 本地 CLI 桥接）</h3>
        <div class="grid2">
          <div>
            <label class="muted">接入模式 / Provider</label>
            <select id="setProvider" onchange="onProviderChange()">
              <option value="local_zero_token">本地 0-Token 确定性引擎（离线免密）</option>
              <option value="anthropic_claude">Anthropic Claude 官方 API</option>
              <option value="open_ai_compat">OpenAI / 自定义兼容 Provider</option>
              <option value="google_gemini">Google Gemini API</option>
              <option value="ollama_local">Ollama 本地服务 (127.0.0.1:11434)</option>
              <option value="claude_code_cli">Claude Code 本地 CLI 桥接 (claude -p)</option>
            </select>
          </div>
          <div>
            <label class="muted">启用外部 AI 导师</label>
            <select id="setEnabled">
              <option value="false">关闭（使用本地 0-Token）</option>
              <option value="true">开启（使用所选 Provider）</option>
            </select>
          </div>
          <div>
            <label class="muted">Base URL（自定义兼容接口必填）</label>
            <input id="setBaseUrl" placeholder="https://api.openai.com/v1"/>
          </div>
          <div>
            <label class="muted">模型名称（Model ID）</label>
            <input id="setModel" placeholder="claude-sonnet-4-20250514 / gpt-4.1-mini / qwen2.5:7b"/>
          </div>
          <div>
            <label class="muted">本地 CLI 可执行文件（Claude Code / Ollama）</label>
            <input id="setCliBin" placeholder="claude"/>
          </div>
          <div>
            <label class="muted">自定义请求头 JSON（可选）</label>
            <input id="setHeaders" placeholder='{"X-Custom-Header":"value"}'/>
          </div>
        </div>
        <div class="row" style="margin-top:10px">
          <button class="primary" onclick="saveProviderSettings()">保存 Provider 设置</button>
          <button onclick="testProvider()">测试连接 / CLI 检测</button>
          <button onclick="discoverModels()">拉取可用模型</button>
          <span class="muted" id="providerTestMsg"></span>
        </div>
      </div>

      <div class="card">
        <strong>官方 API Key（加密写入 Nexa OS Keyring / Vault，绝不回显明文）</strong>
        <div class="row" style="margin-top:8px">
          <input id="setApiKey" type="password" placeholder="粘贴 sk-ant-... / sk-... / AIza...（保存后自动清空输入框）" style="flex:1"/>
          <button class="primary" onclick="saveApiKey()">存入加密保险库</button>
        </div>
        <div class="muted" id="vaultStatus" style="margin-top:6px"></div>
      </div>

      <div class="grid2">
        <div class="card">
          <strong>外观主题与语音听写（STT）</strong>
          <label class="muted">主题</label>
          <select id="setTheme" style="margin-bottom:8px">
            <option value="obsidian_dark">Obsidian Dark（暗曜石）</option>
            <option value="paper_light">Paper Light（亮纸张）</option>
            <option value="nord_frost">Nord Frost（极光灰）</option>
          </select>
          <label class="muted">语音听写引擎</label>
          <select id="setSttEngine" style="margin-bottom:6px">
            <option value="web_speech">浏览器 Web Speech API（零配置）</option>
            <option value="openai_whisper">OpenAI Whisper API</option>
            <option value="local_http">本地 STT HTTP 服务</option>
          </select>
          <input id="setSttUrl" placeholder="本地 STT Endpoint" style="margin-bottom:6px"/>
          <button class="primary" onclick="saveAppearanceAndStt()">保存外观与语音配置</button>
        </div>
        <div class="card">
          <strong>内置插件开关（Plugins）</strong>
          <div id="pluginList" style="margin-top:6px"></div>
        </div>
      </div>

      <div class="card">
        <strong>System Prompt Overrides（按教学角色在线覆写系统提示词）</strong>
        <div id="promptList" style="margin-top:8px"></div>
      </div>
    </div>
  </section>

  <aside class="right">
    <strong>侧边追问（Side Questions）</strong>
    <div class="muted" style="margin-bottom:8px">独立持久化支线问答，不打断当前步骤主线</div>
    <textarea id="sideQInput" placeholder="对当前步骤有任何疑问，随时在这里追问..."></textarea>
    <button class="primary" style="width:100%;margin:6px 0 10px 0" onclick="askSide()">发送侧边追问</button>
    <div id="sideQList"></div>
  </aside>
</main>
<script>
const TOKEN = new URLSearchParams(location.search).get('token') || '';
let activeSessionId = null, filterKind = '', strokes = [], drawing = false, curPath = [];

async function api(path, method='GET', body=null){
  const headers = {'Content-Type':'application/json'};
  if(TOKEN) headers['Authorization'] = 'Bearer ' + TOKEN;
  const r = await fetch(path, {method, headers, body: body?JSON.stringify(body):null});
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
  if(btn.dataset.view==='drawing') loadDrawings();
  if(btn.dataset.view==='notes') loadNote();
  if(btn.dataset.view==='settings') loadSettings();
});
function openSettings(){ document.querySelector('[data-view="settings"]').click(); }

async function boot(){
  await loadSettings();
  await loadSessions();
}
async function loadSessions(){
  const data = await api('/api/v1/sessions' + (filterKind ? '?kind='+filterKind : ''));
  const a = data.analytics;
  document.getElementById('costPill').textContent = `${a.total_propositions} 命题 · ${a.total_tokens} tok · $${a.estimated_cost_usd.toFixed(4)}`;
  const wrap = document.getElementById('sessionList');
  wrap.innerHTML = '';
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
  const thinking = document.getElementById('thinkInput').value.trim();
  const confidence = parseInt(document.getElementById('confidenceSel').value,10);
  const path = document.getElementById('filePathInput').value.trim();
  await api(`/api/v1/sessions/${activeSessionId}/turn`,'POST',{thinking_out_loud:thinking,confidence,attached_paths:path?[path]:[]});
  document.getElementById('thinkInput').value='';
  await loadSessions(); await loadSessionDetail(activeSessionId);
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
  const blob = new Blob([md],{type:'text/markdown'}); const a=document.createElement('a');
  a.href=URL.createObjectURL(blob); a.download=`nexa-learn-session-${activeSessionId}.md`; a.click();
}
async function askSide(){
  if(!activeSessionId) return;
  const q = document.getElementById('sideQInput').value.trim();
  if(!q) return;
  await api(`/api/v1/sessions/${activeSessionId}/side-questions`,'POST',{question:q});
  document.getElementById('sideQInput').value='';
  await loadSessionDetail(activeSessionId);
}
async function inspectFile(){
  const p = document.getElementById('filePathInput').value.trim();
  if(!p) return;
  try{
    const r = await api('/api/v1/files/inspect','POST',{path:p});
    document.getElementById('filePreview').textContent = r.kind==='dir' ? `目录共 ${r.entries.length} 项` : (r.preview||'').slice(0,220);
  }catch(e){ document.getElementById('filePreview').textContent = e.message; }
}
async function reloadGraph(){
  const svg = await api('/graph.svg');
  document.getElementById('graphSvgWrap').innerHTML = svg;
  const g = await api('/api/v1/graph');
  document.getElementById('nodeList').innerHTML = g.nodes.map(n=>`<div class="between" style="padding:4px 0;border-bottom:1px solid var(--line)"><span>P#${n.id} [${esc(n.domain)}] ${esc(n.claim)}</span><button class="danger" onclick="delNode(${n.id})">删除</button></div>`).join('');
  document.getElementById('folderList').innerHTML = (g.folders||[]).map(f=>`<div>${esc(f.name)} · ${esc(f.root_path)} (${f.imported_count} 命题 · 覆盖 ${f.coverage_pct}%)</div>`).join('');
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
    <div class="card"><div class="between"><strong>${esc(p.title)} (${esc(p.language)})</strong><span class="badge">${p.passed?'已通过':'待提交'}</span></div>
    <p class="muted">${esc(p.prompt)}</p>
    <textarea id="code_${p.id}" style="font-family:monospace;min-height:110px">${esc(p.last_submission||p.starter_code)}</textarea>
    <div class="between" style="margin-top:6px"><span class="muted">${esc(p.feedback)}</span><button class="primary" onclick="submitCode(${p.id})">运行检查</button></div></div>`).join('');
}
async function submitCode(id){ const code=document.getElementById('code_'+id).value; await api(`/api/v1/coding/${id}/submit`,'POST',{code}); loadCoding(); }

const pad = document.getElementById('pad'), ctx = pad.getContext('2d');
pad.onpointerdown = e=>{ drawing=true; const r=pad.getBoundingClientRect(); curPath=[[e.clientX-r.left,e.clientY-r.top]]; };
pad.onpointermove = e=>{ if(!drawing)return; const r=pad.getBoundingClientRect(); const pt=[e.clientX-r.left,e.clientY-r.top]; curPath.push(pt); ctx.strokeStyle='#38bdf8'; ctx.lineWidth=2; ctx.beginPath(); const prev=curPath[curPath.length-2]; ctx.moveTo(prev[0],prev[1]); ctx.lineTo(pt[0],pt[1]); ctx.stroke(); };
pad.onpointerup = ()=>{ if(drawing&&curPath.length>1) strokes.push(curPath); drawing=false; };
function clearPad(){ ctx.clearRect(0,0,pad.width,pad.height); strokes=[]; }
async function saveDrawing(){
  if(!activeSessionId) return;
  const d = strokes.map(s=>'M'+s.map(p=>p[0].toFixed(1)+' '+p[1].toFixed(1)).join(' L')).join(' ');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 260"><path d="${d}" fill="none" stroke="#38bdf8" stroke-width="2"/></svg>`;
  const title = document.getElementById('drawTitle').value.trim()||'推导草图';
  await api(`/api/v1/sessions/${activeSessionId}/drawings`,'POST',{title,svg_data:svg});
  clearPad(); loadDrawings();
}
async function loadDrawings(){
  if(!activeSessionId) return;
  const list = await api(`/api/v1/sessions/${activeSessionId}/drawings`);
  document.getElementById('drawingList').innerHTML = list.map(x=>`<div class="card"><strong>${esc(x.title)}</strong><div style="margin-top:6px">${x.svg_data}</div></div>`).join('');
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

async function loadSettings(){
  const s = await api('/api/v1/settings');
  document.body.className = s.theme.active_theme || 'obsidian_dark';
  document.getElementById('setProvider').value = s.ai.provider;
  document.getElementById('setEnabled').value = String(s.ai.enabled);
  document.getElementById('setBaseUrl').value = s.ai.base_url||'';
  document.getElementById('setModel').value = s.ai.model||'';
  document.getElementById('setCliBin').value = s.ai.cli_binary||'claude';
  document.getElementById('setHeaders').value = s.ai.custom_headers_json||'{}';
  document.getElementById('setTheme').value = s.theme.active_theme||'obsidian_dark';
  document.getElementById('setSttEngine').value = s.stt.engine||'web_speech';
  document.getElementById('setSttUrl').value = s.stt.endpoint_url||'';
  document.getElementById('graphLayoutSel').value = s.graph_render.layout||'layered';
  document.getElementById('vaultStatus').textContent = `保险库后端：${s.vault_backend} · API Key 状态：${s.api_key_configured ? '已加密保存' : '未配置'}`;
  document.getElementById('providerHint').textContent = `当前引擎：${s.ai.enabled ? s.ai.provider + ' / ' + s.ai.model : '本地 0-Token 引擎'}`;
  document.getElementById('pluginList').innerHTML = s.plugins.map(p=>`<div class="between" style="padding:4px 0"><span>${esc(p.name)}</span><input type="checkbox" style="width:auto" ${p.enabled?'checked':''} onchange="togglePlugin('${p.id}',this.checked)"/></div>`).join('');
  document.getElementById('promptList').innerHTML = s.prompts.map(pr=>`<div style="margin-bottom:8px"><div class="between"><strong>${esc(pr.title)}</strong><button onclick="savePrompt('${pr.role_key}')">保存</button></div><textarea id="pr_${pr.role_key}" style="min-height:54px;margin-top:4px">${esc(pr.content)}</textarea></div>`).join('');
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
  const k = document.getElementById('setApiKey').value.trim();
  if(!k) return;
  const r = await api('/api/v1/settings/keys','POST',{api_key:k});
  document.getElementById('setApiKey').value='';
  document.getElementById('vaultStatus').textContent = r.message;
  await loadSettings();
}
async function testProvider(){
  const r = await api('/api/v1/settings/test-provider','POST',{});
  document.getElementById('providerTestMsg').textContent = r.message;
}
async function discoverModels(){
  const r = await api('/api/v1/settings/discover-models','POST',{});
  if(r.models && r.models.length){
    document.getElementById('setModel').value = r.models[0];
    document.getElementById('providerTestMsg').textContent = `发现 ${r.models.length} 个模型：${r.models.slice(0,4).join(', ')}`;
  } else {
    document.getElementById('providerTestMsg').textContent = r.error || '未拉取到模型';
  }
}
async function saveAppearanceAndStt(){
  await api('/api/v1/settings','POST',{
    theme:{active_theme:document.getElementById('setTheme').value,accent_hex:'#38bdf8',font_scale:1.0},
    stt:{engine:document.getElementById('setSttEngine').value,endpoint_url:document.getElementById('setSttUrl').value,model:'whisper-1',language:'zh-CN'}
  });
  await loadSettings();
}
async function togglePlugin(id,enabled){ await api(`/api/v1/plugins/${id}`,'POST',{enabled}); }
async function savePrompt(key){ await api(`/api/v1/settings/prompts/${key}`,'POST',{content:document.getElementById('pr_'+key).value}); }

let recog = null;
function toggleDictation(){
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if(!SR){ alert('当前浏览器不支持 Web Speech API，请在设置中心配置 Whisper 或本地 STT'); return; }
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
  if(e.key==='/' && document.activeElement.tagName!=='INPUT' && document.activeElement.tagName!=='TEXTAREA'){ e.preventDefault(); document.getElementById('globalSearch').focus(); }
  if((e.ctrlKey||e.metaKey) && e.key==='Enter'){ submitTurn(); }
});
function esc(s){ return String(s||'').replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }
boot();
</script>
</body>
</html>
"##;
