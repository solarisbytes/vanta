# 远程规则包设计（Remote Rule Packs）

- Status: Proposed（已按第一性原理审计修订）
- Related ADR: [0013 — 远程规则包而非远程策略包](adr/0013-remote-rule-packs.md)
- Scope: `src-tauri/src/core/{sources,profile_store,config_engine,composer,policy,rule_test,effective_config,geodata,scheduler,alerts,paths,snapshot,storage}.rs`、`src-tauri/src/core/backup/`、`src-tauri/src/core/models/app.rs`、`src-tauri/src/commands/`、`src-tauri/src/platform/service.rs`、`src-tauri/src/bin/vanta-service.rs`、`src-tauri/locales/{zh-CN,en-US}.json`、`src/pages/Rules.tsx`、`src/pages/Settings.tsx`、`src/services/tauri.ts`、`src/types/vanta.ts`、`src/stores/`、`src/components/settings/`、`src/i18n/locales/{zh-CN,en-US}.json`

## 1. 目标与非目标

### 目标

1. 用户可通过一个 HTTPS 地址订阅**远程规则包**：包声明若干规则集（条件）及其分流意图槽位。
2. 目标（策略/内置目标）由本地绑定，策略组始终由本地 `Policy` + composer 生成。
3. 远程内容以**本地校验快照**进入编译管线：合成 `runtime.yaml` 时零网络 I/O，离线可启动、可回滚。
4. 刷新失败保留 last-known-good；刷新只更新条件内容，不影响本地绑定与本地规则；新 manifest 引入未绑定槽位时整次刷新拒绝，不产生部分生效。
5. 远程内容是不可信数据：严格 schema、HTTPS、SSRF 防护、大小/条目上限、sha256 内容完整性校验、可选 pin 比对、URL 凭据/令牌脱敏。
6. 全链路可观测：来源状态、sha、条目数、最后成功时间、诊断与告警。
7. 特权 TUN 服务模式可安全加载远程规则快照：根服务只读取根拥有的、经 sha256 校验的副本。

### 非目标（明确不做）

- ❌ 远程 `proxy-groups` / `proxies` / `proxy-providers` 同步（策略拓扑永远本地）。
- ❌ 远程注入系统级配置键：`dns`、`tun`、`sniffer`、`hosts`、`ports`、`profile`。
- ❌ 远程脚本、可执行内容、任意文件路径。
- ❌ 逐条规则编辑（v1 以“集”为原子单位，仅支持整集启用/禁用、目标绑定、排序）。
- ❌ 把远程规则包写进 `overrides.json`（避免污染本地策略模型与 v2 迁移路径）。
- ❌ 远程包签名/发布者身份认证（v1 仅提供 TLS + 内容寻址完整性 + 可选 `sha256` pin；签名信任链留待后续版本，见 §10）。
- ❌ v1 通过核心代理拉取远程规则包（避免代理 CONNECT 绕过目标解析校验，见 §4）。

## 2. 内容模型

远程规则包 = **manifest（入口）+ 若干条件集文件**。

### 2.1 Manifest（`vanta-rules.yaml` 或 `.json`）

```yaml
schema: 1
name: 常用分流规则
version: 2025-06-01
updatedAt: 2025-06-01T00:00:00Z

slots: # 意图槽位：只声明语义，不含具体组名
  - id: proxy
    name: 代理
  - id: direct
    name: 直连
  - id: reject
    name: 拒绝

sets:
  - id: youtube
    name: YouTube
    behavior: classical # domain | ipcidr | classical
    format: yaml # yaml | text | mrs
    url: https://raw.githubusercontent.com/blackmatrix7/ios_rule_script/master/rule/Clash/YouTube/YouTube_No_Resolve.yaml
    intent: proxy
    intervalHours: 24 # 可选，覆盖全局刷新间隔；必须 1..=8760
    sha256: null # 可选，固定版本 pin（64 位小写 hex）

  - id: cncidr
    behavior: ipcidr
    format: yaml
    url: https://raw.githubusercontent.com/Loyalsoldier/clash-rules/release/cncidr.txt
    intent: direct
```

校验规则：

| 项              | 约束                                                                  |
| --------------- | --------------------------------------------------------------------- |
| `schema`        | 必须为 `1`；未知版本整包拒绝                                          |
| `name`          | 非空，≤ 128 字符                                                      |
| `slots`         | ≤ 32；`id` 匹配 `^[a-z0-9][a-z0-9_-]{0,31}$`；唯一                    |
| `sets`          | ≤ 64；`id` 同上且唯一；`intent` 必须存在于 `slots`                    |
| `behavior`      | `domain` / `ipcidr` / `classical`                                     |
| `format`        | `yaml` / `text` / `mrs`                                               |
| `url`           | HTTPS；禁止私有/回环/链路本地地址；禁止跨源重定向；禁止 URL userinfo  |
| `intervalHours` | 可选；存在时必须为 `1..=8760`（`0` 非法，关闭自动更新由全局设置控制） |
| `sha256`        | 可选；存在时必须为 64 位小写 hex                                      |
| 未知字段        | 严格拒绝（`#[serde(deny_unknown_fields)]`）                           |

**槽位演进**：刷新得到的新 manifest 的 `slots` 若包含当前 `bindings` 未覆盖的 `id`，或某 set 的 `intent` 指向未绑定槽位，**必须在提交任何快照/sources.json 之前拒绝整次刷新**，保留旧 manifest + 旧快照 + 旧绑定（last-known-good）。`update_remote_source(id, bindings?)` 可携带新槽位绑定后重试；缺少绑定返回 `remote-unbound-slot` 诊断与所需槽位，不落盘。

### 2.2 条件集文件（标准 Clash 规则数据，无需改造社区仓库）

| 形态                                  | 示例                                                           | 对应 `behavior` / `format` |
| ------------------------------------- | -------------------------------------------------------------- | -------------------------- |
| YAML `payload:` + 裸域名 / `+.domain` | Loyalsoldier `*.txt`（内容为 YAML）                            | `domain` + `yaml`          |
| YAML `payload:` + `IP-CIDR`           | Loyalsoldier `cncidr.txt` / `lancidr.txt` / `telegramcidr.txt` | `ipcidr` + `yaml`          |
| YAML `payload:` + 带类型前缀条目      | blackmatrix7 `rule/Clash/*.yaml`                               | `classical` + `yaml`       |
| 一行一条裸条目                        | 自建列表                                                       | `domain`/`ipcidr` + `text` |
| Mihomo 二进制                         | meta-rules-dat `*.mrs`                                         | 见下方 mrs 组合矩阵        |

解析与校验（Rust 侧，`core/sources/parse.rs`）：

- **快照保存远端原始字节**，sha256 对原始字节计算；解析只做校验与诊断，不改写快照（保证内容寻址 sha 与远端内容一致）。
- `domain`：只接受 `domain`、`+.domain`、`*.domain`；**拒绝 IP 字面量**（IPv4/IPv6）及通配符误用；其余条目报错并整集拒绝。
- `ipcidr`：只接受合法 IPv4/IPv6 CIDR；主机位非零时在诊断/`rule_test` 规范化视图中按网络地址处理（Mihomo 运行时负责匹配语义），但校验需拒绝非法前缀/地址；其余条目报错并整集拒绝。
- `classical`：接受 `TYPE,payload[,modifiers]` 行；`TYPE` 必须落在实施时固定的 Mihomo 支持白名单内，且**明确排除**：
  - `RULE-SET`、`SUB-RULE`、`MATCH`、`FINAL`（避免远程包引用本地 provider 或吞掉兜底规则）；
  - `AND`、`OR`、`NOT` 等逻辑规则（v1 不开放，避免嵌套条件复杂度）；
  - 全部依赖 GeoData 的类型：`GEOIP`、`SRC-GEOIP`、`GEOSITE`、`IP-ASN`、`SRC-IP-ASN`（否则 GeoData 缺失时 bootstrap 无法剥离快照文件内部规则，见 §5.8）。
    白名单外类型报 `remote-unsupported-rule-type` 并整集拒绝。
- `mrs`：校验文件头魔数与大小；无法展开条目（条目数显示为未知）。v1 只开放经 `mihomo -t` 实测支持的 `behavior + mrs` 组合矩阵（初始仅 `domain` + `mrs`、`ipcidr` + `mrs`；`classical` + `mrs` 未实测支持前拒绝）；可加载性最终由 `mihomo -t` 兜底。
- 整集解析失败 = 整包校验失败，不落快照、不激活、不更新 `sources.json`。

### 2.3 资源上限

| 维度                                | 上限                                                            |
| ----------------------------------- | --------------------------------------------------------------- |
| 源数量（`sources.json`）            | 16                                                              |
| manifest 响应                       | 256 KB                                                          |
| 单集响应（压缩/原始）               | 16 MB                                                           |
| 单集解压后                          | 64 MB                                                           |
| 单集条目数                          | 200,000（`mrs` 不可展开时不计条目数，受文件大小与总量预算约束） |
| 单行长度                            | 4 KB                                                            |
| 单源快照总字节（active + previous） | 128 MB                                                          |
| 全局快照总字节（`sources/` 目录）   | 256 MB                                                          |
| 本地备份包总字节                    | 256 MB                                                          |
| 重定向                              | ≤ 3 次，仅同源                                                  |
| 请求超时                            | 连接 10s / 整体 30s                                             |
| 并发                                | 每源 1，全局 ≤ 2                                                |

超限 → 拒绝并保留 last-known-good，不截断。写入快照前按上述预算检查；清理孤儿快照（被移除的源/集/旧版本）后仍需满足全局上限。

## 3. 数据模型与存储

### 3.1 `sources.json`（新文件，`JsonFile` 原子写 + `.bak`，权限 0600）

```rust
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcesFile {
    pub version: u32,                    // = 1
    #[serde(default)]
    pub sources: Vec<RemoteSource>,      // 上限 16
}

pub struct RemoteSource {
    pub id: String,                      // "src-" + 12 位 base32
    pub name: String,                    // 默认取 manifest.name，可本地改名
    pub manifest_url: String,            // 存储原始 URL；展示/日志脱敏
    pub enabled: bool,
    pub priority: u32,                   // 规则顺序，小的在前
    pub bindings: BTreeMap<String, TargetRef>, // slotId -> 本地目标
    pub last_manifest: Option<ManifestMeta>,
    pub sets: Vec<RemoteSet>,            // 上限 64
    pub status: SourceStatus,            // Idle | Ok | Stale | Error（加载时按磁盘快照重算）
    pub last_error: Option<SourceError>,
    pub last_checked_at: Option<i64>,
    pub last_success_at: Option<i64>,
}

pub struct RemoteSet {
    pub id: String,                      // manifest 内 id
    pub name: Option<String>,
    pub behavior: RuleBehavior,
    pub format: RuleFormat,
    pub url: String,
    pub intent: String,
    pub interval_hours: Option<u32>,
    pub pinned_sha256: Option<String>,
    pub enabled: bool,                   // 用户可单独禁用
    pub snapshot: Option<SnapshotMeta>,  // 当前激活版本
    pub previous: Option<SnapshotMeta>,  // 回滚保留
    pub entry_count: Option<u32>,        // mrs 为 None
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub struct SnapshotMeta {
    pub sha256: String,
    pub path: String,                    // 固定为 sources/<sourceId>/<setId>/<sha256>.<ext>
    pub bytes: u64,
    pub fetched_at: i64,
}
```

加载与恢复校验：

- `RemoteSource.id`、`RemoteSet.id`、`RemoteSet.intent` 与 bindings 的 slotId 必须匹配 `^[a-z0-9][a-z0-9_-]{0,31}$`（sourceId 允许 `^src-[a-z0-9]{12}$`）；非法则拒绝加载该源并保留原文件。
- `SnapshotMeta.path` 必须与 `sources/<sourceId>/<setId>/<sha256>.<ext>` 完全一致（ext 与 `format` 对应），并通过 `is_safe_relative_provider_path` 与 canonical containment 检查（解析后必须位于 `<appData>/sources` 下）。任何 `..`、绝对路径、符号链接、跨目录均拒绝；删除/清理操作只使用重新生成并校验过的路径，不直接信任磁盘 `path`。
- `SourcesFile.version` 未知（如未来 v2）→ 拒绝解析、保留原文件不覆盖、以只读错误提示（复用现有 overrides `UnsupportedVersion` 模式）。
- 加载/恢复后按快照文件实际存在性与 sha 重算 `status`：快照缺失/损坏的集标记 `Stale/Error` 并在编译时跳过，不信任磁盘指针。

### 3.2 磁盘布局

```
<appData>/sources.json
<appData>/sources/.staging/<uuid>/...                      # 临时写入，校验后原子 rename
<appData>/sources/<sourceId>/<setId>/<sha256>.<ext>        # ext: yaml | txt | mrs
<appData>/sources/.trash/<uuid>/...                        # 删除源/集的暂存区，reload 成功后清理
```

- 路径由 `sourceId + setId + sha256 + format` 生成，只允许安全字符，不接受远程指定。
- 写入：在 `.staging/<uuid>` 写临时文件 → 校验大小/sha/解析 → rename 到内容寻址路径；旧快照保留 1 份（`previous`），更早的清理。
- 删除源/集：先整体 rename 到 `.trash/<uuid>`，reload 成功后再删除；失败时还原。
- `sources.json` 与快照的提交顺序（在配置事务锁内）：先落快照文件（staging→rename）→ 原子写 `sources.json` → 重新合成 `runtime.yaml` → `mihomo -t` → 原子换 `runtime.yaml` → hot reload。任一步失败按 §4 回滚并清理本次 staging/新文件。

### 3.3 与 `overrides.json` 的关系

`overrides.json` 结构**不变**（仍为 v2 `{ version, policies, rules }`）。远程集不写入 `rules`，而是由编译器在合成阶段生成规则行：

```
RULE-SET,<providerName>,<resolvedTarget>
```

- `providerName = "vanta-remote-" + <sourceId> + "__" + <setId>`（`sourceId` 已含 `src-` 前缀；总长 ≤ 200，满足 `is_safe_provider_name`）。
- provider 配置固定为 `type: file`、`behavior`、`format`、`path = sources/<sourceId>/<setId>/<sha256>.<ext>`；该相对路径相对于 Mihomo 的 `-d` home（非 TUN 为 `<appData>`，TUN 为 `ROOT_DATA_DIR`，由根服务同步，见 §5.7）。
- 编译时若 `providerName` 与 profile 组合后的 `rule-providers` 键冲突，返回 Error `remote-provider-name-collision`（不覆盖、不静默改名）。
- provider 路径通过 `is_safe_relative_provider_path` 与 `sanitize_provider_map` 校验；远程路径只产出 `rule-providers` + `rules` 两类节点。

## 4. 获取、校验与激活管线

```
[手动添加 / 手动刷新 / 定时刷新]
  → 校验现有绑定覆盖（刷新时对新 manifest 槽位要求额外 bindings，否则在提交前拒绝）
  → 拉取 manifest（HTTPS + 直连 PublicOnlyResolver + 条件请求 ETag/If-None-Match）
  → 严格解析 manifest（schema/上限/未知字段/槽位与绑定覆盖）
  → 逐集拉取（串行/限并发，条件请求；304 前必须验证本地快照存在且 sha/pin 匹配，否则丢弃条件头全量 GET）
  → 上限检查（单集 + 全局快照预算）→ sha256 计算（含 pin 比对）
  → 按 behavior/format 解析校验（不改写原始快照）
  → 绑定目标解析预校验（policy::compile 的目标解析；悬空/禁用 → 拒绝本次刷新或配置事务）
  → 全部通过后在 .staging 写入快照并 rename 到内容寻址路径
  → 在配置事务锁内计算新 sources.json（last-known-good / previous 更新）
  → 原子提交 sources.json
  → 若当前生效配置受影响：重新合成 runtime.yaml → mihomo -t → 原子换 runtime.yaml → hot reload
      失败：恢复 runtime.yaml 原始字节 + sources.json 原始字节 + 内存 sources + 暂存删除还原；
            重新 reload 旧配置；告警并保留 last-known-good
```

- **获取与编译分离**：网络只在获取阶段出现；`ConfigEngine`/`composer` 只读本地快照路径。
- **v1 拉取网络策略**：manifest 与条件集统一**直连**（`no_proxy`）+ `PublicOnlyResolver`（拒绝私有/回环/链路本地/CGNAT 等，复用 `profile_store` 校验与 fake-IP controller 解析逻辑），不使用核心代理拉取，避免代理 CONNECT 让目标域名由 Mihomo 解析而绕过公网 IP 校验；HTTPS 必需，URL 禁止 userinfo，重定向仅同源且 ≤3 次。后续如需代理拉取，必须先实现“预解析校验 + 固定校验后 IP 连接”再开放。
- **条件请求与 304**：
  - manifest 304 仅在本地已有 `last_manifest` 与 sets 元数据时接受；否则丢弃条件头全量 GET。
  - 单集 304 仅在本地快照文件存在、大小正确、sha256 等于 `SnapshotMeta.sha256`、且与当前 manifest 的 `pinned_sha256`（若有）一致时接受；否则丢弃条件头执行全量 GET 并重新校验 pin。
  - 304 接受后只更新 `last_checked_at`，不重写快照、不触发 reload。
- **pin 语义**：`sha256` 是内容寻址完整性校验；`pinned_sha256` 是可选的上游内容固定（防上游内容漂移/替换）。无 pin 时上游内容变化会生成新 sha 并被接受（TLS 之外不提供发布者身份保证）；“篡改拒绝”测试只在设置 pin 时成立。
- **幂等**：所有启用集 sha 与绑定/顺序均未变 → 不重编译、不 reload。
- **启动/离线**：核心启动不依赖任何网络拉取。编译前逐集校验快照存在性与 sha；缺失/损坏的源**整源跳过**（不生成任何 provider/RULE-SET）并标记 `Error`，有有效快照的源标记 `Stale` 使用旧快照；均不阻塞核心启动。禁止只跳过某集而保留同源其它集的部分生效。
- **单飞与并发**：每源互斥；全局信号量 ≤ 2；拉取在配置事务锁之外进行。提交/删除/绑定/开关/排序事务统一为 `apply_remote_sources_transaction`：先获取 `settings_apply_lock`，再获取 `state_lock`（与 `apply_overrides` 相同锁序），持锁完成内存 sources 更新、磁盘提交、合成/校验/切换/回滚；禁止在事务外直接调用 `reload_or_start`。`reload_or_start` 现有“HTTP 失败不回滚 runtime”的行为由本事务显式恢复 runtime 原始字节、sources.json 原始字节与内存状态后重新 reload 旧配置。
- **删除源**：快照目录先移入 `.trash`；reload 成功后再清理；失败则还原 `.trash`、sources.json 与 runtime。
- **刷新失败保留 last-known-good**：任何解析/上限/sha/pin/槽位绑定/目标解析/`mihomo -t`/reload 失败均不得提交 `sources.json` 或切换 runtime；已写入的新快照在回滚后清理（`previous` 保留）。失败写 `last_error`、发出 `background-error`（`source: "remote-rules"`）与去重告警。

### 4.1 绑定（slot → 本地目标）

- 首次添加时 UI 必须为 manifest 的每个 `slot` 选择本地目标，默认建议：`proxy → MainGroup`，`direct → Builtin(DIRECT)`，`reject → Builtin(REJECT)`，自定义 slot 需显式指定。
- 绑定值复用现有 `TargetRef`（`Policy` / `MainGroup` / `ProfileDefault` / `ProfileGroup` / `Builtin`），存储在 `sources.json`。
- `add_remote_source` 与 `set_remote_source_bindings` 在提交前用 `policy::compile` 的目标解析校验绑定；`update_remote_source(id, bindings?)` 用传入 bindings 合并现有 bindings 校验新 manifest 的所有槽位。目标不存在/被禁用 → Error 诊断（`remote-dangling-target`），**拒绝提交**，保留旧配置。
- 编译期（例如 profile/策略变更导致既有绑定目标消失）：只要某个启用源的任一启用集绑定目标悬空/被禁用，即视为 Error；配置事务（`apply_overrides`、设置/组合切换、profile 删除/禁用、绑定修改等）**拒绝候选配置并保留旧 runtime**。若该状态来自启动/恢复等无法拒绝的路径，则**整源省略**（不生成该源任何规则），标记 Error 并告警，直到用户修正；禁止“该集不生成规则但其它集继续生效”的部分降级，也禁止把悬空绑定落到 `MATCH`。

### 4.2 规则顺序

合成时规则序列（`rules:`）顺序固定为：

1. 注入的 leak guard / 本地 DoH 直连规则（现有 `injected_rule_lines` 顺序不变）
2. 本地 `overrides.rules` 的**非终止规则**：沿用现有 `policy::compile` 排序语义（策略绑定规则按启用策略顺序分组，独立规则保持数组顺序；不再宣称严格按数组顺序）
3. 远程集规则：按 `(source.priority, set 在 manifest 中的顺序)` 稳定排序；同一集内保持远程文件顺序
4. 本地 `overrides.rules` 中的 `MATCH`/`FINAL`（若有；按数组相对顺序，位于远程规则之后、profile 规则之前，保持其“本地兜底覆盖 profile”语义）
5. profile 原有规则（按现有重写规则顺序；profile 的 `MATCH`/`FINAL` 保持在末尾）

- 任何规则（包括远程规则）**不得追加到终止规则之后**；本地 `MATCH` 从原数组中间位置移动到远程规则之后，现有 `RULE_MATCH_NOT_LAST` 诊断仍保留（不再影响远程可达性）。
- 支持 `source.priority` 与每集启用/禁用；v1 不提供单集插入到本地规则中间的拖拽（保持确定性，后续可加 `placement`）。
- 冲突与遮蔽诊断（独立 `remote` 诊断实现，不复用策略维度的 `ShadowedBinding` 结构）：
  - 终止规则位于远程规则之前（正常编译不会发生，作为防御性 Error `remote-shadowed`）；
  - 本地规则与远程 `RULE-SET` 同条件/同 provider 名的精确遮蔽（Warning `remote-shadowed`）；
  - 对可展开的 `yaml`/`text` 集，在受控上限内（最多扫描 20,000 条）做宽泛 `DOMAIN-KEYWORD`/`DOMAIN-SUFFIX` 遮蔽的 best-effort Warning；`mrs` 不做条目级遮蔽推断，文档/UI 明示。
- `rule_test` / `rule_verify` 展开快照见 §9 阶段 P3；P2 验收通过 `mihomo -t` 与 controller 规则命中验证。

## 5. 安全与信任边界

1. **传输**：仅 HTTPS；v1 统一直连 + `PublicOnlyResolver`（拒绝私有网段、回环、链路本地、CGNAT、保留/组播地址及 localhost/`.local`/`.internal` 等后缀），同源重定向 ≤3 次，响应大小上限与超时复用 `read_response_bytes_limited` 等现有实现；URL userinfo 拒绝；URL 中 query/path token 在日志、错误、事件、UI 中脱敏（复用 `format_reqwest_error`/`without_url()` 与现有订阅脱敏逻辑）；`sources.json` 权限 0600，`manifest_url`/`url` 原值仅落本地。
2. **内容**：严格 schema（`deny_unknown_fields`）；条件集条目白名单；拒绝 `MATCH`/`FINAL`/`SUB-RULE`/`RULE-SET`/逻辑规则与 GeoData 依赖类型出现在远程 classical 集内；拒绝任何 `path`/`file`/`script` 语义。
3. **路径**：快照路径完全由 `sourceId/setId/sha256/format` 生成；provider `path` 固定为 `sources/<sourceId>/<setId>/<sha256>.<ext>`；provider `name` 固定 `vanta-remote-<sourceId>__<setId>`，均过 `is_safe_provider_name` / `is_safe_relative_provider_path`；加载/恢复时校验持久化 ID 与路径并在删除前重新生成校验路径。
4. **系统键**：manifest 与条件集都不能携带 `dns`/`tun`/`sniffer`/`hosts`/`ports`/`profile`；`ConfigEngine` 现有 `FORBIDDEN_RUNTIME_KEYS` 与 `sanitize_provider_map` 不变，远程路径只产出 `rule-providers` + `rules` 两类节点。
5. **有效配置展示**：`effective_config.rs` 已对 `proxy-providers`/`rule-providers` 脱敏/摘要，远程来源沿用该视图，不把完整规则集通过 IPC 发给 WebView（列表只给摘要/分页/计数）。
6. **IPC**：新增命令全部走 `src/services/tauri.ts` 封装并提供 plain-browser fallback（返回安全空列表/禁用写操作，或返回可识别错误，不得伪装成功）；不新增 Tauri 权限/插件（沿用 `core:default` invoke 通道与既有能力）。
7. **TUN 特权服务同步**：
   - 根服务（`vanta-service`）以 `-d ROOT_DATA_DIR` 运行 Mihomo；用户态 appData 目录中的快照对根进程不可直接信任。
   - `sanitize_runtime_yaml` 对 `rule-providers` 增加约束：`type: file` 的 `path` 必须严格匹配 `sources/<safeSourceId>/<safeSetId>/<64hex>.<ext>`（无 `..`/绝对路径/符号链接/额外段），否则拒绝整个配置；其余路径保持现有 provider 规则。
   - `prepare_root_config`/reload 流程：解析清洗后 runtime 中引用的 `type:file` 路径 → 从用户 appData（`policy.config_dir` 父目录）逐个以 `O_NOFOLLOW` 有界读取 → 校验 sha256 与路径中 `<sha256>` 一致 → 以 root 拥有 0600 权限写入 `ROOT_DATA_DIR/.staging` 后原子 rename 到 `ROOT_DATA_DIR/sources/...`。已存在的旧快照保留到 reload 成功后再清理（支持失败回滚）；删除源/集时在用户态事务成功 reload 后再由下一次同步清理根目录副本。
   - 根服务不执行任何用户可写路径文件；根 Mihomo 只读取根拥有的 `ROOT_DATA_DIR/sources/...`。同步失败 → reload 失败 → 走 §4 回滚。
   - TUN 关闭时只维护用户 appData 快照；再次开启 TUN 时按当前 runtime 懒同步（与核心更新/service 同步模式一致）。

### 5.1 诊断 code 与 i18n

沿用现有 kebab-case code + `LocalizedDiagnostic`（`code + params`）管线，由 Rust 侧生成 `message`；locale key 加入 `src-tauri/locales/zh-CN.json` 与 `en-US.json` 的 `remote.diagnostics.*`（保持 key 与占位符一致，受 `locale_files_share_keys_and_placeholders` 约束）：

`remote-schema-unsupported`、`remote-limit-exceeded`、`remote-fetch-failed`、`remote-sha-mismatch`、`remote-behavior-mismatch`、`remote-unbound-slot`、`remote-dangling-target`、`remote-shadowed`、`remote-stale`、`remote-snapshot-missing`、`remote-provider-name-collision`、`remote-unsupported-rule-type`。

`DiagnosticOwner { kind: "remoteSource" | "remoteSet", id }`；前端展示 `LocalizedDiagnostic.message`，静态 UI 文案走前端 `react-i18next` 的 `rules.remote.*`（中英双语）。

## 6. IPC、事件与前端

### 6.1 命令（`#[serde(rename_all = "camelCase")]`）

| 命令                                                                                    | 作用                                                                                                            |
| --------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `list_remote_sources`                                                                   | 返回 `RemoteSourceView[]`（脱敏 URL、状态、集摘要、绑定、条目数、诊断摘要）                                     |
| `preview_remote_pack(url)`                                                              | 直连拉取并解析 manifest（不落盘、不激活、不拉取集文件），返回 slots/sets/解析诊断，供添加向导展示               |
| `add_remote_source(url, name?, bindings, priority?)`                                    | 校验全部槽位已绑定且目标可解析，执行完整获取+校验+暂存+事务提交+重编译，返回 `RemoteSourceView`                 |
| `update_remote_source(id, bindings?)`                                                   | 手动刷新单源（与定时刷新同一路径）；新 manifest 槽位缺少绑定则拒绝并返回 `remote-unbound-slot` 所需槽位，不提交 |
| `set_remote_source_bindings(id, bindings)`                                              | 校验覆盖当前 manifest 全部槽位且目标可解析，修改绑定并在配置事务内重编译/回滚                                   |
| `set_remote_source_enabled(id, enabled)` / `set_remote_set_enabled(id, setId, enabled)` | 启用/禁用并在配置事务内重编译/回滚                                                                              |
| `set_remote_source_priority(id, priority)`                                              | 调整规则顺序并在配置事务内重编译/回滚                                                                           |
| `remove_remote_source(id)`                                                              | 暂存删除源/快照/生成规则，配置事务内重编译，失败还原；成功后清理 `.trash` 与根服务副本                          |

### 6.2 事件与告警

- `remote-sources-changed`：任何源状态/快照/绑定变化后发送完整摘要（或按 id 的增量）。
- 失败同时复用 `background-error`（`source: "remote-rules"`）以走现有告警/提示通道。
- 陈旧/失败告警扩展 `alerts.rs`：
  - `AlertStateFile.sent` 键命名空间化（如 `profile:<id>:<kind>`、`remote:<sourceId>:<category>`），`prune_state` 的活跃集合同时包含当前 profile 与当前 source id，并相应扩展 `MAX_ALERT_ENTRIES` 上限（不低于活跃实体数 × 2）；
  - 新增 `RemoteSourceAlertEvent` / 事件 `remote-source-alert`；应用内事件为 guaranteed 通道，OS 通知仅在无窗口焦点时 best-effort，避免与 `background-error` 重复提示；
  - 去重键稳定为 `(sourceId, errorCategory)`，成功恢复后清理对应键，状态保存失败时回滚去重并抑制本轮通知（复用现有 `commit_alert_state` 模式）。

### 6.3 前端

- `src/types/vanta.ts`：`RemoteSourceView`、`RemoteSetView`、`RemotePackPreview`、`RemoteBinding`，以及新增设置字段。
- `src/pages/Rules.tsx`：新增“远程规则包”分区——源列表（名称、状态、最后更新、条目数、启用开关、刷新/删除）、添加向导（粘贴 URL → 预览 slots/sets → 绑定槽位 → 确认）、诊断展示；删除源使用 `ConfirmDialog` 二次确认并说明会移除快照与绑定；刷新按钮防重复提交。
- `src/pages/Settings.tsx`：`remoteRulesAutoUpdate`（默认 true）、`remoteRulesUpdateIntervalHours`（默认 24，0 = 关闭），接入设置搜索索引（`settingsSearch`）。
- i18n：新增 `rules.remote.*`、`settings.remoteRules.*`（前端双语语言包）；后端诊断走 `core::i18n`/Rust locale 文件（§5.1）。

### 6.4 设置传播矩阵

新增 `AppSettings` 字段（`#[serde(default)]` 兼容旧配置）：

- `remote_rules_auto_update: bool`（默认 `true`）
- `remote_rules_update_interval_hours: u32`（默认 `24`，`0` = 关闭）

必须同步更新：`AppSettingsView`（`models/app.rs`）、`SettingsPatch` + `SettingsPatch::validate`（间隔限制 `0..=8760`）、`sanitized()`、`Default`、TS `AppSettings` 类型（`src/types/vanta.ts`）、store 默认值与 `uiSlice` 合并（`src/stores/`）、Settings UI + 搜索索引、`src-tauri/locales/{zh-CN,en-US}.json` 与前端语言包、旧配置反序列化测试。语义：全局 `remoteRulesAutoUpdate=false` 或全局间隔 `0` 为硬关闭，单集 `intervalHours` 不能覆盖开启；开启时单集有效间隔 = `set.intervalHours ?? 全局间隔`（无有效启用集的源按全局间隔做 manifest 检查）。

## 7. 调度与备份

- `scheduler.rs`：新增任务，60s tick；源启用、`remoteRulesAutoUpdate=true`、全局间隔 > 0 才调度；单源有效间隔 = 启用集有效间隔的最小值（manifest + 全部集作为一次原子刷新）；失败 30 分钟退避（`failed_at` 按 sourceId 记录，进程内 map 同现有模式；`last_error` 持久化）；拉取后仅在快照/绑定/顺序变化时触发 `apply_remote_sources_transaction`；`user_stopped` 不影响规则刷新。
- 备份（`core/backup/` + `core/snapshot.rs`）：
  - `SNAPSHOT_VERSION` 升至 4（仍兼容读取 v2/v3；旧备份无 `remoteSources` 时视为空）；云端 `SnapshotPayload` 新增 `remote_sources` 用户配置字段（id、name、manifest_url、enabled、priority、bindings、每集 enabled 映射），**不包含**快照文件、`snapshot`/`previous` 指针、ETag/Last-Modified、`last_manifest`/条目数/状态/错误等派生或设备相关字段。
  - 云端恢复：写入清洗后的 `sources.json`（无快照/无 ETag/无派生元数据），源标记 `Stale/Idle`；编译时因无快照整源跳过，不阻塞核心启动；网络可用后调度器全量拉取 manifest 与各集并恢复规则。恢复失败不覆盖现有 `sources.json`（复用 snapshot 恢复日志/校验与回滚）。
  - **本地备份**继续使用 `backup-local/*.json` 单文件格式（v4 兼容读取 v2/v3 旧文件）：在 `SnapshotPayload` 内增加 `remoteSnapshotFiles[]`（路径 + sha256 + base64 内容）与 `remoteSources.fullSources`（完整 `sources.json` 快照元数据），只包含每个源 last-good + previous，总解码大小 ≤ 256MB；写入前校验路径安全与每个快照 sha256，恢复时全部校验通过再写入 `sources.json` 与内容寻址快照路径并纳入 restore journal 回滚；任一校验失败保留现有配置不覆盖。云端 `export_snapshot` 不写 `remoteSnapshotFiles`/`fullSources`。
  - 旧版本兼容：无 `sources.json` → 视为空；`AppSettings` 新字段 `#[serde(default)]`；`overrides.json` 不变，无迁移。

## 8. 测试与验收

### 单元测试（Rust）

- manifest 解析：合法、未知字段、schema 版本、slot/set 上限、intent 未声明、id 非法、`intervalHours` 越界、`sha256` 格式非法。
- 条件集解析：四种形态（domain/ipcidr/classical/mrs）、behavior/format 错配、非法条目、domain 中 IP 字面量拒绝、CIDR host-bit 规范化视图、禁止 `MATCH`/`FINAL`/`RULE-SET`/逻辑规则、禁止 `GEOIP`/`GEOSITE`/`IP-ASN` 等 GeoData 类型、超限、超长行、mrs 魔数与组合矩阵。
- 快照与存储：内容寻址路径、sha 校验、pin 不匹配拒绝、临时文件清理、last-good/previous 轮转、删除 staging/还原、孤儿清理、总字节预算、加载/恢复时非法 ID/路径穿越拒绝、未知 `sources.json` 版本只读拒绝。
- 编译：provider 路径与快照路径一致且位于 Mihomo `-d` home 下（`mihomo -t` 验证）、provider 名冲突 Error、`RULE-SET` 生成与目标解析、悬空目标 Error 且配置事务拒绝/启动时整源省略（不落 `MATCH`、不部分降级）、顺序确定性（本地非终止 → 远程 → 本地 MATCH → profile）、本地 MATCH 存在时远程规则可达、遮蔽诊断范围、provider 名/路径通过 `sanitize_provider_map`。
- 刷新与 304：304 无操作、同 sha 不 reload、304 前本地快照缺失/损坏/ pin 变化触发全量 GET 并拒绝 pin 不匹配、失败保留 last-good、新 manifest 新槽位缺绑定在提交前拒绝、刷新失败不改绑定/本地规则。
- 回滚：controller 非 2xx/传输断开/`mihomo -t` 失败时 `runtime.yaml`、`sources.json`、内存 sources、暂存快照/删除 `.trash` 完整恢复并重新 reload 旧配置；与 `apply_overrides` 并发不回滚覆盖。
- 安全：URL token 脱敏、`http://` 拒绝、URL userinfo 拒绝、私有地址/私网解析域名拒绝（直连 `PublicOnlyResolver`）、跨源重定向拒绝、provider 路径/名称安全、TUN 根服务同步校验 sha256 并拒绝符号链接/越界/未校验文件。
- 备份恢复：云端恢复（无快照）离线启动不阻塞且联网自动重拉、pin + 304、本地备份含 yaml/mrs 快照恢复、缺快照/sha 不符/超限拒绝且不覆盖现有配置、损坏 `sources.json` 回退 `.bak`、v2/v3 旧备份兼容。
- 告警/诊断：remote 告警按 `(sourceId, category)` 去重且不被 profile prune 删除；双语 locale key/占位符一致。
- 设置/调度：完整传播链（`AppSettingsView`/`SettingsPatch::validate`/`sanitized`/TS/store/search/locale）与旧配置反序列化；全局关闭硬约束、per-set 间隔、退避、仅变化触发重编译。
- GeoData bootstrap：无 GeoData + 远程包（classical 含 geo 类型应被解析拒绝；其它远程包）核心仍可启动。

### 前端测试（Vitest + Testing Library）

- 添加向导：预览 → 绑定缺失拦截 → 成功/失败态。
- 列表：状态/陈旧/错误展示、启用/禁用、刷新按钮防重复、删除二次确认（取消不删除）、plain-browser fallback 返回安全空态/不可用提示。
- 诊断渲染与 i18n、设置项与搜索。

### 端到端手动验收

1. 添加 Loyalsoldier + blackmatrix7 + meta-rules-dat 各一集（非 TUN 与 TUN 各一遍）→ 核心启动、规则生效（P2 用 controller/`mihomo -t` 验证；P3 后 `rule_test` 可命中）。
2. 断网重启 → 使用本地快照正常启动，标记 `Stale`。
3. 设置 pin 后刷新时上游篡改/超限/behavior 错配/缺新槽位绑定 → 拒绝并保留旧配置，出诊断与告警；无 pin 的内容更新成功。
4. 绑定指向不存在策略 / 删除被绑定策略 → 配置事务拒绝或整源禁用，报 Error 且不部分生效。
5. 核心 reload 失败注入（含删除源、TUN 服务同步失败）→ `runtime.yaml`、`sources.json`、快照/根副本回滚，核心仍按旧配置运行。
6. 恢复云端备份（无快照）→ 离线可启动；网络恢复后自动全量拉取并生效。
7. 全新安装无 GeoData → 添加远程包不阻塞核心启动，GeoData 经代理下载后热重载完整规则。

## 9. 实施阶段

| 阶段                        | 交付                                                                                                                                                                                                                                                                                                                                              | 主要触点                                                                                                                                                                                                             |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **P1 获取与托管**           | `sources.json`（含加载校验/版本保护）、manifest/条件集解析（含白名单与上限）、内容寻址快照、sha/pin、直连 HTTPS+SSRF+上限、304 校验、IPC 列表/预览/添加/刷新/删除、设置完整传播链、scheduler 任务、诊断与告警基础                                                                                                                                 | 新增 `core/sources/{mod,manifest,parse,store,fetch,diagnostics}.rs`；`paths.rs`；`models/app.rs`；`scheduler.rs`；`alerts.rs`；`commands/mod.rs`；`types/vanta.ts`；`services/tauri.ts`；Settings/Rules 前端与语言包 |
| **P2 编译、事务与特权同步** | slot→`TargetRef` 绑定与 fail-closed、`RULE-SET` 规则生成与固定顺序（含本地 MATCH 处理）、provider 路径/名称冲突校验、`config_engine`/`composer` 接入 `type: file` provider、`apply_remote_sources_transaction` 与完整回滚、`platform/service.rs` + `bin/vanta-service.rs` 根快照同步与 `sanitize_runtime_yaml` 约束、`rule_verify` 对远程集的支持 | `config_engine.rs`、`composer.rs`、`policy/{mod,diagnostics}.rs`、`manager.rs`、`commands/mod.rs`、`platform/service.rs`、`bin/vanta-service.rs`、`rule_verify.rs`                                                   |
| **P3 体验与韧性**           | 添加向导、Rules 页分区、诊断/告警展示、i18n、本地备份归档与云端恢复、`rule_test` 展开本地快照、失败注入测试                                                                                                                                                                                                                                       | `Rules.tsx`、`Settings.tsx`、`types/vanta.ts`、`services/tauri.ts`、`backup/`、`snapshot.rs`、`alerts.rs`、`rule_test.rs`、语言包                                                                                    |

## 10. 显式取舍与开放问题

1. **v1 以集为原子单位**：不支持单条规则改目标；用户需要细粒度时自行 fork 到本地规则（后续可加 `origin` 与展开模式）。
2. **v1 拉取不走代理**：统一直连 + `PublicOnlyResolver`，优先保证 SSRF/DNS rebinding 边界；后续如需代理拉取，需先实现预解析校验 + 固定 IP CONNECT 并单独审计。
3. **sha256 不等于签名**：内容寻址只保证快照完整性与可复现；pin 是可选的上游内容固定；发布者身份认证/签名包留待后续版本。
4. **mrs 不展开条目**：条目数未知、`rule_test` 无法逐条预览；换来加载性能与包体优势；只开放实测支持的 behavior+format 组合，受单集/全局字节预算约束。
5. **云端备份不含快照**：恢复后清除派生元数据/ETag 并需要一次联网全量刷新；本地备份保留 last-good + previous 快照并受 256MB 总量约束。
6. **规则顺序固定分层**（guard → 本地非终止 → 远程 → 本地 MATCH → profile）：不提供任意插入点；本地 MATCH 移至远程规则之后以保证远程可达；遮蔽诊断仅覆盖可证明场景（终止规则/精确条件/可展开集的受限关键词扫描）。
7. **TUN 根服务同步**：根 Mihomo 只读取根拥有的 sha256 校验副本；用户态快照更新/删除在 reload 成功后才清理根副本，牺牲一次文件复制换取特权边界安全。
8. **远程包不能声明 `MATCH` 或 GeoData 依赖规则**：兜底规则永远由本地/profile 控制；GeoData 规则留在本地/profile，保证首次启动 bootstrap 不变量。
9. **不自动替换第三方完整 Clash 配置**：需要“导入第三方完整配置”的场景走一次性导入适配（组名映射为本地 `Policy`），不是本方案范围。
