//! Self-contained Linear/Zed-inspired interactive Web Canvas HTML/CSS for Nexa Learn.
//! Paired with `web_ui_js.rs` so both files stay compact and cover 100% 1:1 parity
//! with all 8 LearnHarness modules + dedicated Settings Center.

pub const WEB_UI_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Nexa Learn — Agent Harness for Learning</title>
<style>
:root{--bg:#0d1117;--panel:#131922;--card:#18202c;--line:#263244;--fg:#e6edf3;--muted:#8b949e;--acc:#38bdf8;--ok:#3fb950;--warn:#d29922;--err:#f85149;--fs:13px}
body.paper_light{--bg:#f6f8fa;--panel:#ffffff;--card:#f0f4f8;--line:#d0d7de;--fg:#1f2328;--muted:#57606a;--acc:#0969da;--ok:#1a7f37;--warn:#9a6700;--err:#cf222e}
body.nord_frost{--bg:#2e3440;--panel:#3b4252;--card:#434c5e;--line:#4c566a;--fg:#eceff4;--muted:#d8dee9;--acc:#88c0d0;--ok:#a3be8c;--warn:#ebcb8b;--err:#bf616a}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:var(--fs)/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;height:100vh;display:grid;grid-template-rows:46px 1fr;overflow:hidden}
header{display:flex;align-items:center;justify-content:space-between;padding:0 14px;border-bottom:1px solid var(--line);background:var(--panel);gap:10px}
.brand{font-weight:700;font-size:14px;display:flex;align-items:center;gap:8px;white-space:nowrap}
.pill{font-size:11px;padding:2px 8px;border-radius:999px;border:1px solid var(--line);color:var(--muted)}
.tabs{display:flex;gap:4px;overflow-x:auto}
.tab{background:transparent;border:1px solid transparent;color:var(--muted);padding:5px 10px;border-radius:6px;cursor:pointer;font-size:12px;white-space:nowrap}
.tab.active{background:var(--card);border-color:var(--line);color:var(--fg);font-weight:600}
main{display:grid;grid-template-columns:255px 1fr 320px;height:100%;overflow:hidden}
aside,section{overflow-y:auto;padding:12px}
aside.left{border-right:1px solid var(--line);background:var(--panel)}
aside.right{border-left:1px solid var(--line);background:var(--panel)}
.card{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:12px;margin-bottom:10px}
.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.between{display:flex;justify-content:space-between;align-items:center;gap:8px}
input,textarea,select{width:100%;background:var(--bg);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:7px 9px;font:inherit}
textarea{min-height:74px;resize:vertical}
button{background:var(--card);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:5px 10px;cursor:pointer;font:inherit;font-size:12px}
button.primary{background:var(--acc);color:#081018;border-color:var(--acc);font-weight:600}
button.danger{border-color:var(--err);color:var(--err)}
button:hover{filter:brightness(1.08)}
.sess-item{padding:8px 10px;border-radius:6px;border:1px solid transparent;cursor:pointer;margin-bottom:4px}
.sess-item:hover,.sess-item.active{background:var(--card)}
.sess-item.active{border-color:var(--acc)}
.muted{color:var(--muted);font-size:12px}
.stepper{display:grid;grid-template-columns:repeat(4,1fr);gap:6px;margin-bottom:10px}
.step-box{padding:8px;border:1px solid var(--line);border-radius:6px;background:var(--panel);font-size:12px}
.step-box.active{border-color:var(--acc)}
.step-box.verified{border-color:var(--ok)}
.step-box.repairing{border-color:var(--warn)}
.view{display:none}.view.active{display:block}
.badge{display:inline-block;font-size:11px;padding:1px 6px;border-radius:4px;border:1px solid var(--line);color:var(--acc)}
.grid2{display:grid;grid-template-columns:1fr 1fr;gap:10px}
canvas#pad,canvas#imgPad{background:#0b0f14;border:1px solid var(--line);border-radius:6px;width:100%;height:240px;cursor:crosshair}
pre.code{background:var(--bg);border:1px solid var(--line);border-radius:6px;padding:8px;overflow:auto;font-family:ui-monospace,monospace;font-size:12px;white-space:pre-wrap}
.bar-bg{height:6px;background:var(--bg);border-radius:99px;overflow:hidden;margin:4px 0}
.bar-fg{height:100%;background:var(--acc)}
.modal-bg{position:fixed;inset:0;background:rgba(0,0,0,.65);display:none;align-items:center;justify-content:center;z-index:99}
.modal-bg.open{display:flex}
.modal{background:var(--panel);border:1px solid var(--line);border-radius:10px;padding:16px;width:460px;max-width:92vw}
table{width:100%;border-collapse:collapse;font-size:12px}
th,td{text-align:left;padding:5px 6px;border-bottom:1px solid var(--line)}
</style>
</head>
<body>
<header>
  <div class="brand">Nexa Learn <span class="pill" id="costPill">0 tok · $0.0000</span></div>
  <div class="tabs" id="navTabs">
    <button class="tab active" data-view="learn">1 学习画布</button>
    <button class="tab" data-view="graph">2 知识图谱</button>
    <button class="tab" data-view="flashcards">3 闪卡复习</button>
    <button class="tab" data-view="coding">4 代码题</button>
    <button class="tab" data-view="drawing">5 手绘与批注</button>
    <button class="tab" data-view="notes">6 随堂笔记</button>
    <button class="tab" data-view="settings">7 设置中心</button>
  </div>
  <div class="row">
    <input id="globalSearch" placeholder="全局检索 (/)..." style="width:165px;padding:4px 8px"/>
    <button onclick="toggleShortcuts()">快捷键 (?)</button>
    <button onclick="openSettings()">设置</button>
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
    <div class="card" style="margin-top:10px">
      <strong>Bring Your Files（路径引用不复制）</strong>
      <input id="filePathInput" placeholder="本地文件 / 目录 / PDF 路径" style="margin:6px 0"/>
      <div class="row">
        <select id="fileModeSel" style="width:92px">
          <option value="ls">ls/read</option>
          <option value="find">find</option>
          <option value="grep">grep</option>
          <option value="pdf">pdf</option>
        </select>
        <input id="fileQueryInput" placeholder="检索词" style="flex:1"/>
        <button onclick="inspectFile()">检视</button>
      </div>
      <div id="filePreview" class="muted" style="margin-top:6px;word-break:break-all;max-height:110px;overflow:auto"></div>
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
          <button onclick="loadPlanTree()">计划树 / Mermaid</button>
          <button onclick="loadDemo()">交互演示器</button>
          <button onclick="steerSession()">纠偏 Steer</button>
          <button onclick="exportSessionMd()">导出 Markdown</button>
        </div>
      </div>
      <div class="stepper" id="stepper"></div>
      <div class="card" id="planTreeCard" style="display:none"></div>
      <div class="card" id="demoCard" style="display:none">
        <div class="between"><strong>交互式 SVG 演示器（实时参数实验）</strong><span class="muted" id="demoVal"></span></div>
        <div class="row" style="margin:6px 0">
          <label class="muted">频率 f</label><input type="range" id="demoFreq" min="0.5" max="6" step="0.5" value="2" style="width:130px" oninput="loadDemo()"/>
          <label class="muted">增益 |H|</label><input type="range" id="demoGain" min="0.3" max="1.8" step="0.1" value="1.0" style="width:130px" oninput="loadDemo()"/>
        </div>
        <div id="demoSvgWrap"></div>
      </div>
      <div class="card" id="activeStepCard"></div>
      <div class="card">
        <div class="between" style="margin-bottom:6px">
          <strong>Thinking-Out-Loud（先思考再验证）</strong>
          <div class="row">
            <button id="sttBtn" onclick="toggleDictation()">语音听写 STT</button>
            <select id="confidenceSel" style="width:132px">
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
          <div class="row">
            <button class="danger" onclick="abortTurn()">中止 Abort</button>
            <button class="primary" onclick="submitTurn()">提交思考并验证 (Ctrl+Enter)</button>
          </div>
        </div>
      </div>
      <div id="turnHistory"></div>
    </div>

    <div id="view-graph" class="view">
      <div class="between card">
        <strong>跨会话持久化知识图谱（支持鼠标拖拽节点实时保存坐标）</strong>
        <div class="row">
          <select id="graphLayoutSel" style="width:115px" onchange="saveGraphSettings()">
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
          <input id="mdDomain" placeholder="领域标签" style="margin:6px 0"/>
          <textarea id="mdInput" placeholder="- 每行一条核心命题..."></textarea>
          <button class="primary" style="margin-top:6px" onclick="importNotes()">提取命题并连边</button>
        </div>
        <div class="card">
          <strong>资料目录来源（支持 .md / .txt / .pdf）</strong>
          <input id="folderName" placeholder="来源名称" style="margin:6px 0"/>
          <input id="folderPath" placeholder="本地目录、.md 或 .pdf 文件路径" style="margin-bottom:6px"/>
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
      <div class="card"><strong>交互代码题与增强代码块（Rich Code Blocks）</strong></div>
      <div id="codingList"></div>
    </div>

    <div id="view-drawing" class="view">
      <div class="card">
        <div class="between" style="margin-bottom:8px">
          <strong>手绘推导板（Drawing Pad）</strong>
          <div class="row">
            <label class="muted"><input type="checkbox" id="attachToTurn" style="width:auto" checked/> 附到当前思考轮次</label>
            <input id="drawTitle" placeholder="草图标题" style="width:150px"/>
            <button onclick="clearPad()">清空</button>
            <button class="primary" onclick="saveDrawing()">保存草图</button>
          </div>
        </div>
        <canvas id="pad" width="760" height="240"></canvas>
      </div>
      <div class="card">
        <div class="between" style="margin-bottom:8px">
          <strong>学习者图片上传与 SVG 批注（Learner Image Annotation）</strong>
          <div class="row">
            <input type="file" id="imgUpload" accept="image/*" style="width:190px"/>
            <button class="primary" onclick="saveAnnotatedImage()">保存带批注图片</button>
          </div>
        </div>
        <canvas id="imgPad" width="760" height="240"></canvas>
        <div id="imageList" style="margin-top:8px"></div>
      </div>
      <div id="drawingList"></div>
    </div>

    <div id="view-notes" class="view">
      <div class="card">
        <div class="between" style="margin-bottom:8px">
          <strong>随堂结构化笔记（Session Notes）</strong>
          <div class="row">
            <button onclick="exportNoteMd()">导出笔记 .md</button>
            <button class="primary" onclick="saveNote()">保存笔记</button>
          </div>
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
          <div><label class="muted">Base URL</label><input id="setBaseUrl" placeholder="https://api.openai.com/v1"/></div>
          <div><label class="muted">模型名称</label><input id="setModel" placeholder="claude-sonnet-4-20250514"/></div>
          <div><label class="muted">本地 CLI 路径</label><input id="setCliBin" placeholder="claude"/></div>
          <div><label class="muted">自定义请求头 JSON</label><input id="setHeaders" placeholder='{"X-Custom-Header":"value"}'/></div>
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
          <input id="setApiKey" type="password" placeholder="粘贴 API Key（保存后自动清空输入框）" style="flex:1"/>
          <button class="primary" onclick="saveApiKey()">存入加密保险库</button>
        </div>
        <div class="muted" id="vaultStatus" style="margin-top:6px"></div>
      </div>

      <div class="grid2">
        <div class="card">
          <strong>外观主题、配色、字号与语音听写（STT）</strong>
          <select id="setTheme" style="margin:6px 0">
            <option value="obsidian_dark">Obsidian Dark（暗曜石）</option>
            <option value="paper_light">Paper Light（亮纸张）</option>
            <option value="nord_frost">Nord Frost（极光灰）</option>
          </select>
          <div class="row" style="margin-bottom:6px">
            <label class="muted">强调色</label><input id="setAccent" type="color" value="#38bdf8" style="width:54px;padding:2px"/>
            <label class="muted">字号倍率</label><input id="setFontScale" type="number" step="0.05" min="0.85" max="1.35" value="1.0" style="width:74px"/>
          </div>
          <select id="setSttEngine" style="margin-bottom:6px">
            <option value="web_speech">浏览器 Web Speech API（零配置）</option>
            <option value="openai_whisper">OpenAI Whisper API (/api/v1/stt/transcribe)</option>
            <option value="local_http">本地 STT HTTP 服务 (/api/v1/stt/transcribe)</option>
          </select>
          <input id="setSttUrl" placeholder="本地 STT Endpoint" style="margin-bottom:6px"/>
          <button class="primary" onclick="saveAppearanceAndStt()">保存外观与语音配置</button>
        </div>
        <div class="card">
          <strong>插件管理与自定义扩展注册</strong>
          <div id="pluginList" style="margin:6px 0"></div>
          <div class="row" style="margin-top:8px">
            <input id="newPlugId" placeholder="插件 ID" style="width:90px"/>
            <input id="newPlugName" placeholder="插件名称" style="flex:1"/>
            <button onclick="registerPlugin()">注册插件</button>
          </div>
        </div>
      </div>

      <div class="card">
        <strong>单会话与全局费用 / 上下文压缩明细</strong>
        <div id="costTableWrap" style="margin-top:6px"></div>
      </div>

      <div class="card">
        <strong>System Prompt Overrides（支持按角色在线覆写与一键恢复默认）</strong>
        <div id="promptList" style="margin-top:8px"></div>
      </div>
    </div>
  </section>

  <aside class="right">
    <div class="between">
      <strong>侧边追问（Side Chats）</strong>
      <button onclick="createSideThread()">+ 新支线</button>
    </div>
    <div id="sideThreadBar" class="row" style="margin:6px 0"></div>
    <div id="sideBudgetWrap" class="muted" style="margin-bottom:6px"></div>
    <textarea id="sideQInput" placeholder="锚定当前步骤或支线独立追问，不打断主线..."></textarea>
    <div class="row" style="margin:6px 0 10px 0">
      <button class="primary" style="flex:1" onclick="askSide()">发送追问</button>
      <button class="danger" onclick="stopSideThread()">停止支线</button>
    </div>
    <div id="sideQList"></div>
  </aside>
</main>

<div class="modal-bg" id="shortcutsModal" onclick="toggleShortcuts()">
  <div class="modal" onclick="event.stopPropagation()">
    <div class="between"><strong>快捷键速查（Keyboard Shortcuts）</strong><button onclick="toggleShortcuts()">关闭</button></div>
    <table style="margin-top:8px">
      <tr><td><code>/</code></td><td>聚焦全局跨会话/图谱/对话正文检索</td></tr>
      <tr><td><code>Ctrl + Enter</code></td><td>提交当前 Thinking-Out-Loud 思考</td></tr>
      <tr><td><code>1 ~ 7</code></td><td>快速切换 7 大工作区标签页</td></tr>
      <tr><td><code>?</code></td><td>打开/关闭本快捷键速查面板</td></tr>
      <tr><td><code>Esc</code></td><td>关闭弹窗或中止当前操作</td></tr>
    </table>
  </div>
</div>
<script>/*__NEXA_LEARN_JS__*/</script>
</body>
</html>
"##;
