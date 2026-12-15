# HelloDSHLauncher 的 profile 支持现状与待办

## 1. 一句话结论

**当前只支持 web profile，其余 4 个 shipped profile（headless / acp / sdk / sdk-minimal）先禁用，列为待办。** desktop 不在此列——它被 CLI 硬拒，永远不可用。

原因是启动器的工作模型固定为「PTY 拉起实例 → 抓 stdout 里的 URL → 展示界面」。五个 shipped profile 里只有 web 同时满足「打印 URL、常驻、stdout 可读」这三点，其余都和这套模型冲突。

> 标注约定：**【事实】** = 已从 DSH 源码核实；**【设想】** = 将来的设计方向，尚未实现。

## 2. 五个 shipped profile 对照表（【事实】）

bundles 取自 `packages/util/official-bundles/src/bundles.ts:10`。「打印 URL / 常驻 / stdout 可读」是相对启动器模型的判断。

| profile | bundles | 打印 URL | 常驻 | stdout 可读 | 与启动器模型的冲突 |
|---|---|---|---|---|---|
| web | dsh-base + dsh-web-app | 是 | 是 | 是 | 无，正常工作 |
| headless | dsh-base + dsh-headless | 否 | 否（跑完退出） | 是 | 抓不到 URL；退出码 0 是「成功完成」而非「异常停止」 |
| acp | dsh-base + dsh-acp-app | 否 | 是 | 否（协议占用） | PTY 会混入协议数据，可能干扰握手 |
| sdk | dsh-base + dsh-sdk-app | 否 | 是 | 否（协议占用） | 同上 |
| sdk-minimal | 仅 dsh-sdk-minimal（不含 base） | 否 | 是 | 否（协议占用） | 同上；且不走 managed credentials，共享登录态对它无效 |

注意 sdk-minimal 是唯一不叠加 `dsh-base` 的 profile，它是一棵完整的独立 Cordis 树。

## 3. desktop 为什么不可用（【事实】）

- **CLI 硬拒**：profile 名为 `desktop` 时，`apps/cli/src/args.ts:93` 的 `rejectElectronProfile` 直接报错退出。
- **Electron 独占**：desktop 由 Electron 应用独占管理，不是命令行能启动的实例。
- **不在模板里**：shipped 模板只有上表 5 个，没有 desktop。

结论：desktop 不需要「适配」，它根本不在启动器可启动的范围内，保持禁用即可。

## 4. 四个已禁用 profile 的特性与适配难点（【事实】 + 【设想】）

### 4.1 headless —— 一次性任务模式
- 【事实】跑法：`dsh --profile headless "run the tests"`，跑完打印最终答案就退出。
- 【事实】不开端口、不开服务器、不留后台进程；支持 `--json` 事件流和 `--session-id` 续接会话。
- 【事实】退出码 0 = 完成，1 = 中止/出错；边界是一次一个任务，无交互式追问。
- 【设想·难点】启动器没有任务输入框，没地方传「要跑什么」；抓不到 URL；把退出码 0 当异常会误报。

### 4.2 acp —— 自动化专用
- 【事实】ACP stdio 应用，首行注释写明「Stdout belongs to ACP」，stdout 被协议占用。
- 【事实】默认模型 deepseek-v4-flash，禁用了 session-title-llm 和 hmr。
- 【设想·难点】PTY 把协议数据混进终端输出，可能干扰 ACP 握手。

### 4.3 sdk —— SDK 服务
- 【事实】SDK stdio 应用，JSON-RPC 服务，stdout 同样被协议占用。
- 【设想·难点】同 acp：PTY 会干扰协议数据。

### 4.4 sdk-minimal —— 独立最小树
- 【事实】唯一不叠加 `dsh-base` 的 profile，是完整独立 Cordis 树。
- 【事实】README 明确排除：dsh-base、Web、settings、managed credentials、telemetry、text file tools、workspace instructions、skills、jobs、subagents。
- 【事实】默认 `danger-full-access` 权限策略，README 原文提示「use it only with an isolated workspace」。
- 【设想·难点】同 acp/sdk 的协议干扰；另外它不走 managed credentials，启动器共享的登录态对它无效，权限又默认全开，需要明确警示用户。

## 5. 将来要支持时怎么做（全部为【设想】，尚未实现）

| profile | 方向 |
|---|---|
| web | 保持现状，无需改动。 |
| headless | 增加一个任务输入框来传任务内容；退出码 0 标记为「已完成」而不是「已停止」，退出码 1 才标失败。 |
| acp / sdk / sdk-minimal | 把 PTY 换成管道（pipe），避免终端输出干扰协议；Island 上显示「协议服务运行中」，不再显示 URL。 |
| sdk-minimal（额外） | 界面标注「不支持共享登录态」「默认 danger-full-access，建议在隔离工作区使用」。 |

补充：headless 若要续接会话，可用它支持的 `--session-id`；若需要结构化输出，可接它支持的 `--json` 事件流——这两点都是【设想】，取决于将来是否要做对应界面。

## 6. 证据来源（【事实】出处）

以下路径均相对 DSH 源码根目录 `/home/xiaosu/Documents/dsh`：

| 结论 | 来源 |
|---|---|
| 五个 shipped profile 的 bundles 组成 | `packages/util/official-bundles/src/bundles.ts:10` |
| desktop 被 CLI 硬拒（rejectElectronProfile） | `apps/cli/src/args.ts:93` |
| headless 一次性任务、退出码语义、--json / --session-id、无交互 | `packages/bundle/headless/cordis.patch.yml` 注释 + 同目录 README Summary |
| acp「Stdout belongs to ACP」、默认模型与禁用项 | `packages/bundle/acp-app/cordis.patch.yml` 首行注释 |
| sdk 为 JSON-RPC stdio 服务、stdout 被协议占用 | `packages/bundle/sdk-app/README.md` Summary |
| sdk-minimal 独立树、排除项、danger-full-access | `packages/bundle/sdk-minimal/README.md` Summary |

> 说明：本文件只记录现状与待办，未在启动器中做任何代码改动；上表「设想」部分均需后续单独评估与实现。
