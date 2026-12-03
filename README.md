<div align="center">

<img src="docs/banner.svg" alt="Arknights Stronghold Rust" width="100%" />

[![Rust 2024](https://img.shields.io/badge/Rust-Edition_2024-b7410e?style=flat-square&logo=rust&logoColor=white)](Cargo.toml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-2563eb?style=flat-square)](LICENSE)
[![Season](https://img.shields.io/badge/Season-act3autochess%40V3__1_(2.7.91)-0f766e?style=flat-square)](#环境与数据准备)
[![Release Data](https://img.shields.io/badge/Data_Pack-Releases_(2.1_MB)-4f46e5?style=flat-square)](../../releases/latest)

<p>
  <a href="#背景">背景</a> ·
  <a href="#性能实测">性能</a> ·
  <a href="#环境与数据准备">数据与运行</a> ·
  <a href="#整局对接协议json-lines">接口</a> ·
  <a href="#仓库结构">结构</a>
</p>

</div>

> [!NOTE]
> 本项目为非官方同人技术项目，与鹰角网络（Hypergryph）、Yostar 及相关方无任何关联。源码采用 `GPL-3.0-or-later` 许可；[Releases](../../releases/latest) 附带的赛季数据包版权归原权利人所有、不在 GPL 授权范围内，仅限学习与个人非商业使用。完整条款见 [LICENSE](LICENSE)、[UPSTREAM-NOTICE.md](UPSTREAM-NOTICE.md) 与 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

---

## 背景

自己在做《明日方舟》卫戍协议 AI 相关的项目，原本基于 JS 的网页模拟器很适合玩，但拿来跑批量对局推演、站位搜索或强化学习训练时速度很快会成为瓶颈。因此把底层的战斗引擎和完整 1–4 席对局状态机用 Rust 重写并做了性能优化，再把这套纯粹的模拟器核心开源出来，方便有同样需求的同行直接使用。对局支持单场战斗（30 帧/秒确定性推演）、1–4 席完整对局（含单人规程与四人同盟）、合法动作生成与校验以及内存快照分叉，到需要决策时停下等待外部输入，外面可以自由接规则策略、搜索或 RL 框架。

项目最初期从 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 获得了很大启发与起步参考——上游能把如此庞杂的卫戍协议玩法完整复刻出来本身非常厉害。不过在后续面向 AI 训练与实机对齐的过程中，我们结合实机对局表现对机制与边界做了大量独立核对和修正，整体口径更偏向实机，因此在部分细节和结算上会与原版 JS 模拟器存在刻意差异，属于正常现象。

## 性能实测

以下均为桌面端 Windows 单核、`--release` 构建、数据加载完成后的实测结果：

| 评测场景 | 测试规模 | 实测速度 | 备注 |
| --- | --- | ---: | --- |
| **单场战斗核心** | `simcore bench`，34 场 × 10 轮 = 866,300 帧（含建场与结算） | **2.45 µs/帧**<br>（**~40.7 万帧/秒**） | 同机同盘面约比原 JS 战斗核心快 **~10×** |
| **完整整局（单人）** | `simcore bench-match`，随机策略 20 局（419 步，含全量动作枚举） | **0.24 s**<br>（**~1,730 步/秒**） | 约 `0.012 s/局` |
| **完整整局（四人）** | `simcore bench-match`，随机策略 5 局（461 步，含全量动作枚举） | **0.33 s**<br>（**~1,410 步/秒**） | 约 `0.065 s/局`；关掉 `includeLegal` 还能更快 |

## 环境与数据准备

1. **工具链**：需要支持 **Rust 2024 edition** 的 `cargo` / `rustc`。
2. **赛季数据包（`--data <DIR>`）**：
   源码只包含规则与结算逻辑，运行前请从 **[Releases](../../releases/latest)** 下载 `act3autochess-v3_1-data.tar.gz`（约 **2.1 MB**）并解压：

   ```bash
   mkdir -p data
   tar -xzf act3autochess-v3_1-data.tar.gz -C data
   ```

<details>
<summary>查看解压后的完整数据目录结构（1 份战斗包 + 19 份赛季 JSON）</summary>

```text
data/
├── battle.json          # 战斗引擎打包定义（defs / stages / effect 等）
└── season/              # 19 份赛季与对局 JSON
    ├── attackTiming.json
    ├── backups.json
    ├── bands.json
    ├── bonds.json
    ├── bosses.json
    ├── chess.json
    ├── choices.json
    ├── config.json      # 需匹配 act3autochess@V3_1 且含 4 个多人模式配置
    ├── effects.json
    ├── enemies.json
    ├── factions.json
    ├── garrisons.json
    ├── items.json
    ├── skillBegin.json
    ├── skillLayers.json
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

- **单场输入 `field.json`**：直接传包含 `kind`、`version`、`stageId`、`rect`、`seed`、`players`、`spawns` 等字段的战斗对象。输出包含 `frames`（30 帧/秒）、`leaks`（计入结算的漏怪数）、`damage`、逐席 `result` 以及 `victory`（普通场清场且零漏怪为胜，Boss 场以共享血池归零为胜；整局胜负由对局结算决定）。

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

每次回复默认包含 `session`（会话句柄，根会话为 `0`）、`state`（对局/各席玩家/库存/装备债/时钟）、`decision`（`id`、`seat`、`kind`）、`legal`（当前合法动作数组）、`done` 与 `result`（终局结算）。动作涵盖选盟约、选卡、选悬赏、商店买卖/刷新/冻结/升级、领奖、指令与目标、装备与替换、棋子与召唤物移动及朝向、结束整备等。

| 请求示例 | 说明 |
| --- | --- |
| `{"op":"observe"}` | 查看当前状态（可加 `"session": N`） |
| `{"op":"step","id":1,"action":["infoReady"]}` | 提交动作；`id` 必须匹配当前回复的 `decision.id`，非法动作返回 `{"error":...}` 且不破坏原状态 |
| `{"op":"clone"}` | 从当前决策点做内存快照分叉，返回新的 `session` 句柄（适合试算/搜索） |
| `{"op":"clone","seed":42}` | 分叉并替换新分支的随机种子 |
| `{"op":"drop","session":1}` | 释放不再需要的分支句柄 |
| `{"op":"battle","spec":{...}}` | 复用当前进程已加载的数据直接跑一场独立战斗 |

> [!TIP]
> `reset`、`observe`、`step`、`clone` 均支持传入 `"includeLegal": false`。如果外部策略自己维护动作构造，关闭它可以跳过全量合法动作枚举与序列化。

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

完整调用示例见 [examples/support/random.rs](examples/support/random.rs)。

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

## 顺便晒一下目前的 AI 战绩

顺便贴一下目前拿这套模拟器训出来的一点早期成绩：

<div align="center">

![AI 战绩](https://gist.githubusercontent.com/134820134820/67fc3f32731714bf92d040f6b1d9cc9c/raw/progress.svg)

</div>

## 致谢与许可

- 感谢 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 在项目最初期带来的启发与参考。
- 本仓库源码采用 **`GPL-3.0-or-later`** 发布，完整条款见 [LICENSE](LICENSE)、[UPSTREAM-NOTICE.md](UPSTREAM-NOTICE.md) 和 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

---

<p align="center"><em>既然罗德岛的 PRTS 暂时指望不上，不如自己训一个听话的。</em></p>
