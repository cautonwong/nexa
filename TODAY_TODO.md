# Nexa 今日大活研发待办（Desktop UI/UX 专业化路线图）

基于对 **Linear、Raycast 2.0、Zed、Blender、Figma、Saleae Logic 2、VS Code** 以及 **Evil Martians 2026 DevTool UX / WCAG 2.2 / RAIL 延迟预算** 的深度调研，本清单将专业 PC 软件的 UI/UX 护城河拆解为三波可落地工程大活：

## Wave 1 — 交互质感与延迟护城河（已落地 `v12.0.0`）

- [x] **T1.1 — Frecency 上下文命令面板与快捷键教练（`nexa-command::frecency`）**
  - 参考 Raycast + Linear：实现模糊子序列匹配（返回高亮字符索引）、指数衰减 Frecency 排序、当前工作区/面板上下文加权（Context Boost）、内联快捷键提示（让学习快捷键成为使用副产品）及快捷键掌握率统计。
- [x] **T1.2 — 原生质感发布门禁 + WCAG 2.2 焦点防遮挡审计（`nexa-gpui::ux_audit`）**
  - 参考 Raycast 2.0 Native-Feel Audit + WCAG 2.2 SC 2.4.12：自动化拦截 Web 廉价感反模式（列表行 `cursor: pointer`、切页淡入淡出动画、弹窗打断非阻塞状态、忽略系统强调色、数据表缺少 `tabular-nums`、冷启动 `>150ms`、输入响应 P75 `>100ms`），并用几何相交算法硬校验键盘焦点绝不被吸顶工具栏/浮层遮挡。
- [x] **T1.3 — 乐观 UI 状态队列与慢任务 ETA 流式追踪（`nexa-runtime::optimistic`）**
  - 参考 Linear `<50ms` Local-First 交互 + Evil Martians 慢任务准则：`OptimisticStore` 本地瞬时响应并在服务端拒绝时精准回滚且自动重放后续乐观编辑；`SlowJobTracker` 支持分片结果实时流式呈现、吞吐率诚实 ETA 计算与无阻塞即时取消。

## Wave 2 — 高密度视觉系统与上下文检查器（规划中 `v12.5.0`）

- [ ] **T2.1 — DTCG 语义设计令牌引擎（`nexa-theme::dtcg`）**：支持 Design Tokens Community Group 标准 JSON 导入导出、系统强调色动态派生、高对比度主题自动补全与 `tabular-nums` / 等宽工程字体阶梯。
- [ ] **T2.2 — Figma/Xcode 式上下文属性检查器（`nexa-gpui::inspector`）**：右侧检查器根据当前选中对象（表计寄存器 / ELF 符号 / SQL 表 / MCP 工具）动态切换属性表单，支持“UI 简洁开关 + 底层 CLI/JSON 一键复制”双层渐进披露。
- [ ] **T2.3 — 非阻塞 Toast / 状态栏进度条协议（`nexa-gpui::notifications`）**：引入 Blender 式底部状态栏任务胶囊与可撤回（Undo）轻提示队列，彻底消灭非破坏性操作的模态弹窗打断。

## Wave 3 — 旗舰应用实景打磨与多窗协作（规划中 `v13.0.0`）

- [ ] **T3.1 — `nexa-meter-studio` 高密度实时波形 + 慢扫描 ETA 接入**：将 `SlowJobTracker` 与 `tabular-nums` 规范接入 DL/T645 & DLMS 批量抄表，支持 20+ 寄存器同屏无抖动刷新与一键中止重跑。
- [ ] **T3.2 — 多窗口分离与工作区预设快照（`nexa-workspace::presets`）**：支持 Blender/Photoshop 式命名工作区（如“调试模式 / 抓包模式 / 压测模式”）一键切换与一键重置到已知良好默认布局。
- [ ] **T3.3 — `nexa-cli ux-audit` 发布前自动质检命令**：将 `audit_native_feel`、`audit_theme_contrast`、`audit_a11y_tree`、`audit_focus_not_obscured` 串联成单条 CI 门禁命令，不达 80 分自动阻断发版。
