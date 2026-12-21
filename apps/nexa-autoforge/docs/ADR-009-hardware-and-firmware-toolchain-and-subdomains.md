# ADR-009：硬件设计（EE/PCB）与固件设计（FW）细分子领域及无头工具链选型

| 字段 | 内容 |
| --- | --- |
| 状态 | 已提议（Proposed） |
| 日期 | 2026-12-19 |
| 关联需求 | PRD v1.2、BOT-CATALOG-full-matrix-v2.md（硬件域与固件域独立 Bot） |

## 1. 背景（Context）

继结构设计域完成 12 个细分子领域拆分与工具链定型（`ADR-008`）后，硬件（EE/PCB/RF/EMC）与固件（FW/Algo/Sec）同样存在“桌面闭源商业软件 vs. Linux Docker 无头自动化引擎”的选型冲突，以及不同子领域规则混杂的问题。本决策文档定义硬件域与固件域的**细分子领域清单、分层工具链选型、自动验证门禁及商业软件协作边界**。

## 2. 硬件设计域（EE / PCB）细分子领域与工具链

### 2.1 硬件 10 大细分子领域

| 编号 | 细分子领域 | 核心职责与产出 | 典型自动化验证 | 对应 Bot |
| --- | --- | --- | --- | --- |
| E01 | 系统框图与电源树（Power Tree） | 供电架构（电池/USB/AC-DC）、LDO/DCDC 选型、静态漏电与续航预算 | Python 电源树效率与续航脚本 | EEBot |
| E02 | 元器件选型与替代料（AVL / BOM） | 封装、温宽、耐压、MOQ、交期、二供替代料与停产风险 | 立创/DigiKey/1688 库存与单价 API 校验 | SupplyChainBot |
| E03 | 模拟前端与传感器接口（AFE） | 称重/电压/电流/光电采集调理、滤波、基准源与 ADC 匹配 | ngspice 频响/噪声/直流工作点仿真 | EEBot |
| E04 | 原理图与保护电路（Schematic） | MCU 最小系统、防反接、ESD/TVS/保险丝、上下拉、时序复位 | SKiDL 网表生成 + KiCad CLI ERC | EEBot |
| E05 | PCB 叠层与高速/阻抗布线 | 2/4/6 层叠层、差分对等长、阻抗控制、回流路径、热焊盘 | KiCad CLI DRC + 间距/阻抗脚本检查 | PCBBot |
| E06 | 射频与天线净空（RF / Antenna） | BLE/Wi-Fi/蜂窝匹配网络、天线净空区（Keep-out）、屏蔽罩 | 净空几何规则检查 + 链路预算计算 | RFBot |
| E07 | EMC / EMI 与安规爬电 | 共模/差模滤波、磁珠/电容退耦、高压电气间隙与爬电距离 | 规则表扫描 + 敏感走线长度检查 | EMCSafetyBot |
| E08 | PCB 可制造性与拼板（DFM） | 线宽/线距、过孔塞孔、钢网开孔、邮票孔/V-Cut、丝印防叠 | Gerber / 钻孔 / 坐标文件规则校验 | PCBBot |
| E09 | 可测性与产测点（DFT / ICT / FCT） | SWD/JTAG/UART 烧录口、Pogo Pin 测试点覆盖率、电源短接检测 | 测试点坐标与网络覆盖率脚本 | DFMTestBot |
| E10 | 全球认证与专利预审（Compliance） | FCC/CE/SRRC/UL/RoHS/UN38.3 认证路径与外观/电路专利规避 | 法规库矩阵检查 + 禁限用物质核对 | ComplianceBot |

### 2.2 硬件工具链分层选型

| 工具 / 引擎 | AutoForge 定位 | 是否必用 | 运行环境 | 说明 |
| --- | --- | --- | --- | --- |
| KiCad 8/9（kicad-cli）+ SKiDL + ngspice | 核心自动化主干（单一事实源） | 必用 | Linux Docker 无头沙箱 | 纯文本 .kicad_sch/.kicad_pcb/.py 天然支持 Git Diff、ERC/DRC 批处理、STEP/Gerber/BOM 自动导出 |
| 嘉立创 / JLCPCB / DigiKey BOM API | 供应链与工艺约束源 | 必用 | 控制面代理 API | 自动拉取真实价格、库存与最小线宽/过孔工艺能力 |
| Altium Designer / Cadence Allegro | 传统团队互操作 / 最终签核 | 可选（外部节点） | 人工桌面 / Windows 节点 | 不作为云端并发主干；通过 KiCad 双向导入导出（或 IPC-2581/ODB++/STEP）完成交付与高级 SI/PI 仿真复核 |

## 3. 固件设计域（FW）细分子领域与工具链

### 3.1 固件 10 大细分子领域

| 编号 | 细分子领域 | 核心职责与产出 | 典型自动化验证 | 对应 Bot |
| --- | --- | --- | --- | --- |
| F01 | 启动链与硬件抽象（Boot / BSP） | 时钟树、中断向量表、PinMap 头文件、GPIO/I2C/SPI/UART/ADC 驱动 | 交叉编译零警告 + 寄存器/引脚冲突检查 | FWBot |
| F02 | RTOS 调度与并发架构 | 任务优先级、队列/互斥量、防死锁、ISR 最小化、看门狗策略 | 静态分析（cppcheck/clang-tidy）+ 栈水位检查 | FWBot |
| F03 | 低功耗与电源管理（PM） | 休眠/深睡模式、唤醒源配置、外设断电时序、电池电量估算 | 仿真状态机功耗估算 + HIL 电流曲线断言 | FWBot / QAHILBot |
| F04 | 无线通信与协议栈 | BLE/Wi-Fi/MQTT/CoAP/Modbus/Protobuf 编解码、断线重连与缓存 | 协议 fuzz 测试 + Mock Broker 联调 | FWBot |
| F05 | 存储、掉电保护与日志 | Flash 分区表、KV 存储、掉电原子写、磨损均衡与故障黑匣子 | 异常掉电模拟注入单元测试 | FWBot |
| F06 | Bootloader 与安全 OTA | 双分区（A/B Bank）升级、断点续传、签名校验、启动失败自动回滚 | 损坏镜像注入与回滚自动化测试 | FWBot / SecBot |
| F07 | 信号处理与边缘算法 | 去抖、滑动/卡尔曼滤波、自动校准、状态机与 TinyML 量化 | Python/C 基准数据集回放与精度/耗时门禁 | AlgoBot |
| F08 | 固件安全（Secure FW） | 安全启动、Flash 读保护、密钥安全存储、TLS/mTLS、防重放 | Gitleaks / Semgrep / 依赖 CVE 扫描 | SecBot |
| F09 | 产测固件与烧录规范（MFG FW） | 工厂一键自检指令（AT/UART）、SN/MAC/证书写入、老化测试模式 | 产测脚本与响应协议契约校验 | DFMTestBot |
| F10 | 仿真与真机回归（SIM / HIL） | 无真机虚拟外设注入、真机自动化烧录、功耗/波形/长稳回归 | Renode / QEMU / 本地 HILRunner | QAHILBot |

### 3.2 固件工具链分层选型

| 工具 / 引擎 | AutoForge 定位 | 是否必用 | 运行环境 | 说明 |
| --- | --- | --- | --- | --- |
| GCC（arm-none-eabi-gcc）+ CMake/Ninja + ESP-IDF/Zephyr/PlatformIO | 核心构建主干 | 必用 | Linux Docker 无头沙箱 | 100% 开源、秒级增量编译、极易在 CI 并发运行 |
| Unity/CMock/CppUTest + Renode/QEMU | 无真机闭环验证底座 | 必用 | Linux Docker 无头沙箱 | 先在纯软件沙箱跑通单测、边界故障注入与协议闭环 |
| clang-tidy / cppcheck / bloaty | 静态质量与 Flash/RAM 门禁 | 必用 | Linux Docker 无头沙箱 | 拦截未初始化变量、缓冲区越界与内存超限 |
| Keil MDK / IAR EWARM | 特定老芯片/车规兼容适配器 | 可选（外部节点） | 仅限本地授权节点 | 仅在目标 MCU 无开源 GCC 支持或客户硬性认证要求时挂接 |
| HILRunner（J-Link/ST-Link + 继电器 + 程控电源） | 物理真机与功耗验收台 | 可选（强烈推荐） | 本地工位轻量守护进程 | 自动拉取 PR 产物烧录、采集实测电流波形并回传 Gate 2.5 |

## 4. 跨学科联动规则（硬 ↔ 固 ↔ 结）

1. **`EEBot`** **修改** **`hardware_pinmap`**：自动触发 `FWBot` 重新生成 `board_pinmap.h`、交叉编译并跑 `Renode` 仿真。

2. **`PCBBot`** **修改板框/安装孔/限高**：自动导出 `STEP` 并触发 `LayoutStackupBot` / `EnclosureDFMBot` 跑 3D 干涉检测。

3. **`RFBot`** **变更天线净空区**：自动同步约束给 `PCBBot`（禁止铺铜）与 `ToolingCMFBot`（外壳对应区域禁用金属漆/镀层）。

4. **`AlgoBot`** **更新滤波或模型导致 Flash/RAM 涨幅 >10%**：自动触发 `FWBot` 与 `EEBot` 复核芯片容量与功耗预算。

## 5. 影响与缓解措施（Consequences）

- **正面**：彻底打通“需求 → 结构（M01–M12） → 硬件（E01–E10） → 固件（F01–F10） → 软件 → 产测 → 运维”的全栈无头自动化主干，所有源码/网表/CAD 脚本全部可 Git Diff 与对抗式审查。

- **负面与缓解**：完全自动化的 PCB 布线和 RF 匹配在复杂多层板场景仍可能不如资深工程师。缓解：将 `PCBBot`/`RFBot` 输出严格置于 **Gate 2.5（投板前人工签核）** 之前，AI 负责完成 80–90% 布局布线草案、规则检查与 BOM/DFM 准备，关键射频与高速信号由硬件工程师在签核环节最终拍板。
