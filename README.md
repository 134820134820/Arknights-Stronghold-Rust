<div align="center">

<img src="https://gist.githubusercontent.com/134820134820/67fc3f32731714bf92d040f6b1d9cc9c/raw/banner.svg" alt="Arknights Stronghold Rust" width="100%" />

[![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B_(Edition_2024)-b7410e?style=flat-square&logo=rust&logoColor=white)](Cargo.toml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-2563eb?style=flat-square)](LICENSE)
[![Season](https://img.shields.io/badge/Season-act3autochess%40V3__1__1_(2.8.01)-0f766e?style=flat-square)](#环境与数据准备)
[![Release](https://img.shields.io/badge/Release-v0.2.2-4f46e5?style=flat-square)](../../releases/tag/v0.2.2)

<p>
  <a href="#背景">背景</a> ·
  <a href="#v022-更新">v0.2.2 更新</a> ·
  <a href="#性能实测">性能</a> ·
  <a href="#环境与数据准备">数据与运行</a> ·
  <a href="#整局对接协议json-lines">接口</a> ·
  <a href="#仓库结构">结构</a>
</p>

</div>

> [!NOTE]
> 本项目为非官方同人技术项目，与鹰角网络（Hypergryph）、Yostar 及相关方无任何关联。源码采用 `GPL-3.0-or-later` 许可；外部赛季数据版权归原权利人所有、不在 GPL 授权范围内，仅限学习与个人非商业使用。完整条款见 [LICENSE](LICENSE)、[UPSTREAM-NOTICE.md](UPSTREAM-NOTICE.md) 与 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

---

## 背景

自己在做《明日方舟》卫戍协议 AI 相关的项目，原本基于 JS 的网页模拟器很适合玩，但拿来跑批量对局推演、站位搜索或强化学习训练时速度很快会成为瓶颈。因此把底层的战斗引擎和完整 1–4 席对局状态机用 Rust 重写并做了性能优化，再把这套纯粹的模拟器核心开源出来，方便有同样需求的同行直接使用。对局支持单场战斗（30 帧/秒确定性推演）、1–4 席完整对局（含单人规程与四人同盟）、合法动作生成与校验以及内存快照分叉，到需要决策时停下等待外部输入，外面可以自由接规则策略、搜索或 RL 框架。

项目最初期从 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 获得了很大启发与起步参考——上游能把如此庞杂的卫戍协议玩法完整复刻出来本身非常厉害。不过在后续面向 AI 训练与实机对齐的过程中，我们结合实机对局表现对机制与边界做了大量独立核对和修正，整体口径更偏向实机，因此在部分细节和结算上会与原版 JS 模拟器存在刻意差异，属于正常现象。

## v0.2.2 更新

在 `v0.2.1` 基础上大幅提升战斗引擎与首领战实机保真度（继续直接沿用 [`v0.2.0`](../../releases/tag/v0.2.0) 公开数据包，无需重下数据）：

- **开局预刷怪窗口与敌人出生延迟**：新增 `leadIn` 开局前置窗口（实机时钟下按 `2.0 + 0.1 × round + 0.5` 秒推算），窗口内错峰部署开局干员，费用回复于波次启动前 `0.5s` 解锁，开局模式切换效果与波次按窗口对齐启动；新增敌人出生延迟（`bornDelay`）机制与可选外置叠加表 `season/bornDelay.json`（与 `attackTiming` / `skillBegin` / `skillLayers` 同口径，缺失时默认 `0`），敌人在出生延迟期间不移动、不攻击（登场技除外）但可被阻挡、选中与受击。
- **首领技能时序与召唤物保真**：
  - **鳗鱼**：放电改为替代普攻施法（含施法事件与慢速倍率缩放，眩晕/沉默下继续推进空闲冷却），修正目标碰撞半径与强化攻击间隔重置。
  - **量变之械**：小队召唤改为替代普攻施法、普攻弹道速度对齐 `4 格/秒`、召唤零件继承回合血量倍率并优先前往目标干员格、板甲在出生延迟期间保持等待。
  - **鹿 / 狮 / 管风琴 / 昆图斯 / 舵手 / 茧**：技能命中对齐实际攻击事件落点（被打断时取消未结算事件）、鹿/狮自毁扣血移至施法结束结算、舵手炮弹按飞行速度结算并取消被计数的命中、所有首领召唤物与子代敌人完整继承回合倍率。
- **寻路平滑、追击与仇恨修复**：寻路直线平滑补齐拐角与窄矩形清空校验；莱塔尼亚召唤物改为按最高仇恨追击目标格（到达后重置追踪）；敌方仇恨排序确保干员与装置优先于友方敌人类召唤物；禁止敌方选中不可攻击的道具/装置类召唤物。
- **伤害类型与结算修正**：骨刃（`acarm133`）伤害标记为 `Addition` 类型、保留赛季协同的 `Buff` / `Splash` / `Addition` 伤害类型；被计数盾取消或拒绝的命中不再触发命中后回调；补齐 `boss_template` 悬空校验与单人旧表缺项保护。工作区单元测试增至 **136 项**。

## v0.2.1 更新

在 `v0.2.0`（`act3autochess@V3_1_1` / `2.8.01`）基础上，补齐一批实机时钟、难度倍率与规则对齐修复（直接沿用 [`v0.2.0`](../../releases/tag/v0.2.0) 公开数据包，无需重下数据）：

- **实机倍速时钟与倒计时校准**：普通波与联合战按 `2.0×` 局内推进，首领战按 **`1.5×`** 推进（120s 倒计时对应 180s 局内时间后每秒扣血，可通过 `SIMCORE_COMBAT_TIME_SCALE=2` 切回统一 2× 口径对照）；同步校准 R7 倒计时（`70s`）与联机联合战倒计时（`40s / 60s / 80s`）。
- **单人 9–20 难敌人倍率拟合**：在不改动赛季表的前提下，当数据包中单人 15–20 难仍沿用重复旧表时，按联机锚点（`8 / 13 / 19 / 20`）对单人 9–20 难做逐回合几何插值（1–8 难与领袖血池保持原表；因 9 难起点锚定联机标准行，8→9 难在部分回合存在已知倍率非单调，支持 `SIMCORE_SOLO_SCALE=shipped` 切回原表或 `SIMCORE_SOLO_SCALE_SHIFT` 偏移）。
- **可配置干员潜能与养成（`BoxProfile`）**：CLI 启动时自动读取 `SIMCORE_BOX_PROFILE=<path|auto>` 按稀有度/单干员配置潜能（1–6）与养成档位（0–3）（作为 Rust 库调用时可按需显式调用 `load_box_profile_from_env`），配合 `SIMCORE_BOX_JITTER=1` 开启按局种子确定性微扰动；未命中席位 `ops` 与 `BoxProfile` 时，也支持通过 `SIMCORE_DEFAULT_POTENTIAL` / `SIMCORE_DEFAULT_CULTIVATE` 设置全局默认值（优先级：席位 `ops` > `BoxProfile` > 环境变量默认值）。示例配置：`{"by_rarity":{"6":{"potential":1,"cultivate":0,"cultivate_range":[0,1]}},"overrides":{}}`。
- **2.8.01 规则与接口更新**：修复亡语召唤怪漏算、规程指令草稿抽选、禁用核心盟约拦截、默认兜底策略修正为阿米娅（`band_amiya`），以及拒绝无对应波次模板（或模板缺失）的非法领袖；满槽干员的消耗品装备保护已统一接入 `equip`、合法动作枚举与新增的 `Match::can_equip` 辅助校验。Rust 库接口变更：`waves::build_boss_wave` 返回值改为 `Result<Wave, String>`，`PlayerState` 新增 `box_seed` 字段。

## v0.2.0 更新（2.8.01）

当前版本对应国服 **`2.8.01`（`act3autochess@V3_1_1`）** 赛季更新，相比 [`v0.1.0`](../../releases/tag/v0.1.0)（`2.7.91` / `act3autochess@V3_1`）主要补全与对齐了：

- **新干员与召唤物机制**：补全 2.8.01 更新涉及的干员技能、模组与召唤物结算逻辑（如镜匠/卡尔顿、诗怀雅、白铁、异格银灰相关结算与触发）。
- **赛季特质与战斗规则**：对齐双盟约特质触发与层数上限、元素暴走结算、主场/支援场宝箱收益与飞行单位交互、伊比利亚指令费用与出牌费用规则，以及新规程下移除回合移速/攻速加成等变更。
- **非战斗格校验修复**：统一收紧备战区与装备槽（`tile_achand` / `tile_acbag`）的战斗格判定，修复部分干员召唤物、飞行落点或场地装置落入非战斗槽位的边界问题。
- **接口与测试**：保留主要 `Session`、CLI 与 JSON-lines 接口（底层 `prepare_player_rows` / `LoadEffects` 回调新增了 1 个版本开关布尔参数，运行需匹配本版 `act3autochess@V3_1_1` 数据目录）；工作区 118 项单元测试全部通过。

## 性能实测

以下均为桌面端 Windows 单核、`--release` 构建、数据加载完成后的实测参考（测于 `v0.1.0` / `2.7.91` 基准；`v0.2.0` 配套公开数据下同参数单人 20 局同为 427 步、四人 5 局为 496 步）：

| 评测场景 | 测试规模 | 实测速度 | 备注 |
| --- | --- | ---: | --- |
| **单场战斗核心** | `simcore bench`，33 场 × 10 轮 = 843,260 帧（含建场与结算） | **2.66 µs/帧**<br>（**~37.6 万帧/秒**） | 同盘面相比原 JS 战斗核心快约一个数量级 |
| **完整整局（单人）** | `simcore bench-match`，随机策略 20 局（427 步，含全量动作枚举） | **0.25 s**<br>（**~1,730 步/秒**） | 约 `0.012 s/局` |
| **完整整局（四人）** | `simcore bench-match`，随机策略 5 局（484 步，含全量动作枚举） | **0.37 s**<br>（**~1,320 步/秒**） | 约 `0.074 s/局` |

## 环境与数据准备

1. **工具链**：需要 **Rust 1.88+**（支持 Rust 2024 edition 与 `let chains`，实测 `rustc/cargo 1.99.0` 通过）。
2. **赛季数据目录（`--data <DIR>`）**：
   源码只包含规则与结算逻辑，不含游戏数据文件。`cargo test --release --locked --workspace` 的 136 项单元测试可直接运行、不依赖外部数据；运行 `simcore` 整局或战斗命令时，可直接下载 [`v0.2.0`](../../releases/tag/v0.2.0) Release 附带的 `act3autochess-v3_1_1-data.tar.gz`（`1.61 MiB`，SHA-256: `e7113243e76597224c7587e3523337cec132f19618bc5601987c5dadc69298a4`）并在仓库根目录解压（`tar -xzf act3autochess-v3_1_1-data.tar.gz`，解压后即得到 `./data/`），或自行提供匹配 `act3autochess@V3_1_1`（2.8.01）的数据目录（含 `format: 2` 的 `battle.json` 与 16 份核心 `season/*.json`；若未提供可选的 `attackTiming` / `skillBegin` / `skillLayers` / `bornDelay`，启动时会给出提示并自动替换为默认数值/规则估算，部分帧级细节可能与真机略有偏差）。

<details>
<summary>查看数据目录结构（1 份战斗包 + 16 份核心赛季 JSON）</summary>

```text
data/
├── battle.json          # 战斗引擎打包定义（defs / stages / effect 等）
└── season/              # 16 份核心赛季与对局 JSON（可选表缺失时启动提示并替换为默认数值）
    ├── backups.json
    ├── bands.json
    ├── bonds.json
    ├── bosses.json
    ├── chess.json
    ├── choices.json
    ├── config.json      # 需匹配 act3autochess@V3_1_1 且含 4 个多人模式配置
    ├── effects.json
    ├── enemies.json
    ├── factions.json
    ├── garrisons.json
    ├── items.json
    ├── stages.json
    ├── tokens.json
    ├── tuning.json
    └── waves.json
```

</details>

## 快速开始

### 编译与测试

```bash
cargo build --release --locked --bin simcore
cargo test --release --locked --workspace
```

### 常用命令

```bash
# 1. 跑单场战斗（从标准输入读入一份战斗配置 field.json）
./target/release/simcore battle --data ./data < field.json

# 2. 单场战斗测速（同一配置重跑 10 次）
./target/release/simcore bench --data ./data --runs 10 < field.json

# 3. 完整整局测速（随机策略，4 席、难度 2、种子从 1 起跑 5 局）
./target/release/simcore bench-match --data ./data --seats 4 --tier 2 --seed 1 --runs 5

# 4. 启动整局交互服务（stdin/stdout 逐行 JSON）
./target/release/simcore match --data ./data
```

Windows PowerShell 下读入文件把 `< field.json` 换成管道即可：

```powershell
Get-Content field.json -Raw | .\target\release\simcore.exe battle --data .\data
```

- **单场输入 `field.json`**：直接传包含 `kind`、`version`、`stageId`、`rect`、`seed`、`players`、`spawns` 等字段的战斗对象。输出包含 `frames`（30 帧/秒）、`leaks`（计入结算的漏怪数）、`damage`、逐席结果（`result.perPlayer`）以及 `victory`（普通场清场且零漏怪为胜，Boss 场以共享血池归零为胜；整局胜负由对局结算决定）。

<details>
<summary>查看最小可运行 field.json 示例（空场 / 单敌带路线）</summary>

空场最小输入（用于快速校验运行环境）：

```json
{"kind":"normal","version":"act3autochess@V3_1_1","seed":1,"stageId":"act3autochess_m01","rect":{"r0":9,"r1":12,"c0":2,"c1":10},"players":[{"playerId":"p0"}],"spawns":[]}
```

带一名敌人与显式起终点的最小战斗输入（会完整走完路径并结算）：

```json
{"kind":"normal","version":"act3autochess@V3_1_1","seed":1,"stageId":"act3autochess_m01","rect":{"r0":9,"r1":12,"c0":2,"c1":10},"players":[{"playerId":"p0"}],"spawns":[{"enemyKey":"enemy_1000_gopro_2","time":0,"route":{"start":{"row":9,"col":2},"end":{"row":9,"col":10}}}]}
```

</details>

### 运行自带的最小示例

仓库提供 Rust 和 Python 两份最小随机策略示例，用来演示接口接入方式：

```bash
# Rust 示例：参数依次为 <数据目录> [席位数] [起始种子] [局数] [难度1..4]
cargo run --release --example random -- ./data 4 1 5 2

# Python 示例（经由 JSON-lines 子进程驱动，零第三方依赖）
python examples/random_policy.py ./target/release/simcore ./data 4
```

## 整局对接协议（JSON-lines）

运行 `simcore match --data <DIR>` 后，程序从标准输入**每行读入一条 JSON 请求**，向标准输出**返回一行 JSON 结果**，适合 Python / Node / Go 等任意语言通过管道接入。

先发一条开局请求：

```json
{"op":"reset","seed":1,"tier":2,"seats":4}
```

- `tier` `1`–`4` 对应多人规则的标准 / 险境 / 绝境 / 终极，可用 `1`–`4` 席。
- 跑单人规程时，用数据中的 `mode` 代替 `tier`，例如：`{"op":"reset","seed":1,"mode":"mode_single_20","seats":1}`。
- 可选 `profiles` 按席位传入自定义配置（`loadout`、`ops`、`notOwned`、`diy`）。其中 `diy` 以槽位 ID 为键，值为 `{ "charId", "skillIndex", "uniEquipId"? }`，开局时会在合规组合里做携带选择。
- 每次成功 `reset` 会开启新根会话（`session: 0`）并释放此前所有分支。

`reset`、`observe`、`step`、`clone` 成功时默认返回 `session`（会话句柄，根会话为 `0`）、`state`（对局/各席玩家/库存/装备债/时钟）、`decision`（`id`、`seat`、`kind`）、`legal`（当前合法动作数组）、`done` 与 `result`（终局结算）。动作涵盖选盟约、选卡、选悬赏、商店买卖/刷新/冻结/升级、领奖、指令与目标、装备与替换、棋子与召唤物移动及朝向、结束整备等。

| 请求示例 | 说明 |
| --- | --- |
| `{"op":"observe"}` | 查看当前状态（可加 `"session": N`） |
| `{"op":"step","id":1,"action":["infoReady"]}` | 提交动作；`id` 必须匹配当前回复的 `decision.id`，非法动作返回 `{"error":...}` 且不破坏原状态 |
| `{"op":"clone"}` | 从当前决策点做内存快照分叉，返回新的 `session` 句柄（适合试算/搜索） |
| `{"op":"clone","seed":42}` | 分叉并替换新分支的随机种子 |
| `{"op":"drop","session":1}` | 释放不再需要的分支句柄，返回 `{"dropped":1}` |
| `{"op":"battle","spec":{...}}` | 复用当前进程已加载的数据直接跑一场独立战斗，返回战斗结算对象 |

> [!TIP]
> `reset`、`observe`、`step`、`clone` 均支持传入 `"includeLegal": false`。如果外部策略自己维护动作构造，关闭它可以跳过全量合法动作枚举与序列化，明显加快 JSON-lines 交互速度。

## Rust 库接口

如果直接用 Rust 写搜索或批量采样，可以跳过 JSON-lines 管道，直接调用 `simcore_match::session`：

| 接口 | 用途 |
| --- | --- |
| `load(path)` | 加载外部数据目录，返回可跨线程共享的 `Season` |
| `Session::reset` / `Session::reset_mode` | 开启多人或单人规程对局 |
| `Session::decision` / `observe` / `observe_with_legal` / `legal_actions` | 读取当前决策点、状态视图与合法动作列表 |
| `Session::step` | 提交动作并推进到下一个外部决策点或终局 |
| `Session::clone_for_trial` | 内存快照分叉（可选替换种子），只克隆动态对局状态，静态配置零拷贝共享 |
| `battle(&season.pack, &spec)` | 直接执行单场战斗 |

完整调用示例见 [examples/random.rs](examples/random.rs)（随机决策循环实现见 [crates/match/src/random.rs](crates/match/src/random.rs)）。

## 仓库结构

```text
.
├── src/                # 顶层 simcore 封装（战斗入口、结果汇总、注册表）
├── crates/
│   ├── model/          # 基础数据结构、RNG、数值与几何工具
│   ├── season/         # 赛季数据解析、模式索引、盟约与配置校验
│   ├── engine/         # 战斗核心引擎（寻路、索敌、伤害、状态、弹道、光环等）
│   ├── units/          # 干员与召唤物技能实现
│   ├── effects/        # 装备、策略与通用效果逻辑
│   ├── enemies/        # 敌人与领袖机制
│   ├── stages/         # 场地与地形装置
│   └── match/          # 整局状态机、合法动作校验、Session API 与 simcore CLI
└── examples/           # Rust / Python 最小外部驱动示例
```

## 目前的 AI 战绩

顺便贴一下拿这套模拟器训出来的一点成绩：

<div align="center">

![AI 战绩](https://gist.githubusercontent.com/134820134820/67fc3f32731714bf92d040f6b1d9cc9c/raw/progress.svg)

</div>

## 致谢与许可

- 感谢 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 在项目最初期带来的启发与参考。
- 本仓库源码采用 **`GPL-3.0-or-later`** 发布，完整条款见 [LICENSE](LICENSE)、[UPSTREAM-NOTICE.md](UPSTREAM-NOTICE.md) 和 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

---

<p align="center"><em>既然 PRTS 暂时指望不上，不如自己训一个听话的</em></p>
