//! Editorial, matte-carbon UI/UX Web Canvas for Nexa Learn.
//! Visual language: LearnHarness neutral carbon (#141414 / #1C1C1C / #E6E6E6),
//! 4px spacing rhythm, 16px editorial reading prose, hairline dividers,
//! zero browser prompt/alert dialogs, Command Palette (Cmd+K / /),
//! tactile 5-segment confidence bar, collapsible Side-Chat drawer, and 2-column Settings.

pub const WEB_UI_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Nexa Learn</title>
<style>
:root{
  --bg:#141414;--surface:#1c1c1c;--hover:#242424;--active:#2a2a2a;
  --line:#2c2c2c;--line-strong:#434343;--fg:#e6e6e6;--muted:#8d8d8d;
  --acc:#e6e6e6;--acc-fg:#141414;--ok:#22c55e;--warn:#f59e0b;--err:#ef4444;
  --fs:14px;--prose:16px;--radius:8px;
}
body.paper_light{
  --bg:#fafaf8;--surface:#ffffff;--hover:#f2f2ee;--active:#eaeae4;
  --line:#e4e4de;--line-strong:#c8c8c0;--fg:#181818;--muted:#6b6b66;
  --acc:#181818;--acc-fg:#fafaf8;--ok:#16a34a;--warn:#d97706;--err:#dc2626;
}
body.nord_frost{
  --bg:#242933;--surface:#2e3440;--hover:#363d4b;--active:#3f4758;
  --line:#434c5e;--line-strong:#5e6a82;--fg:#eceff4;--muted:#9aa5b8;
  --acc:#88c0d0;--acc-fg:#1e232b;--ok:#a3be8c;--warn:#ebcb8b;--err:#bf616a;
}
*{box-sizing:border-box}
*:focus,*:focus-visible{outline:none}
body{
  margin:0;background:var(--bg);color:var(--fg);height:100vh;overflow:hidden;
  font:var(--fs)/1.55 "Inter",-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Microsoft YaHei",sans-serif;
  display:grid;grid-template-rows:48px 1fr;font-variant-numeric:tabular-nums;
  -webkit-font-smoothing:antialiased;
}
header{
  display:flex;align-items:center;justify-content:space-between;padding:0 16px;
  border-bottom:1px solid var(--line);background:var(--bg);gap:12px;
}
.brand{display:flex;align-items:center;gap:10px;font-weight:700;font-size:15px;letter-spacing:-0.02em;white-space:nowrap}
.brand-mark{width:18px;height:18px;border-radius:4px;background:var(--fg);color:var(--bg);display:inline-flex;align-items:center;justify-content:center;font-size:11px;font-weight:800}
.tabs{display:flex;align-items:center;gap:2px;height:100%;overflow-x:auto}
.tab{
  position:relative;background:transparent;border:none;color:var(--muted);height:48px;
  padding:0 12px;cursor:pointer;font:500 13px/1 inherit;white-space:nowrap;
  transition:color 150ms cubic-bezier(.22,1,.36,1);
}
.tab:hover{color:var(--fg)}
.tab.active{color:var(--fg);font-weight:600}
.tab.active::after{content:"";position:absolute;left:12px;right:12px;bottom:0;height:2px;background:var(--fg);border-radius:2px 2px 0 0}
.hdr-right{display:flex;align-items:center;gap:8px}
.cmd-btn{
  display:flex;align-items:center;gap:8px;background:var(--surface);border:1px solid var(--line);
  color:var(--muted);padding:5px 10px;border-radius:6px;cursor:pointer;font-size:12px;
  transition:border-color 150ms ease,color 150ms ease;
}
.cmd-btn:hover{border-color:var(--line-strong);color:var(--fg)}
kbd{font:500 11px/1 ui-monospace,monospace;padding:2px 5px;border-radius:4px;background:var(--hover);color:var(--muted);border:1px solid var(--line)}
.cost-meta{font-size:12px;color:var(--muted);padding:0 4px;white-space:nowrap}

main{display:grid;grid-template-columns:252px 1fr 330px;height:100%;overflow:hidden;transition:grid-template-columns 180ms cubic-bezier(.22,1,.36,1)}
main.side-collapsed{grid-template-columns:252px 1fr 0px}
aside.left{border-right:1px solid var(--line);background:var(--bg);display:flex;flex-direction:column;overflow:hidden}
aside.right{border-left:1px solid var(--line);background:var(--bg);display:flex;flex-direction:column;overflow:hidden}
main.side-collapsed aside.right{border-left:none;opacity:0;pointer-events:none}
section.stage{overflow-y:auto;padding:24px 32px 48px}

.rail-head{padding:12px 12px 8px;display:flex;flex-direction:column;gap:8px}
.rail-list{flex:1;overflow-y:auto;padding:4px 8px}
.rail-foot{border-top:1px solid var(--line);padding:10px 12px}
.seg{display:grid;grid-template-columns:repeat(3,1fr);background:var(--surface);border:1px solid var(--line);border-radius:6px;padding:2px;gap:2px}
.seg button{border:none;background:transparent;color:var(--muted);padding:4px 6px;border-radius:4px;font-size:12px;cursor:pointer}
.seg button.active{background:var(--active);color:var(--fg);font-weight:600}

.sess-item{
  padding:9px 10px;border-radius:6px;cursor:pointer;margin-bottom:2px;
  transition:background-color 140ms ease;
}
.sess-item:hover{background:var(--hover)}
.sess-item.active{background:var(--surface)}
.sess-title{font-size:13px;font-weight:500;color:var(--fg);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sess-sub{display:flex;justify-content:space-between;font-size:11px;color:var(--muted);margin-top:3px}
.mini-bar{height:2px;background:var(--line);border-radius:2px;margin-top:6px;overflow:hidden}
.mini-bar>span{display:block;height:100%;background:var(--fg);opacity:.75}

.study-col{max-width:760px;margin:0 auto}
.wide-col{max-width:1040px;margin:0 auto}
.view{display:none}.view.active{display:block}
.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.between{display:flex;justify-content:space-between;align-items:center;gap:12px}
.muted{color:var(--muted);font-size:12px}

h1,h2,h3{margin:0;font-weight:700;letter-spacing:-0.02em}
.study-h1{font-size:22px;line-height:1.3}
.study-goal{font-size:14px;color:var(--muted);margin-top:4px}

button{
  background:var(--surface);color:var(--fg);border:1px solid var(--line);border-radius:6px;
  padding:6px 11px;cursor:pointer;font:500 12px/1.2 inherit;
  transition:background-color 140ms ease,border-color 140ms ease;
}
button:hover{background:var(--hover);border-color:var(--line-strong)}
button.primary{background:var(--acc);color:var(--acc-fg);border-color:var(--acc);font-weight:600}
button.primary:hover{opacity:.9}
button.ghost{background:transparent;border-color:transparent;color:var(--muted)}
button.ghost:hover{background:var(--hover);color:var(--fg)}
button.danger{color:var(--err);border-color:transparent;background:transparent}
button.danger:hover{background:rgba(239,68,68,.12)}

input,textarea,select{
  width:100%;background:var(--surface);color:var(--fg);border:1px solid var(--line);
  border-radius:6px;padding:8px 10px;font:inherit;transition:border-color 140ms ease;
}
input:focus,textarea:focus,select:focus{border-color:var(--line-strong)}
textarea{min-height:84px;resize:vertical;line-height:1.6}

.step-track{display:grid;grid-template-columns:repeat(4,1fr);gap:8px;margin:18px 0 20px}
.step-node{padding:10px 12px;border-radius:8px;background:var(--surface);border:1px solid var(--line)}
.step-node.active{border-color:var(--fg)}
.step-node.verified{border-color:rgba(34,197,94,.45)}
.step-node.repairing{border-color:rgba(245,158,11,.6)}
.step-head{display:flex;align-items:center;gap:6px;font-size:12px;font-weight:600}
.dot{width:7px;height:7px;border-radius:50%;background:var(--muted);flex-shrink:0}
.dot.active{background:var(--fg)}.dot.verified{background:var(--ok)}.dot.repairing{background:var(--warn)}
.step-caption{font-size:12px;color:var(--muted);margin-top:4px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}

.reading-sheet{
  padding:20px 0;border-top:1px solid var(--line);border-bottom:1px solid var(--line);margin-bottom:20px;
}
.reading-prose{font-size:var(--prose);line-height:1.65;max-width:66ch;margin:10px 0 0}
.callout{border-left:2px solid var(--fg);padding:4px 0 4px 14px;margin:14px 0 0}
.callout-label{font-size:12px;font-weight:600;color:var(--muted);margin-bottom:4px}

.composer{
  background:var(--surface);border:1px solid var(--line);border-radius:12px;padding:12px 14px;margin-bottom:24px;
}
.composer textarea{border:none;background:transparent;padding:4px 0;min-height:82px;font-size:15px}
.conf-bar{display:flex;gap:4px;margin:8px 0 10px}
.conf-pill{
  flex:1;text-align:center;padding:5px 4px;border-radius:6px;font-size:12px;cursor:pointer;
  background:var(--bg);border:1px solid var(--line);color:var(--muted);transition:background-color 140ms ease,color 140ms ease,border-color 140ms ease;
}
.conf-pill.active{background:var(--fg);color:var(--bg);border-color:var(--fg);font-weight:600}
.composer-foot{display:flex;justify-content:space-between;align-items:center;padding-top:10px;border-top:1px solid var(--line)}

.turn-item{padding:16px 0;border-bottom:1px solid var(--line)}
.turn-meta{display:flex;justify-content:space-between;font-size:12px;color:var(--muted);margin-bottom:6px}
.turn-user{font-size:15px;line-height:1.6;margin-bottom:8px}
.turn-ai{font-size:14px;line-height:1.6;color:var(--muted);padding-left:12px;border-left:2px solid var(--line-strong)}

.panel-block{background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:16px;margin-bottom:14px}
.grid2{display:grid;grid-template-columns:1fr 1fr;gap:14px}
pre.code{background:var(--bg);border:1px solid var(--line);border-radius:8px;padding:12px;overflow:auto;font:12px/1.6 ui-monospace,"JetBrains Mono",monospace;white-space:pre-wrap;margin:8px 0}
canvas#pad,canvas#imgPad{background:#111;border:1px solid var(--line);border-radius:8px;width:100%;height:260px;cursor:crosshair}

.flash-stage{
  max-width:640px;margin:20px auto;background:var(--surface);border:1px solid var(--line);
  border-radius:12px;padding:28px 24px;min-height:220px;display:flex;flex-direction:column;justify-content:space-between;
}
.flash-q{font-size:18px;line-height:1.55;font-weight:600}
.flash-a{margin-top:18px;padding-top:16px;border-top:1px solid var(--line);font-size:15px;line-height:1.65;color:var(--muted)}

.settings-shell{display:grid;grid-template-columns:200px 1fr;gap:24px;max-width:960px;margin:0 auto}
.settings-nav{display:flex;flex-direction:column;gap:2px}
.snav-btn{text-align:left;background:transparent;border:none;color:var(--muted);padding:8px 10px;border-radius:6px;cursor:pointer;font-size:13px}
.snav-btn:hover{background:var(--hover);color:var(--fg)}
.snav-btn.active{background:var(--surface);color:var(--fg);font-weight:600}
.spane{display:none;max-width:680px}.spane.active{display:block}
.field{margin-bottom:14px}
.field label{display:block;font-size:12px;color:var(--muted);margin-bottom:5px}

.side-head{padding:12px 14px;border-bottom:1px solid var(--line);display:flex;justify-content:space-between;align-items:center}
.side-body{flex:1;overflow-y:auto;padding:12px 14px}
.side-foot{padding:12px 14px;border-top:1px solid var(--line)}
.bar-bg{height:3px;background:var(--line);border-radius:99px;overflow:hidden;margin:6px 0}
.bar-fg{height:100%;background:var(--fg)}

.modal-bg{position:fixed;inset:0;background:rgba(0,0,0,.62);backdrop-filter:blur(3px);display:none;align-items:flex-start;justify-content:center;padding-top:11vh;z-index:100}
.modal-bg.open{display:flex}
.modal{background:var(--surface);border:1px solid var(--line-strong);border-radius:12px;padding:18px;width:520px;max-width:92vw;box-shadow:0 24px 64px rgba(0,0,0,.5)}
.cmd-hit{padding:9px 10px;border-radius:6px;cursor:pointer;display:flex;justify-content:space-between;gap:10px}
.cmd-hit:hover{background:var(--hover)}
.toast-wrap{position:fixed;right:20px;bottom:20px;display:flex;flex-direction:column;gap:8px;z-index:200}
.toast{background:var(--surface);border:1px solid var(--line-strong);color:var(--fg);padding:9px 14px;border-radius:8px;font-size:13px;box-shadow:0 8px 24px rgba(0,0,0,.4)}
table{width:100%;border-collapse:collapse;font-size:13px}
th,td{text-align:left;padding:8px 6px;border-bottom:1px solid var(--line)}
th{color:var(--muted);font-weight:500;font-size:12px}
.swatch{width:20px;height:20px;border-radius:50%;border:2px solid transparent;cursor:pointer;padding:0}
.swatch.active{border-color:var(--fg)}
@media (prefers-reduced-motion: reduce){*{transition:none!important}}
</style>
</head>
<body>
<header>
  <div class="brand"><span class="brand-mark">N</span>Nexa Learn</div>
  <nav class="tabs" id="navTabs">
    <button class="tab active" data-view="learn">学习</button>
    <button class="tab" data-view="graph">知识图谱</button>
    <button class="tab" data-view="flashcards">闪卡</button>
    <button class="tab" data-view="coding">代码题</button>
    <button class="tab" data-view="drawing">画板与批注</button>
    <button class="tab" data-view="notes">随堂笔记</button>
    <button class="tab" data-view="settings">设置</button>
  </nav>
  <div class="hdr-right">
    <span class="cost-meta" id="costPill">0 tok · $0.0000</span>
    <button class="cmd-btn" onclick="openCmdPalette()"><span>检索</span><kbd>⌘K</kbd></button>
    <button class="ghost" onclick="toggleSideDrawer()" id="sideToggleBtn">侧边追问</button>
    <button class="ghost" onclick="toggleShortcuts()">?</button>
  </div>
</header>

<main id="appMain">
  <aside class="left">
    <div class="rail-head">
      <button class="primary" style="width:100%;padding:8px" onclick="openNewLessonModal()">新建学习课程</button>
      <div class="seg" id="filterSeg">
        <button class="active" onclick="setFilter('',this)">全部</button>
        <button onclick="setFilter('teaching',this)">教学</button>
        <button onclick="setFilter('practice',this)">练习</button>
      </div>
    </div>
    <div class="rail-list" id="sessionList"></div>
    <div class="rail-foot">
      <div class="between" style="margin-bottom:6px">
        <button class="ghost" style="padding:4px 6px;font-size:12px" onclick="genPractice()">从图谱生成迁移题</button>
        <button class="ghost" style="padding:4px 6px;font-size:12px" onclick="toggleFilesPanel()">本地资料</button>
      </div>
      <div id="filesPanel" style="display:none;padding-top:8px;border-top:1px solid var(--line)">
        <input id="filePathInput" placeholder="本地文件 / 目录 / PDF 路径" style="margin-bottom:6px"/>
        <div class="row">
          <select id="fileModeSel" style="width:82px;padding:5px">
            <option value="ls">ls/read</option>
            <option value="find">find</option>
            <option value="grep">grep</option>
            <option value="pdf">pdf</option>
          </select>
          <input id="fileQueryInput" placeholder="检索词" style="flex:1;padding:5px 8px"/>
          <button onclick="inspectFile()">检视</button>
        </div>
        <div id="filePreview" class="muted" style="margin-top:6px;max-height:96px;overflow:auto;word-break:break-all"></div>
      </div>
    </div>
  </aside>

  <section class="stage">
    <div id="view-learn" class="view active study-col">
      <div class="between" style="align-items:flex-start">
        <div>
          <h1 class="study-h1" id="sessTitle">加载中...</h1>
          <div class="study-goal" id="sessGoal"></div>
        </div>
        <div class="row">
          <button class="ghost" onclick="loadPlanTree()">计划树</button>
          <button class="ghost" onclick="loadDemo()">交互演示</button>
          <button class="ghost" onclick="openSteerModal()">纠偏</button>
          <button class="ghost" onclick="exportSessionMd()">导出 .md</button>
        </div>
      </div>

      <div class="step-track" id="stepper"></div>
      <div class="panel-block" id="planTreeCard" style="display:none"></div>
      <div class="panel-block" id="demoCard" style="display:none">
        <div class="between"><strong>实时参数交互演示</strong><span class="muted" id="demoVal"></span></div>
        <div class="row" style="margin:8px 0">
          <span class="muted">频率 f</span><input type="range" id="demoFreq" min="0.5" max="6" step="0.5" value="2" style="width:140px" oninput="loadDemo()"/>
          <span class="muted">增益 |H|</span><input type="range" id="demoGain" min="0.3" max="1.8" step="0.1" value="1.0" style="width:140px" oninput="loadDemo()"/>
        </div>
        <div id="demoSvgWrap"></div>
      </div>

      <div class="reading-sheet" id="activeStepCard"></div>

      <div class="composer">
        <textarea id="thinkInput" placeholder="先写下你的直觉预测与推导过程，再标定真实置信度..."></textarea>
        <div class="conf-bar" id="confBar">
          <div class="conf-pill" data-c="1">1 · 猜的</div>
          <div class="conf-pill" data-c="2">2 · 不稳</div>
          <div class="conf-pill active" data-c="3">3 · 基本懂</div>
          <div class="conf-pill" data-c="4">4 · 有把握</div>
          <div class="conf-pill" data-c="5">5 · 可讲透</div>
        </div>
        <div class="composer-foot">
          <div class="row">
            <button class="ghost" id="sttBtn" onclick="toggleDictation()">语音听写</button>
            <span class="muted" id="providerHint">引擎加载中...</span>
          </div>
          <div class="row">
            <button class="danger" id="abortBtn" style="display:none" onclick="abortTurn()">中止</button>
            <button class="primary" onclick="submitTurn()">提交思考 ⌘↵</button>
          </div>
        </div>
      </div>

      <div id="turnHistory"></div>
    </div>

    <div id="view-graph" class="view wide-col">
      <div class="between" style="margin-bottom:14px">
        <div><h2>持久化知识图谱</h2><div class="muted">跨会话累积的命题与推理链，可直接拖拽节点调整并自动保存坐标</div></div>
        <div class="row">
          <select id="graphLayoutSel" style="width:120px" onchange="saveGraphSettings()">
            <option value="layered">分层布局</option>
            <option value="radial">环形布局</option>
          </select>
          <button onclick="reloadGraph()">刷新</button>
        </div>
      </div>
      <div class="panel-block" id="graphSvgWrap" style="padding:8px;overflow:auto"></div>
      <div class="grid2">
        <div class="panel-block">
          <h3 style="margin-bottom:8px">导入 Markdown 笔记</h3>
          <input id="mdDomain" placeholder="领域标签（如：信号与系统）" style="margin-bottom:8px"/>
          <textarea id="mdInput" placeholder="- 每行一条核心命题，自动提取并建立推理边..."></textarea>
          <button class="primary" style="margin-top:8px" onclick="importNotes()">提取入图</button>
        </div>
        <div class="panel-block">
          <h3 style="margin-bottom:8px">资料来源目录（支持 .md / .txt / .pdf）</h3>
          <input id="folderName" placeholder="来源名称" style="margin-bottom:8px"/>
          <input id="folderPath" placeholder="输入本地目录或 .pdf / .md 路径" style="margin-bottom:8px"/>
          <button onclick="importFolder()">绑定来源并抽取覆盖率</button>
          <div id="folderList" class="muted" style="margin-top:10px"></div>
        </div>
      </div>
      <div class="panel-block">
        <h3 style="margin-bottom:8px">命题节点列表</h3>
        <div id="nodeList"></div>
      </div>
    </div>

    <div id="view-flashcards" class="view study-col">
      <div class="between" style="margin-bottom:14px">
        <div><h2>间隔重复闪卡</h2><div class="muted" id="flashCounter">按 Space 翻面，按 1-4 评分</div></div>
        <button class="primary" onclick="genFlashcards()">从知识图谱生成</button>
      </div>
      <div id="flashcardStage"></div>
      <div id="flashcardQueue" style="margin-top:16px"></div>
    </div>

    <div id="view-coding" class="view wide-col">
      <div style="margin-bottom:14px"><h2>交互代码题</h2><div class="muted">编写关键实现并运行结构与边界断言检查</div></div>
      <div id="codingList"></div>
    </div>

    <div id="view-drawing" class="view wide-col">
      <div class="panel-block">
        <div class="between" style="margin-bottom:10px">
          <div class="row">
            <strong>手绘推导板</strong>
            <button class="swatch active" style="background:#e6e6e6" onclick="setInk('#e6e6e6',this)"></button>
            <button class="swatch" style="background:#38bdf8" onclick="setInk('#38bdf8',this)"></button>
            <button class="swatch" style="background:#22c55e" onclick="setInk('#22c55e',this)"></button>
            <button class="swatch" style="background:#f59e0b" onclick="setInk('#f59e0b',this)"></button>
            <select id="brushWidth" style="width:76px;padding:4px"><option value="2">细笔</option><option value="4">中笔</option><option value="7">粗笔</option></select>
          </div>
          <div class="row">
            <label class="muted" style="display:flex;align-items:center;gap:4px"><input type="checkbox" id="attachToTurn" style="width:auto" checked/> 附到当前思考</label>
            <input id="drawTitle" placeholder="草图标题" style="width:140px;padding:5px 8px"/>
            <button onclick="undoPad()">撤销</button>
            <button onclick="clearPad()">清空</button>
            <button class="primary" onclick="saveDrawing()">保存</button>
          </div>
        </div>
        <canvas id="pad" width="880" height="260"></canvas>
      </div>
      <div class="panel-block">
        <div class="between" style="margin-bottom:10px">
          <strong>学习者图片上传与 SVG 批注</strong>
          <div class="row">
            <input type="file" id="imgUpload" accept="image/*" style="width:200px;padding:4px"/>
            <button class="primary" onclick="saveAnnotatedImage()">保存带批注图片</button>
          </div>
        </div>
        <canvas id="imgPad" width="880" height="240"></canvas>
        <div id="imageList" style="margin-top:10px"></div>
      </div>
      <div id="drawingList"></div>
    </div>

    <div id="view-notes" class="view study-col">
      <div class="between" style="margin-bottom:14px">
        <h2>随堂结构化笔记</h2>
        <div class="row">
          <button onclick="exportNoteMd()">导出 .md</button>
          <button class="primary" onclick="saveNote()">保存笔记</button>
        </div>
      </div>
      <input id="noteTitle" placeholder="笔记标题" style="margin-bottom:10px;font-weight:600"/>
      <textarea id="noteBody" style="min-height:420px;font-size:15px" placeholder="# 在此沉淀本节课的关键直觉、反例与公式推导..."></textarea>
    </div>

    <div id="view-settings" class="view">
      <div class="settings-shell">
        <div class="settings-nav" id="settingsNav">
          <button class="snav-btn active" data-spane="model">模型与加密密钥</button>
          <button class="snav-btn" data-spane="prompts">提示词覆写</button>
          <button class="snav-btn" data-spane="appearance">外观与语音听写</button>
          <button class="snav-btn" data-spane="plugins">插件扩展</button>
          <button class="snav-btn" data-spane="costs">费用与上下文压缩</button>
        </div>
        <div>
          <div class="spane active" id="spane-model">
            <h2 style="margin-bottom:4px">模型接入与加密保险库</h2>
            <p class="muted" style="margin:0 0 18px">支持官方 API Key（OS Keyring 加密存储）、自定义 OpenAI 兼容接口、Ollama 与 Claude Code 本地 CLI 桥接</p>
            <div class="grid2">
              <div class="field"><label>接入模式 / Provider</label>
                <select id="setProvider" onchange="onProviderChange()">
                  <option value="local_zero_token">本地 0-Token 引擎（离线免密）</option>
                  <option value="anthropic_claude">Anthropic Claude 官方 API</option>
                  <option value="open_ai_compat">OpenAI / 自定义兼容 Provider</option>
                  <option value="google_gemini">Google Gemini API</option>
                  <option value="ollama_local">Ollama 本地服务 (127.0.0.1:11434)</option>
                  <option value="claude_code_cli">Claude Code 本地 CLI 桥接 (claude -p)</option>
                </select>
              </div>
              <div class="field"><label>外部 AI 导师开关</label>
                <select id="setEnabled"><option value="false">关闭（本地 0-Token）</option><option value="true">开启（使用所选 Provider）</option></select>
              </div>
              <div class="field"><label>Base URL</label><input id="setBaseUrl" placeholder="https://api.openai.com/v1"/></div>
              <div class="field"><label>模型名称（Model ID）</label><input id="setModel" placeholder="claude-sonnet-4-20250514"/></div>
              <div class="field"><label>本地 CLI 可执行路径</label><input id="setCliBin" placeholder="claude"/></div>
              <div class="field"><label>自定义请求头 JSON</label><input id="setHeaders" placeholder='{"X-Org":"nexa"}'/></div>
            </div>
            <div class="row" style="margin-bottom:22px">
              <button class="primary" onclick="saveProviderSettings()">保存设置</button>
              <button onclick="testProvider()">测试连接 / CLI 检测</button>
              <button onclick="discoverModels()">拉取可用模型</button>
              <span class="muted" id="providerTestMsg"></span>
            </div>
            <div style="padding-top:18px;border-top:1px solid var(--line)">
              <h3 style="margin-bottom:6px">官方 API Key（加密存储，绝不回显明文）</h3>
              <div class="row">
                <input id="setApiKey" type="password" placeholder="粘贴 API Key（存入保险库后立即清空输入框）" style="flex:1"/>
                <button class="primary" onclick="saveApiKey()">存入保险库</button>
              </div>
              <div class="muted" id="vaultStatus" style="margin-top:8px"></div>
            </div>
          </div>

          <div class="spane" id="spane-prompts">
            <h2 style="margin-bottom:4px">System Prompt Overrides</h2>
            <p class="muted" style="margin:0 0 16px">按教学阶段角色在线定制系统提示词，随时一键恢复默认</p>
            <div id="promptList"></div>
          </div>

          <div class="spane" id="spane-appearance">
            <h2 style="margin-bottom:14px">外观与语音听写（STT）</h2>
            <div class="field"><label>主题预设</label>
              <select id="setTheme">
                <option value="obsidian_dark">Matte Carbon（暗曜石）</option>
                <option value="paper_light">Warm Paper（暖纸张）</option>
                <option value="nord_frost">Nord Frost（极光灰）</option>
              </select>
            </div>
            <div class="grid2">
              <div class="field"><label>强调色</label><input id="setAccent" type="color" value="#e6e6e6" style="height:36px;padding:3px"/></div>
              <div class="field"><label>字号倍率</label><input id="setFontScale" type="number" step="0.05" min="0.85" max="1.3" value="1.0"/></div>
            </div>
            <div class="field"><label>语音听写引擎</label>
              <select id="setSttEngine">
                <option value="web_speech">浏览器 Web Speech API（零配置）</option>
                <option value="openai_whisper">OpenAI Whisper API (/api/v1/stt/transcribe)</option>
                <option value="local_http">本地 STT HTTP 端点 (/api/v1/stt/transcribe)</option>
              </select>
            </div>
            <div class="field"><label>本地 STT Endpoint</label><input id="setSttUrl" placeholder="http://127.0.0.1:8178/v1/audio/transcriptions"/></div>
            <button class="primary" onclick="saveAppearanceAndStt()">保存外观与语音配置</button>
          </div>

          <div class="spane" id="spane-plugins">
            <h2 style="margin-bottom:14px">插件管理与自定义扩展</h2>
            <div id="pluginList" style="margin-bottom:18px"></div>
            <div style="padding-top:14px;border-top:1px solid var(--line)">
              <h3 style="margin-bottom:8px">注册自定义插件</h3>
              <div class="row">
                <input id="newPlugId" placeholder="插件 ID" style="width:130px"/>
                <input id="newPlugName" placeholder="插件名称" style="flex:1"/>
                <button class="primary" onclick="registerPlugin()">注册</button>
              </div>
            </div>
          </div>

          <div class="spane" id="spane-costs">
            <h2 style="margin-bottom:14px">费用与上下文压缩明细</h2>
            <div id="costTableWrap"></div>
          </div>
        </div>
      </div>
    </div>
  </section>

  <aside class="right">
    <div class="side-head">
      <strong style="font-size:13px">侧边追问</strong>
      <div class="row">
        <button class="ghost" style="padding:3px 6px" onclick="openNewThreadModal()">+ 支线</button>
        <button class="ghost" style="padding:3px 6px" onclick="stopSideThread()">停止</button>
      </div>
    </div>
    <div style="padding:8px 14px;border-bottom:1px solid var(--line)">
      <div id="sideThreadBar" class="row" style="gap:4px"></div>
      <div id="sideBudgetWrap" class="muted" style="margin-top:6px"></div>
    </div>
    <div class="side-body" id="sideQList"></div>
    <div class="side-foot">
      <textarea id="sideQInput" style="min-height:64px;margin-bottom:6px" placeholder="对当前步骤随时追问，不打断主线..."></textarea>
      <button class="primary" style="width:100%" onclick="askSide()">发送侧边追问</button>
    </div>
  </aside>
</main>

<!-- Command Palette (Cmd+K / /) -->
<div class="modal-bg" id="cmdModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <input id="cmdInput" placeholder="搜索课程、知识图谱命题、对话正文、侧边追问或随堂笔记..." style="font-size:14px;margin-bottom:10px"/>
    <div id="cmdResults" style="max-height:300px;overflow:auto"></div>
  </div>
</div>

<!-- Inline Action Modal (New Lesson / Steer / New Side Thread) -->
<div class="modal-bg" id="actionModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <h3 id="actionModalTitle" style="margin-bottom:10px"></h3>
    <input id="actionModalInput" style="margin-bottom:12px"/>
    <div class="between">
      <span class="muted">按 Enter 确认 · Esc 取消</span>
      <div class="row"><button onclick="closeModals()">取消</button><button class="primary" onclick="confirmActionModal()">确认</button></div>
    </div>
  </div>
</div>

<!-- Shortcuts Modal -->
<div class="modal-bg" id="shortcutsModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <div class="between" style="margin-bottom:10px"><h3>快捷键速查</h3><button class="ghost" onclick="closeModals()">关闭</button></div>
    <table>
      <tr><td><kbd>⌘K</kbd> / <kbd>/</kbd></td><td>打开全局命令与全文检索面板</td></tr>
      <tr><td><kbd>⌘</kbd>+<kbd>Enter</kbd></td><td>提交当前思考并验证</td></tr>
      <tr><td><kbd>1</kbd> ~ <kbd>7</kbd></td><td>切换 7 大工作区视图</td></tr>
      <tr><td><kbd>Space</kbd> / <kbd>1-4</kbd></td><td>闪卡页翻面与 SM-2 评分</td></tr>
      <tr><td><kbd>?</kbd> / <kbd>Esc</kbd></td><td>打开快捷键面板 / 关闭弹窗</td></tr>
    </table>
  </div>
</div>

<div class="toast-wrap" id="toastWrap"></div>
<script>/*__NEXA_LEARN_JS__*/</script>
</body>
</html>
"##;
