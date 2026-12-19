//! Editorial, matte-carbon UI/UX Web Canvas for Nexa Learn.
//! Visual language: LearnHarness neutral carbon (#141414 / #1C1C1C / #E6E6E6),
//! 4px spacing rhythm, 16px editorial reading prose, hairline dividers,
//! collapsed-by-default Side-Chat drawer, Markdown prose rendering,
//! compact tactile confidence control, provider-aware Settings, and zero native dialogs.

pub const WEB_UI_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Nexa Learn</title>
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='8' fill='%23141414'/%3E%3Ctext x='16' y='22' text-anchor='middle' font-family='system-ui,sans-serif' font-size='18' font-weight='800' fill='%23e8e8e8'%3EN%3C/text%3E%3C/svg%3E"/>
<style>
:root{
  --bg:#141414;--surface:#1b1b1b;--elev:#222222;--hover:#262626;--active:#2d2d2d;
  --line:#282828;--line-strong:#3f3f3f;--fg:#e8e8e8;--fg-soft:#b8b8b8;--muted:#888888;
  --acc:#e8e8e8;--acc-fg:#141414;--ok:#22c55e;--warn:#f59e0b;--err:#ef4444;
  --canvas-bg:#161616;
  --fs:14px;--prose:16px;--radius:10px;
}
body.paper_light{
  --bg:#faf9f6;--surface:#ffffff;--elev:#f5f4ef;--hover:#efeee8;--active:#e7e6de;
  --line:#e6e4dc;--line-strong:#cbc8bc;--fg:#171716;--fg-soft:#3d3d3a;--muted:#6e6d67;
  --acc:#171716;--acc-fg:#faf9f6;--ok:#16a34a;--warn:#d97706;--err:#dc2626;
  --canvas-bg:#f7f6f2;
}
body.nord_frost{
  --bg:#232832;--surface:#2c323e;--elev:#333a48;--hover:#394150;--active:#434c5e;
  --line:#3e4656;--line-strong:#566178;--fg:#eceff4;--fg-soft:#c8d0de;--muted:#94a0b5;
  --acc:#88c0d0;--acc-fg:#1d222b;--ok:#a3be8c;--warn:#ebcb8b;--err:#bf616a;
  --canvas-bg:#262b36;
}
*{box-sizing:border-box}
*:focus:not(:focus-visible){outline:none}
*:focus-visible{outline:2px solid var(--line-strong);outline-offset:2px}
body{
  margin:0;background:var(--bg);color:var(--fg);height:100vh;overflow:hidden;
  font:var(--fs)/1.6 "Inter",-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Microsoft YaHei",sans-serif;
  display:grid;grid-template-rows:52px 1fr;font-variant-numeric:tabular-nums;
  -webkit-font-smoothing:antialiased;
}

header{
  display:flex;align-items:center;justify-content:space-between;padding:0 20px;
  border-bottom:1px solid var(--line);background:var(--bg);gap:16px;
}
.brand{display:flex;align-items:center;gap:10px;font-weight:700;font-size:15px;letter-spacing:-0.02em;white-space:nowrap}
.brand-mark{width:20px;height:20px;border-radius:5px;background:var(--fg);color:var(--bg);display:inline-flex;align-items:center;justify-content:center;font-size:11px;font-weight:800}
.tabs{display:flex;align-items:center;gap:4px;height:100%;overflow-x:auto;scrollbar-width:none}
.tabs::-webkit-scrollbar{display:none}
.tab{
  position:relative;background:transparent;border:none;color:var(--muted);height:52px;
  padding:0 13px;cursor:pointer;font:500 13.5px/1 inherit;white-space:nowrap;
  transition:color 150ms cubic-bezier(.22,1,.36,1);
}
.tab:hover{color:var(--fg)}
.tab.active{color:var(--fg);font-weight:600}
.tab.active::after{content:"";position:absolute;left:13px;right:13px;bottom:0;height:2px;background:var(--fg);border-radius:2px 2px 0 0}
.hdr-right{display:flex;align-items:center;gap:6px;white-space:nowrap}
.cmd-btn{
  display:inline-flex;align-items:center;gap:8px;background:var(--surface);border:1px solid var(--line);
  color:var(--muted);padding:6px 10px;border-radius:7px;cursor:pointer;font-size:12.5px;
  transition:border-color 150ms ease,color 150ms ease;
}
.cmd-btn:hover{border-color:var(--line-strong);color:var(--fg)}
kbd{font:500 11px/1 ui-monospace,monospace;padding:2px 5px;border-radius:4px;background:var(--hover);color:var(--muted);border:1px solid var(--line)}

main{display:grid;grid-template-columns:256px 1fr 340px;height:100%;overflow:hidden;transition:grid-template-columns 180ms cubic-bezier(.22,1,.36,1)}
main.side-collapsed{grid-template-columns:256px 1fr 0px}
aside.left{border-right:1px solid var(--line);background:var(--bg);display:flex;flex-direction:column;overflow:hidden}
aside.right{border-left:1px solid var(--line);background:var(--bg);display:flex;flex-direction:column;overflow:hidden}
main.side-collapsed aside.right{display:none}
section.stage{overflow-y:auto;padding:32px 40px 64px}

.rail-head{padding:14px 14px 10px;display:flex;flex-direction:column;gap:10px}
.rail-list{flex:1;overflow-y:auto;padding:4px 10px}
.rail-foot{border-top:1px solid var(--line);padding:10px 14px;display:flex;flex-direction:column;gap:8px}
.seg{display:grid;grid-template-columns:repeat(3,1fr);background:var(--surface);border:1px solid var(--line);border-radius:7px;padding:2px;gap:2px}
.seg button{border:none;background:transparent;color:var(--muted);padding:5px 6px;border-radius:5px;font-size:12.5px;cursor:pointer}
.seg button.active{background:var(--active);color:var(--fg);font-weight:600}

.sess-item{
  padding:10px 11px;border-radius:8px;cursor:pointer;margin-bottom:3px;
  border:1px solid transparent;transition:background-color 140ms ease,border-color 140ms ease;
}
.sess-item:hover{background:var(--hover)}
.sess-item.active{background:var(--surface);border-color:var(--line)}
.sess-title{font-size:13.5px;font-weight:500;color:var(--fg);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sess-sub{display:flex;justify-content:space-between;font-size:12px;color:var(--muted);margin-top:4px}
.mini-bar{height:2px;background:var(--line);border-radius:2px;margin-top:7px;overflow:hidden}
.mini-bar>span{display:block;height:100%;background:var(--fg);opacity:.7}
.cost-foot{font-size:12px;color:var(--muted);padding-top:6px;border-top:1px solid var(--line);display:flex;justify-content:space-between}

.study-col{max-width:780px;margin:0 auto}
.wide-col{max-width:1040px;margin:0 auto}
.view{display:none}.view.active{display:block}
.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.between{display:flex;justify-content:space-between;align-items:center;gap:12px}
.muted{color:var(--muted);font-size:13px}

h1,h2,h3{margin:0;font-weight:700;letter-spacing:-0.02em}
.study-h1{font-size:24px;line-height:1.3}
.study-goal{font-size:14.5px;color:var(--muted);margin-top:6px;line-height:1.55}

button{
  background:var(--surface);color:var(--fg);border:1px solid var(--line);border-radius:7px;
  padding:7px 12px;cursor:pointer;font:500 13px/1.2 inherit;
  transition:background-color 140ms ease,border-color 140ms ease,opacity 140ms ease;
}
button:hover{background:var(--hover);border-color:var(--line-strong)}
button:disabled{opacity:.5;cursor:not-allowed}
button.primary{background:var(--acc);color:var(--acc-fg);border-color:var(--acc);font-weight:600}
button.primary:hover{opacity:.88}
button.ghost{background:transparent;border-color:transparent;color:var(--muted)}
button.ghost:hover{background:var(--hover);color:var(--fg)}
button.danger{color:var(--err);border-color:transparent;background:transparent}
button.danger:hover{background:rgba(239,68,68,.12)}

input,textarea,select{
  width:100%;background:var(--surface);color:var(--fg);border:1px solid var(--line);
  border-radius:7px;padding:9px 11px;font:inherit;transition:border-color 140ms ease;
}
input:focus,textarea:focus,select:focus{border-color:var(--line-strong)}
textarea{min-height:88px;resize:vertical;line-height:1.65}

.step-track{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:10px;margin:22px 0 24px}
@media (max-width:960px){.step-track{grid-template-columns:repeat(2,minmax(0,1fr))}}
.step-node{
  min-width:0;overflow:hidden;padding:11px 13px;border-radius:9px;background:var(--surface);border:1px solid var(--line);
  cursor:pointer;text-align:left;transition:border-color 140ms ease,background-color 140ms ease;
}
.step-node:hover{background:var(--hover);border-color:var(--line-strong)}
.step-node.selected{border-color:var(--fg);background:var(--elev)}
.step-node.verified{border-color:rgba(34,197,94,.42)}
.step-node.repairing{border-color:rgba(245,158,11,.6)}
.step-head{display:flex;align-items:center;justify-content:space-between;font-size:12px;font-weight:600;color:var(--muted)}
.step-head-l{display:flex;align-items:center;gap:6px}
.dot{width:7px;height:7px;border-radius:50%;background:var(--muted);flex-shrink:0}
.dot.active{background:var(--fg)}.dot.verified{background:var(--ok)}.dot.repairing{background:var(--warn)}
.step-caption{font-size:13px;color:var(--fg);margin-top:5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;font-weight:500}

.reading-sheet{padding:24px 0;border-top:1px solid var(--line);border-bottom:1px solid var(--line);margin-bottom:24px}
.md-prose{font-size:var(--prose);line-height:1.72;max-width:66ch;color:var(--fg)}
.md-prose p{margin:8px 0}
.md-prose p:first-child{margin-top:0}
.md-prose p:last-child{margin-bottom:0}
.md-prose strong{color:var(--fg);font-weight:650}
.md-prose code{font:13.5px/1.4 ui-monospace,"JetBrains Mono",monospace;background:var(--elev);border:1px solid var(--line);padding:1px 5px;border-radius:4px}
.md-prose pre{background:var(--surface);border:1px solid var(--line);border-radius:8px;padding:12px 14px;overflow:auto;font:13px/1.6 ui-monospace,"JetBrains Mono",monospace;margin:10px 0}
.md-prose pre code{background:none;border:none;padding:0}
.md-prose ul{margin:8px 0;padding-left:20px}
.md-prose li{margin:4px 0}
.callout{border-left:2px solid var(--fg);padding:6px 0 6px 16px;margin:16px 0 0}
.callout-label{font-size:12.5px;font-weight:600;color:var(--muted);margin-bottom:6px}
.check-box{margin-top:16px;padding:12px 14px;border-radius:8px;background:var(--surface);border:1px solid var(--line);font-size:14.5px;color:var(--fg-soft);line-height:1.65}

.composer{background:var(--surface);border:1px solid var(--line);border-radius:12px;padding:14px 16px;margin-bottom:28px;transition:border-color 150ms ease}
.composer:focus-within{border-color:var(--line-strong)}
.composer textarea{border:none;background:transparent;padding:2px 0 10px;min-height:88px;font-size:15px}
.composer-foot{display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap;padding-top:12px;border-top:1px solid var(--line)}
.conf-inline{display:inline-flex;align-items:center;gap:3px;background:var(--bg);border:1px solid var(--line);border-radius:7px;padding:2px}
.conf-pill{
  padding:4px 8px;border-radius:5px;font-size:12px;cursor:pointer;color:var(--muted);
  transition:background-color 140ms ease,color 140ms ease;user-select:none;
}
.conf-pill:hover{color:var(--fg)}
.conf-pill.active{background:var(--fg);color:var(--bg);font-weight:600}

.turn-item{padding:20px 0;border-bottom:1px solid var(--line)}
.turn-meta{display:flex;justify-content:space-between;font-size:12.5px;color:var(--muted);margin-bottom:10px}
.turn-user{font-size:15px;line-height:1.65;margin-bottom:12px;color:var(--fg)}
.turn-ai{font-size:14.5px;line-height:1.68;color:var(--fg-soft);padding:10px 14px;border-left:2px solid var(--line-strong);background:var(--surface);border-radius:0 8px 8px 0}

.panel-block{background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:18px;margin-bottom:16px}
.grid2{display:grid;grid-template-columns:1fr 1fr;gap:14px}
pre.code{background:var(--bg);border:1px solid var(--line);border-radius:8px;padding:12px 14px;overflow:auto;font:13px/1.6 ui-monospace,"JetBrains Mono",monospace;white-space:pre-wrap;margin:8px 0}
.code-editor-wrap{border:1px solid var(--line);border-radius:9px;overflow:hidden;background:var(--bg);margin-top:10px}
.code-editor-bar{display:flex;justify-content:space-between;align-items:center;padding:8px 12px;border-bottom:1px solid var(--line);background:var(--elev);font-size:12.5px;color:var(--muted)}
.code-editor-wrap textarea{border:none;border-radius:0;background:transparent;font:13.5px/1.65 ui-monospace,"JetBrains Mono",monospace;min-height:150px;padding:12px 14px}
canvas#pad,canvas#imgPad{background:var(--canvas-bg);border:1px solid var(--line);border-radius:8px;width:100%;height:260px;cursor:crosshair;display:block}

.flash-stage{
  max-width:660px;margin:24px auto;background:var(--surface);border:1px solid var(--line);
  border-radius:14px;padding:32px 28px;min-height:240px;display:flex;flex-direction:column;justify-content:space-between;cursor:pointer;
  transition:border-color 150ms ease;
}
.flash-stage:hover{border-color:var(--line-strong)}
.flash-q{font-size:19px;line-height:1.55;font-weight:600}
.flash-a{margin-top:20px;padding-top:18px;border-top:1px solid var(--line);font-size:15.5px;line-height:1.7;color:var(--fg-soft)}

.settings-shell{display:grid;grid-template-columns:210px 1fr;gap:28px;max-width:960px;margin:0 auto}
.settings-nav{display:flex;flex-direction:column;gap:3px}
.snav-btn{text-align:left;background:transparent;border:none;color:var(--muted);padding:9px 12px;border-radius:7px;cursor:pointer;font-size:13.5px}
.snav-btn:hover{background:var(--hover);color:var(--fg)}
.snav-btn.active{background:var(--surface);color:var(--fg);font-weight:600}
.spane{display:none;max-width:680px}.spane.active{display:block}
.field{margin-bottom:14px}
.field label{display:block;font-size:12.5px;color:var(--muted);margin-bottom:6px}
.hidden{display:none!important}

.side-head{padding:14px 16px;border-bottom:1px solid var(--line);display:flex;justify-content:space-between;align-items:center}
.side-body{flex:1;overflow-y:auto;padding:14px 16px}
.side-foot{padding:12px 16px;border-top:1px solid var(--line)}
.bar-bg{height:3px;background:var(--line);border-radius:99px;overflow:hidden;margin:6px 0}
.bar-fg{height:100%;background:var(--fg)}

.modal-bg{position:fixed;inset:0;background:rgba(0,0,0,.62);backdrop-filter:blur(3px);display:none;align-items:flex-start;justify-content:center;padding-top:11vh;z-index:100}
.modal-bg.open{display:flex}
.modal{background:var(--surface);border:1px solid var(--line-strong);border-radius:12px;padding:20px;width:540px;max-width:92vw;box-shadow:0 24px 64px rgba(0,0,0,.5)}
.cmd-hit{padding:10px 12px;border-radius:7px;cursor:pointer;display:flex;justify-content:space-between;align-items:center;gap:12px}
.cmd-hit:hover{background:var(--hover)}
.toast-wrap{position:fixed;right:20px;bottom:20px;display:flex;flex-direction:column;gap:8px;z-index:200}
.toast{background:var(--elev);border:1px solid var(--line-strong);color:var(--fg);padding:10px 14px;border-radius:8px;font-size:13px;box-shadow:0 8px 24px rgba(0,0,0,.4)}
table{width:100%;border-collapse:collapse;font-size:13.5px}
th,td{text-align:left;padding:9px 8px;border-bottom:1px solid var(--line)}
th{color:var(--muted);font-weight:500;font-size:12.5px}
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
    <button class="cmd-btn" onclick="openCmdPalette()"><span>检索</span><kbd>⌘K</kbd></button>
    <button class="ghost" onclick="toggleSideDrawer()" id="sideToggleBtn">侧边追问</button>
    <button class="ghost" onclick="toggleShortcuts()" title="快捷键">?</button>
  </div>
</header>

<main id="appMain" class="side-collapsed">
  <aside class="left">
    <div class="rail-head">
      <button class="primary" style="width:100%;padding:9px" onclick="openNewLessonModal()">新建学习课程</button>
      <div class="seg" id="filterSeg">
        <button class="active" onclick="setFilter('',this)">全部</button>
        <button onclick="setFilter('teaching',this)">教学</button>
        <button onclick="setFilter('practice',this)">练习</button>
      </div>
    </div>
    <div class="rail-list" id="sessionList"></div>
    <div class="rail-foot">
      <div class="between">
        <button class="ghost" style="padding:5px 6px;font-size:12.5px" onclick="genPractice()">图谱出迁移题</button>
        <button class="ghost" style="padding:5px 6px;font-size:12.5px" onclick="toggleFilesPanel()">本地资料</button>
      </div>
      <div id="filesPanel" style="display:none;padding-top:8px;border-top:1px solid var(--line)">
        <input id="filePathInput" placeholder="本地文件 / 目录 / PDF 路径" style="margin-bottom:6px;font-size:12.5px"/>
        <div class="row">
          <select id="fileModeSel" style="width:80px;padding:6px;font-size:12px">
            <option value="ls">ls/read</option>
            <option value="find">find</option>
            <option value="grep">grep</option>
            <option value="pdf">pdf</option>
          </select>
          <input id="fileQueryInput" placeholder="检索词" style="flex:1;padding:6px 8px;font-size:12.5px"/>
          <button onclick="inspectFile()" style="padding:6px 9px">检视</button>
        </div>
        <div id="filePreview" class="muted" style="margin-top:6px;max-height:96px;overflow:auto;word-break:break-all;font-size:12px"></div>
      </div>
      <div class="cost-foot" id="costPill"><span>0 命题</span><span>0 tok · $0.0000</span></div>
    </div>
  </aside>

  <section class="stage">
    <div id="view-learn" class="view active study-col">
      <div class="between" style="align-items:flex-start">
        <div style="flex:1;min-width:0">
          <h1 class="study-h1" id="sessTitle">加载中...</h1>
          <div class="study-goal" id="sessGoal"></div>
        </div>
        <div class="row" style="flex-shrink:0">
          <button class="ghost" onclick="loadPlanTree()">计划树</button>
          <button class="ghost" onclick="loadDemo()">交互演示</button>
          <button class="ghost" onclick="openSteerModal()">纠偏</button>
          <button class="ghost" onclick="exportSessionMd()">导出 .md</button>
        </div>
      </div>

      <div class="step-track" id="stepper"></div>
      <div class="panel-block" id="planTreeCard" style="display:none"></div>
      <div class="panel-block" id="demoCard" style="display:none">
        <div class="between"><strong>实时参数交互演示</strong><div class="row"><span class="muted" id="demoVal"></span><button class="ghost" onclick="document.getElementById('demoCard').style.display='none'">收起</button></div></div>
        <div class="row" style="margin:10px 0">
          <span class="muted">频率 f</span><input type="range" id="demoFreq" min="0.5" max="6" step="0.5" value="2" style="width:150px" oninput="loadDemo()"/>
          <span class="muted">增益 |H|</span><input type="range" id="demoGain" min="0.3" max="1.8" step="0.1" value="1.0" style="width:150px" oninput="loadDemo()"/>
        </div>
        <div id="demoSvgWrap"></div>
      </div>

      <div class="reading-sheet" id="activeStepCard"></div>

      <div class="composer">
        <textarea id="thinkInput" placeholder="先写下你的直觉预测与推导过程，按 ⌘+Enter 提交验证..."></textarea>
        <div class="composer-foot">
          <div class="row">
            <div class="conf-inline" id="confBar" title="标定你对当前推导的真实把握程度">
              <span class="conf-pill" data-c="1">1 猜的</span>
              <span class="conf-pill" data-c="2">2 不稳</span>
              <span class="conf-pill active" data-c="3">3 懂了</span>
              <span class="conf-pill" data-c="4">4 很稳</span>
              <span class="conf-pill" data-c="5">5 讲透</span>
            </div>
            <button class="ghost" id="sttBtn" onclick="toggleDictation()">语音</button>
            <span class="muted" id="providerHint" style="font-size:12px">本地 0-Token</span>
          </div>
          <div class="row">
            <button class="danger" id="abortBtn" style="display:none" onclick="abortTurn()">中止</button>
            <button class="primary" id="submitTurnBtn" onclick="submitTurn()">提交思考 ⌘↵</button>
          </div>
        </div>
      </div>

      <div id="turnHistory"></div>
    </div>

    <div id="view-graph" class="view wide-col">
      <div class="between" style="margin-bottom:16px">
        <div><h2>持久化知识图谱</h2><div class="muted" style="margin-top:4px">跨会话累积的命题与推理链，可直接拖拽节点调整并自动保存坐标</div></div>
        <div class="row">
          <select id="graphLayoutSel" style="width:128px" onchange="saveGraphSettings()">
            <option value="layered">分层布局</option>
            <option value="radial">环形布局</option>
          </select>
          <button onclick="reloadGraph()">刷新</button>
        </div>
      </div>
      <div class="panel-block" id="graphSvgWrap" style="padding:10px;overflow:auto"></div>
      <div class="grid2">
        <div class="panel-block">
          <h3 style="margin-bottom:10px">导入 Markdown 笔记</h3>
          <input id="mdDomain" placeholder="领域标签（如：信号与系统）" style="margin-bottom:8px"/>
          <textarea id="mdInput" placeholder="- 每行一条核心命题，自动提取并建立推理边..."></textarea>
          <button class="primary" style="margin-top:10px" onclick="importNotes()">提取入图</button>
        </div>
        <div class="panel-block">
          <h3 style="margin-bottom:10px">资料来源目录（.md / .txt / .pdf）</h3>
          <input id="folderName" placeholder="来源名称" style="margin-bottom:8px"/>
          <input id="folderPath" placeholder="输入本地目录或 .pdf / .md 路径" style="margin-bottom:8px"/>
          <button onclick="importFolder()">绑定来源并抽取覆盖率</button>
          <div id="folderList" class="muted" style="margin-top:12px"></div>
        </div>
      </div>
      <div class="panel-block">
        <h3 style="margin-bottom:10px">命题节点列表</h3>
        <div id="nodeList"></div>
      </div>
    </div>

    <div id="view-flashcards" class="view study-col">
      <div class="between" style="margin-bottom:16px">
        <div><h2>间隔重复闪卡</h2><div class="muted" id="flashCounter" style="margin-top:4px">按 Space 翻面，按 1-4 评分</div></div>
        <button class="primary" onclick="genFlashcards()">从知识图谱生成</button>
      </div>
      <div id="flashcardStage"></div>
      <div id="flashcardQueue" style="margin-top:16px"></div>
    </div>

    <div id="view-coding" class="view wide-col">
      <div style="margin-bottom:16px"><h2>交互代码题</h2><div class="muted" style="margin-top:4px">编写关键实现并运行结构与边界断言检查</div></div>
      <div id="codingList"></div>
    </div>

    <div id="view-drawing" class="view wide-col">
      <div class="panel-block">
        <div class="between" style="margin-bottom:12px">
          <div class="row">
            <strong>手绘推导板</strong>
            <button class="swatch active" style="background:#e8e8e8" onclick="setInk('#e8e8e8',this)"></button>
            <button class="swatch" style="background:#38bdf8" onclick="setInk('#38bdf8',this)"></button>
            <button class="swatch" style="background:#22c55e" onclick="setInk('#22c55e',this)"></button>
            <button class="swatch" style="background:#f59e0b" onclick="setInk('#f59e0b',this)"></button>
            <select id="brushWidth" style="width:78px;padding:5px"><option value="2">细笔</option><option value="4">中笔</option><option value="7">粗笔</option></select>
          </div>
          <div class="row">
            <label class="muted" style="display:flex;align-items:center;gap:5px;cursor:pointer"><input type="checkbox" id="attachToTurn" style="width:auto" checked/> 附到当前思考</label>
            <input id="drawTitle" placeholder="草图标题" style="width:140px;padding:6px 9px"/>
            <button onclick="undoPad()">撤销</button>
            <button onclick="clearPad()">清空</button>
            <button class="primary" onclick="saveDrawing()">保存</button>
          </div>
        </div>
        <canvas id="pad" width="880" height="260"></canvas>
      </div>
      <div class="panel-block">
        <div class="between" style="margin-bottom:12px">
          <strong>学习者图片上传与 SVG 批注</strong>
          <div class="row">
            <input type="file" id="imgUpload" accept="image/*" style="width:210px;padding:5px"/>
            <button class="primary" onclick="saveAnnotatedImage()">保存带批注图片</button>
          </div>
        </div>
        <canvas id="imgPad" width="880" height="240"></canvas>
        <div id="imageList" style="margin-top:10px"></div>
      </div>
      <div id="drawingList"></div>
    </div>

    <div id="view-notes" class="view study-col">
      <div class="between" style="margin-bottom:16px">
        <h2>随堂结构化笔记</h2>
        <div class="row">
          <button onclick="exportNoteMd()">导出 .md</button>
          <button class="primary" onclick="saveNote()">保存笔记</button>
        </div>
      </div>
      <input id="noteTitle" placeholder="笔记标题" style="margin-bottom:10px;font-weight:600;font-size:15px"/>
      <textarea id="noteBody" style="min-height:440px;font-size:15px" placeholder="# 在此沉淀本节课的关键直觉、反例与公式推导..."></textarea>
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
            <h2 style="margin-bottom:6px">模型接入与加密保险库</h2>
            <p class="muted" style="margin:0 0 20px">按所选 Provider 自动展示所需字段；API Key 仅写入系统加密保险库，绝不回显明文</p>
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
              <div class="field" id="fieldBaseUrl"><label>Base URL</label><input id="setBaseUrl" placeholder="https://api.openai.com/v1"/></div>
              <div class="field" id="fieldModel"><label>模型名称（Model ID）</label><input id="setModel" placeholder="claude-sonnet-4-20250514"/></div>
              <div class="field" id="fieldCliBin"><label>本地 CLI 可执行路径</label><input id="setCliBin" placeholder="claude"/></div>
              <div class="field" id="fieldHeaders"><label>自定义请求头 JSON</label><input id="setHeaders" placeholder='{"X-Org":"nexa"}'/></div>
            </div>
            <div class="row" style="margin-bottom:22px">
              <button class="primary" onclick="saveProviderSettings()">保存设置</button>
              <button id="btnTestProvider" onclick="testProvider()">测试连接 / CLI 检测</button>
              <button id="btnDiscoverModels" onclick="discoverModels()">拉取可用模型</button>
              <span class="muted" id="providerTestMsg"></span>
            </div>
            <div id="vaultSection" style="padding-top:18px;border-top:1px solid var(--line)">
              <h3 style="margin-bottom:8px">官方 API Key（加密存储，绝不回显明文）</h3>
              <div class="row">
                <input id="setApiKey" type="password" placeholder="粘贴 API Key（存入保险库后立即清空输入框）" style="flex:1"/>
                <button class="primary" onclick="saveApiKey()">存入保险库</button>
              </div>
              <div class="muted" id="vaultStatus" style="margin-top:8px"></div>
            </div>
          </div>

          <div class="spane" id="spane-prompts">
            <h2 style="margin-bottom:6px">系统提示词覆写</h2>
            <p class="muted" style="margin:0 0 18px">按教学阶段角色在线定制系统提示词，随时一键恢复默认</p>
            <div id="promptList"></div>
          </div>

          <div class="spane" id="spane-appearance">
            <h2 style="margin-bottom:16px">外观与语音听写（STT）</h2>
            <div class="field"><label>主题预设</label>
              <select id="setTheme">
                <option value="obsidian_dark">Matte Carbon（暗曜石）</option>
                <option value="paper_light">Warm Paper（暖纸张）</option>
                <option value="nord_frost">Nord Frost（极光灰）</option>
              </select>
            </div>
            <div class="grid2">
              <div class="field"><label>强调色</label><input id="setAccent" type="color" value="#e8e8e8" style="height:38px;padding:3px"/></div>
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
            <h2 style="margin-bottom:16px">插件管理与自定义扩展</h2>
            <div id="pluginList" style="margin-bottom:20px"></div>
            <div style="padding-top:16px;border-top:1px solid var(--line)">
              <h3 style="margin-bottom:10px">注册自定义插件</h3>
              <div class="row">
                <input id="newPlugId" placeholder="插件 ID" style="width:130px"/>
                <input id="newPlugName" placeholder="插件名称" style="flex:1"/>
                <button class="primary" onclick="registerPlugin()">注册</button>
              </div>
            </div>
          </div>

          <div class="spane" id="spane-costs">
            <h2 style="margin-bottom:16px">费用与上下文压缩明细</h2>
            <div id="costTableWrap"></div>
          </div>
        </div>
      </div>
    </div>
  </section>

  <aside class="right">
    <div class="side-head">
      <strong style="font-size:13.5px">侧边追问</strong>
      <div class="row">
        <button class="ghost" style="padding:4px 7px" onclick="openNewThreadModal()">+ 支线</button>
        <button class="ghost" style="padding:4px 7px" onclick="stopSideThread()">停止</button>
        <button class="ghost" style="padding:4px 7px" onclick="toggleSideDrawer()">×</button>
      </div>
    </div>
    <div style="padding:10px 16px;border-bottom:1px solid var(--line)">
      <div id="sideThreadBar" class="row" style="gap:4px"></div>
      <div id="sideBudgetWrap" class="muted" style="margin-top:8px;font-size:12px"></div>
    </div>
    <div class="side-body" id="sideQList"></div>
    <div class="side-foot">
      <textarea id="sideQInput" style="min-height:68px;margin-bottom:8px" placeholder="对当前步骤随时追问，不打断主线..."></textarea>
      <button class="primary" style="width:100%" onclick="askSide()">发送侧边追问</button>
    </div>
  </aside>
</main>

<div class="modal-bg" id="cmdModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <input id="cmdInput" placeholder="搜索课程、知识图谱命题、对话正文、侧边追问或随堂笔记..." style="font-size:14.5px;margin-bottom:10px"/>
    <div id="cmdResults" style="max-height:320px;overflow:auto"></div>
  </div>
</div>

<div class="modal-bg" id="actionModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <h3 id="actionModalTitle" style="margin-bottom:12px"></h3>
    <input id="actionModalInput" style="margin-bottom:14px"/>
    <div class="between">
      <span class="muted" style="font-size:12px">按 Enter 确认 · Esc 取消</span>
      <div class="row"><button onclick="closeModals()">取消</button><button class="primary" onclick="confirmActionModal()">确认</button></div>
    </div>
  </div>
</div>

<div class="modal-bg" id="shortcutsModal" onclick="closeModals()">
  <div class="modal" onclick="event.stopPropagation()">
    <div class="between" style="margin-bottom:12px"><h3>快捷键速查</h3><button class="ghost" onclick="closeModals()">关闭</button></div>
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
