<div align="center">

<img src="https://gist.githubusercontent.com/134820134820/67fc3f32731714bf92d040f6b1d9cc9c/raw/banner.svg" alt="Arknights Stronghold Rust" width="100%" />

[![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B_(Edition_2024)-b7410e?style=flat-square&logo=rust&logoColor=white)](Cargo.toml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-2563eb?style=flat-square)](LICENSE)
[![Season](https://img.shields.io/badge/Season-act3autochess%40V3__1__1_(2.8.01)-0f766e?style=flat-square)](#数据与运行)
[![Release](https://img.shields.io/badge/Release-v0.3.4-4f46e5?style=flat-square)](../../releases/tag/v0.3.4)

<p>
  <a href="#背景">背景</a> ·
  <a href="#v034-更新">v0.3.4 更新</a> ·
  <a href="#性能">性能</a> ·
  <a href="#数据与运行">数据与运行</a> ·
  <a href="#整局接口json-lines">接口</a> ·
  <a href="#外部对局接口">外部对局接口</a> ·
  <a href="#仓库结构">结构</a>
</p>

</div>

> [!NOTE]
> 本项目为非官方同人技术项目，与鹰角网络（Hypergryph）、Yostar 及相关方无任何关联。源码采用 `GPL-3.0-or-later` 许可；外部赛季数据版权归原权利人所有、不在 GPL 授权范围内，仅限学习与个人非商业使用。完整条款见 [LICENSE](LICENSE)、[UPSTREAM-NOTICE.md](UPSTREAM-NOTICE.md) 与 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

---

## 背景

自己在做《明日方舟》卫戍协议 AI 相关的项目，原本基于 JS 的网页模拟器很适合玩，但拿来跑批量对局推演、站位搜索或强化学习训练时速度很快会成为瓶颈。因此把底层的战斗引擎和完整 1–4 席对局状态机用 Rust 重写并做了性能优化，再把这套纯粹的模拟器核心开源出来，方便有同样需求的同行直接使用。对局支持单场战斗（30 帧/秒（首领战 20 帧/秒）确定性推演）、1–4 席完整对局（含单人规程与四人同盟）、合法动作生成与校验以及内存快照分叉，到需要决策时停下等待外部输入，外面可以自由接规则策略、搜索或 RL 框架。

项目最初期从 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 获得了很大启发与起步参考——上游能把如此庞杂的卫戍协议玩法完整复刻出来本身非常厉害。不过在后续面向 AI 训练与实机对齐的过程中，我们结合实机对局表现对机制与边界做了大量独立核对和修正，整体口径更偏向实机，因此在部分细节和结算上会与原版 JS 模拟器存在刻意差异，属于正常现象。

## v0.3.4 更新

本版集中修正了战斗、联机和对局流程中的 900 多处细节。**从 v0.3.3 升级时，请同时更新代码和[数据包 r8](#数据与运行)。**

- **性能**　这一版更新量大，战斗速度比 v0.3.3 略有下降，单线程仍是原版 JS 模拟器的 13.3 倍，详见[性能](#性能)。我们已经在筹划重构战斗内核，预计速度还会有成倍提升。
- **战斗**　修正了选敌、弹体、闪避和光环的结算，涉及 11 个首领、近 180 名干员、70 多种敌人，以及多项装备和盟约效果。
- **联机**　首领战漏怪和超时只扣全队共用生命。普通战转入联防时，保留存活干员的生命比例和倒地干员的再部署进度。
- **接口**　观测新增 `teamLp`，轮选期间部分商店字段会返回 `null`。技能、模组和练度的输入校验更严格。动态库 ABI 升至 6，缓存过 `enemy_traits` 和 `wave_sites` 的程序需要重新获取这两张表。

升级步骤和接口变动见 [v0.3.4 发布说明](../../releases/tag/v0.3.4)，更早的更新见 [Releases](../../releases)。

## 性能

以原版 JS 模拟器的速度为 1。打同样的 600 场战斗（单人 20 级，第 1–15 回合各 40 场，含首领战），只计战斗模拟本身：

| | [原版 JS 模拟器](https://github.com/sganggs/Stronghold-Protocol) | **本项目 v0.3.4** | 本项目 v0.3.1 | [AlphaArk](https://github.com/Archettto/alpha-ark) |
| --- | ---: | ---: | ---: | ---: |
| 单线程 | 1×（67.4 ms/场） | **13.3×** | 10.0× | 6.8× |
| 12 线程 | 1×（82 场/秒） | **14.9×** | 10.8× | 8.0× |

这一版比 v0.3.3 略有下降。

## 数据与运行

需要 **Rust 1.88+** 和 C 编译器。源码不含游戏数据，请下载 [`v0.3.4`](../../releases/tag/v0.3.4) 附带的 `act3autochess-v3_1_1-data-r8.tar.gz`，在仓库根目录解压得到 `./data/`：

```bash
tar -xzf act3autochess-v3_1_1-data-r8.tar.gz
cargo build --release --locked
```

`data/battle.json` 是战斗定义，`data/season/` 是 16 张赛季表，须用本版的数据包，旧的数据包会在加载时报错。

已知差异：联机绝境第 11–15 回合的敌人生命未跟进 2026-12-23 更新；单人 9–14 级的敌人强度为估计值；调度中心装备格的出货概率是按样本作的估计。

```bash
# 随机策略跑一局，参数为数据目录、模式、席位数
cargo run --release --example random -- ./data mode_single_20 1
python examples/random_policy.py ./target/release/simcore ./data mode_multi_normal 4

# 单场战斗，从标准输入读一份战场
./target/release/simcore battle --data ./data < field.json

# 测速
./target/release/simcore bench --data ./data --runs 10 < field.json
./target/release/simcore bench-match --data ./data --mode mode_multi_normal --seats 4 --runs 5
```

最小的 `field.json`，一只敌人从左走到右：

```json
{"kind":"normal","version":"act3autochess@V3_1_1","seed":1,"stageId":"act3autochess_m01","rect":{"r0":9,"r1":12,"c0":2,"c1":10},"players":[{"playerId":"p0"}],"spawns":[{"enemyKey":"enemy_1000_gopro_2","time":0,"route":{"start":{"row":9,"col":2},"end":{"row":9,"col":10}}}]}
```

自己写战场时，整备区里的棋子用席位的 `bench` 给出：每项是那张棋子的配置，外加手牌位置 `idx` 和盟约 `bonds`。会让整备区棋子补位上场的特质和盟约，以及在整备区也生效的天赋，都从这里读。用 `match` 打整局时会自动带上。

```json
"bench":[{"uid":9,"kind":"chess","chessId":"chess_char_1_12_a","items":[],"skillIndex":0,"potential":1,"cultivate":1,"idx":0,"bonds":["raidShip"]}]
```

单场战斗还支持以下可选字段。

- 单位的 `isInBattle` 设为 `false` 时，暂不参加开场部署。
- `carryState.respawnProgress` 表示倒地干员已完成的再部署进度，取值为 0–1。
- 路线的 `"spawnRandom":[x,y]` 指定出生位置在两个方向上的随机偏移范围。

测试分两档，后一档会用到数据包：

```bash
cargo test --release --workspace
SIMCORE_DATA="$PWD/data" cargo test --release --workspace -- --include-ignored
```

## 整局接口（JSON-lines）

`simcore match --data ./data` 从标准输入每行读一条请求，向标准输出回一行结果。

```json
{"op":"reset","mode":"mode_single_20","seed":1}
```

| 请求 | 作用 |
| --- | --- |
| `{"op":"reset","mode":…,"seed":…,"seats":…,"players":[…]}` | 开一局。单人 `mode_single_1`–`mode_single_20`，联机 `mode_multi_funny` / `normal` / `hard` / `abyss`（标准 / 险境 / 绝境 / 终极），1–4 席。联机只开 1 席时可加 `"teamShare":0.25`，表示这一席顶四分之一支队伍，隐藏关要求的层数和首领战超时扣的命按比例算 |
| `{"op":"step","id":1,"action":["buy",0]}` | 回答编号为 `id` 的决策。被拒绝时返回 `{"error":…}`，对局不变 |
| `{"op":"step","id":1,"layout":{"pieces":[…],"summons":[…]}}` | 整备时一次摆好整个阵型，字段见下，摆完仍在整备，直到提交 `["end"]` |
| `{"op":"observe"}` | 重看当前决策 |
| `{"op":"clone","seed":5}` | 从当前决策分叉出新的 `session`。`seed` 可省，填了就换掉之后的随机数；已经抽定的（本回合敌人、隐藏首领等）不变 |
| `{"op":"drop","session":1}` | 释放一个分叉，主局 `0` 不能释放 |
| `{"op":"battle","spec":{…}}` | 单独跑一场战斗 |

`step`、`observe`、`clone` 可带 `session` 指定分叉，默认是主局 `0`。每次回复都长这样：

```json
{"session":0,"done":false,"round":1,"phase":"prep","id":5,"seat":0,"observation":{…},"legal":[["end"],["buy",0],…]}
```

- `observation` 是该席此刻能看到的全部：商店、手牌、棋盘、盟约、下一波敌人、队友公开信息。看不到的东西不会出现在里面。
- `legal` 是可以直接提交的动作。
- `observation.teamLp` 是首领回合里全队共用的生命，其余回合为 `null`；`self.lp` 和 `allies[].lp` 始终是各席个人生命。首领战漏怪和超时扣的是共用生命。单席带 `teamShare` 时，这里给的是折算到全队的值，即本席生命除以份额。
- 轮选卡的页面盖住商店时，`self.shop` 只有 `level` 和待领奖励的来源，其余字段为 `null`。
- `observation.self.lineupReads` 是本次休整里游戏看过几次场上阵容或已激活的盟约，休整开始时为 0，只增不减。比较动作前后的值，没变就说明这一步的结果与当时谁在场无关。
- 摆位动作数量太多，不放进 `legal`，用 `observation.self.moves` 表示，每个能摆的棋子一项：
  - `mask[i]` 对应 `deployMap[i]` 这一格，第 `j` 位为 1 就能朝 `directions[j]` 摆放。手牌里的用 `["deploy",uid,行,列,朝向]`，场上的换格用 `["move",uid,行,列,朝向]`，原地转向用 `["turn",uid,行,列,朝向]`。
  - `withdraw` 为 `true` 时可以用 `["withdraw",uid]` 撤回手牌。
  - `handMask` 第 `j` 位为 1 时，可以用 `["reorder",uid,j]` 把这张手牌换到第 `j` 格（从 0 开始）。
- `layout` 是完整的目标阵型，没列出的会撤下。`pieces` 和 `summons` 都要给，没有就写 `[]`；和当前阵型完全一样会返回错误。元素字段如下，`owner` 是召唤者的 `uid`：

  ```json
  {"pieces":[{"uid":3,"row":10,"col":4,"dir":"RIGHT"}],"summons":[{"owner":3,"token":"token_10037_mitm_trshrb","row":10,"col":6,"dir":"DOWN"}]}
  ```

- 终局时 `done` 为 `true`，`result` 里是胜负、通过回合数和各席统计。

`players` 按席位给出账号，不填就是全员满潜满养成：

```json
[{"ops":{"char_355_ethan":{"potential":1,"cultivate":2}},"loadout":{"chess_char_1_01_a":{"skill":0}}}]
```

`ops` 是练度，`potential` 1–6、`cultivate` 0–3。`loadout` 指定技能（从 0 开始）和模组，`diy` 是自选位，没有固定技能的自选干员要写明 `skillIndex`。

`notOwned` 列出没有的干员，由替补顶上，例如 `{"notOwned":["chess_char_5_02_a"]}`。填的是基础棋子 ID（不是 `char_` 开头的干员 ID，也不能是金色棋子或自选位），而且该棋子要有替补，否则开局报错。

## 外部对局接口

用于对局由外部进行的场景：发牌、敌人和战斗结果由调用方提供，模拟器负责规则计算和状态跟踪。调用方每次传入一席可见的完整局面，接口返回合法动作。

一局的调用顺序：

1. `open` 加载数据。之后每个请求带调用方自定的局号 `game_id`，支持中途接入。
2. `live_view` 传入当前局面，返回决策编号 `decision_id`、`observation` 和 `legal`，格式与上一节相同。
3. `live_project` 返回某个动作执行后的预期局面；`live_plan` 把目标阵型拆成逐步移动。动作为 `["end"]` 时，`live_project` 另附 `replay`，即本席开战前的完整局面，其中 `carry` 是指令、标记、计数、商店等其余状态；波次无法确定时 `wave` 为 `null`。
4. 动作执行后再次调用 `live_view`，在 `confirm` 中带上决策编号和动作：
   - `confirmed`　动作已生效，同时返回下一个决策。
   - `waiting`　尚未观察到变化，`paths` 列出需要重新读取的字段。
   - `conflict`　观察值与规则计算结果不一致，`issues` 逐项列出。确认读数无误后，把这些字段写入 `verified` 重新提交。
5. 提交 `["end"]` 后，用 `"view":{"round":1,"battle":true}` 确认开战；战斗结束用 `live_battle` 上报漏怪数，未读到时传 `null`。
6. `live_export` 导出快照，`live_import` 导入后继续。

另有两张只和模式有关的表，`open` 之后随时可查，不需要局号：

- `{"op":"enemy_traits","mode":"mode_single_20"}`　每个敌人的面板数值、攻击方式、免疫、召唤物和机制标签，另附标签释义、逐回合倍率和首领名单。首领生命和 `trap_185_vtlntw`「黄金回响」不乘回合倍率。
- `{"op":"wave_sites","mode":"mode_single_20"}`　`flights` 是各回合飞行敌人依次经过的格，`parts` 和 `summons` 是首领的部件和召唤物出现的格与时刻。格子与 `deployMap` 同一坐标；首领场按左席给出，右席的列换成 `20 - 列`。

联机首领回合的休整页显示的是全队合计生命，照样填在 `view.self.lp`；返回的观测把它放在 `teamLp`，未知的个人生命为 `null`。

出错、`waiting` 和 `conflict` 不修改已记录的状态。无法观察到的字段为 `null`，并列入 `unknown`，不以 0 或推测值填充。联机轮选中途接入时，`choice.order` 里已选完的位置可以传 `null`。

命令行和动态库收发同样的 JSON。命令行每行一条：

```bash
./target/release/simcore live
```

```json
{"op":"open","directory":"/path/to/data","clock":"device"}
{"op":"live_view","game_id":"g1","mode":"mode_single_20","seats":1,"seat":0,"view":{"round":1,"map":"act3autochess_m02","self":{"lp":10,"funds":4,"strategy":null,"board":[],"temp":[],"hand":[{"uid":1,"kind":"chess","id":"chess_char_1_01_a","items":[]}],"shop":{"level":1,"slots":[{"kind":"chess","id":"chess_char_1_02_a","price":2}],"frozen":false,"freeRefreshes":0,"refreshPrice":1,"upgradePrice":4,"offer":null}}}}
{"op":"live_plan","game_id":"g1","seat":0,"decision_id":1,"layout":{"pieces":[{"uid":1,"row":9,"col":3,"dir":"RIGHT"}],"summons":[]}}
```

`directory` 为绝对路径，`uid` 由调用方分配，整局不变。上面三行依次返回：

```json
{"ok":true,"data":{"version":"act3autochess@V3_1_1","clock":"device","combat":2.0,"leader":1.5}}
{"ok":true,"data":{…,"status":"read","decision_id":1,"legal":[["end"],["buy",0],["freeze"],["refresh"],["levelUp"],["sell",1]]}}
{"ok":true,"data":{"steps":[{"op":"deploy","uid":1,"row":9,"col":3,"dir":"RIGHT"}]}}
```

动态库随整个仓库一起编出来，也可以单独编：

```bash
cargo build --release --locked -p simcore-ffi
```

产物是 `target/release/` 下的 `simcore_ffi.dll`、`libsimcore_ffi.so` 或 `libsimcore_ffi.dylib`。把 `simcore-ffi` 当作 Rust 依赖、又要用自己的内存分配器时，加 `default-features = false`。在 Python 里调用：

```python
import ctypes, json

lib = ctypes.CDLL("./target/release/libsimcore_ffi.so")
lib.simcore_create.restype = ctypes.c_void_p
lib.simcore_request.argtypes = ctypes.c_void_p, ctypes.c_char_p
lib.simcore_request.restype = ctypes.c_void_p
lib.simcore_free.argtypes = lib.simcore_destroy.argtypes = ctypes.c_void_p,

assert lib.simcore_abi_version() == 6
handle = lib.simcore_create()  # 一个句柄跟一局

def ask(request):
    reply = lib.simcore_request(handle, json.dumps(request).encode())
    text = ctypes.string_at(reply)
    lib.simcore_free(reply)
    return json.loads(text)

print(ask({"op": "open", "directory": "/path/to/data", "clock": "device"}))
```

选盟约、选策略、选卡这些页面和联机的写法，以及局面和两张表里每个字段的含义，见 [`crates/live/src/lib.rs`](crates/live/src/lib.rs) 开头的说明。

## 作为 Rust 库使用

```rust
use simcore_session::{Action, Season, Session};

let season = Season::open("data".as_ref())?;
let mut game = Session::reset(&season, "mode_single_20", 1, 1, &[])?;
while let Some(decision) = game.decision() {
    let action = decision.legal[0].clone(); // 摆位不在 legal 里，见上
    game.step(decision.id, Action::Menu(action))?;
}
println!("{}", game.result().unwrap());
```

`Session` 可以直接 `clone()` 出去试算，赛季数据是共享的，不会重复占内存。只跑战斗用 `simcore_session::battle(&season.pack, &spec)`。

## 仓库结构

```text
crates/
├── session/    对外入口：Session、命令行、JSON-lines
├── live/       外部对局接口
├── ffi/        上面这套接口的动态库
├── match/      整局流程：商店、整备、盟约、结算、合法动作与可见信息
├── battle/     把下面的内容组装成一场战斗
├── units/      干员与召唤物
├── enemies/    敌人与首领
├── effects/    盟约、特质、装备、指令效果
├── stages/     地形与场地装置
├── engine/     逐帧推进：寻路、索敌、攻击、伤害、状态
├── season/     赛季数据的读取与校验
└── model/      共享类型、数值、网格、随机数
examples/       Rust 和 Python 示例
```

改一名干员去 `units/src/authored/`，改对局规则从 `match/src/player/` 和 `match/src/flow/` 看起。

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
