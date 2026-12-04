# 可信认证者决策记录（Trusted Verifier）

- 日期：2026-12-04
- 状态：已实现，待部署与人工验收
- 范围：`open-campus` 官方账号是否成为 Trusted Verifier，以及认证签发/撤销能力
- 记录规则：每轮把已确定的结论和理由追加到这里；未定问题列在末尾。

## 背景（已核对）

- 线上官方号：`official.open.oak.md`，DID `did:plc:vcwy72su266i5wui6gcaq5ru`。
- 当前只有一条 `verifications` 记录，issuer 是 `did:web:open.oak.md`（`system.open.oak.md`），subject 是官方号。
- 线上 `app.bsky.actor.getProfile` 返回 `verifiedStatus = "valid"`、`trustedVerifierStatus = "none"`。
- 当前后端把 `trustedVerifierStatus` 硬编码为 `"none"`（`server/src/views.rs`），且 `createRecord` 不支持 `app.bsky.graph.verification`。
- 本站没有与公网 Bluesky 联邦；这里的 Trusted Verifier 只是本站 AppView 的身份和权限，不会被公网 Bluesky 认可。

## 已确定

### D1 讨论强度：细问

理由：涉及生产签发权、滥用风险和部署回滚，需要检查目标、约束、取舍和默认假设。

### D2 保留决策记录

理由：后端、迁移、运维和运营策略会跨多轮，需要留下「为什么这样设计」的依据。

### D3 目标：完整签发能力

- 结论：官方号要能在客户端给其他账号签发认证、撤销认证，而不只是显示认证者身份。
- 理由：用户明确选 A；只做身份标记会出现客户端入口可用但服务端写入失败的问题。
- 影响：需要补 PDS 的 `app.bsky.graph.verification` 写入/删除路径，以及可信名单和权限校验。

### D4 时间：不绑定 12/5 软上线和 12/7 公告

- 结论：作为上线后的独立迭代，不阻塞本次官方号上线。
- 理由：现有 `verifiedStatus = valid` 已满足上线清单的认证展示要求；签发权涉及滥用和回滚风险，不适合仓促上线。

### D5 第一批对象：平台自营账号 + 校内组织账号

- 结论：首期只认证平台自营账号（官方号、系统号、未来运营号）和校内组织账号（社团、学生会、校园媒体）；个人校园大使和开放申请放后续。
- 方式：运营侧人工名单，首期控制在 5–20 个；这是运营约束，不是服务端强制白名单（见 D10）。
- 理由：组织账号比个人争议小、容易核实；避免“蓝勾”变成人情认证或付费认证。

### D6 操作者：官号本人在客户端操作

- 结论：由 `official.open.oak.md` 登录客户端签发；每位运营使用独立 App Password，不共享主密码。
- 理由：客户端已有认证入口，操作路径最短；独立 App Password 可以区分操作者并单独吊销。
- 影响：服务端审计需要记录 `app_password_id`；签发权限绑定在官号 DID 上。

### D7 可信名单：数据库表

- 结论：新增数据库表维护 trusted verifier 名单，可在线增删，不依赖重启。
- 理由：用户明确选 A；便于审计“谁在什么时候加入/移除”。

### D8 撤销与审计：一期全做

- 结论：一期同时实现签发、撤销和审计日志；审计至少记录 issuer、subject、时间、操作者。
- 理由：认证是公开信任信号，发错必须能撤回；客户端已有“移除认证”入口，服务端不实现会留下不可维护的数据。

### D9 保留 system 认证记录

- 结论：保留 `system.open.oak.md` 对官方号的认证记录。
- 理由：被认证与认证者是两个正交维度；保留可以作为官号身份的兜底。

### D10 不做 subject 白名单

- 结论：服务端不限制被认证对象的类别，官号可以认证任意本站账号；对象范围靠运营流程控制。
- 技术兜底（不是策略白名单）：subject 必须存在、是本站活跃账号、不能是自己；外部镜像账号和停用账号拒绝。
- 风险：官号被盗后，攻击者可以给任意本站账号发蓝勾，只能事后用 SQL 清理。
- 理由：用户明确选 B，首期优先降低实现复杂度。

### D11 不做管理员止损接口

- 结论：不新增 admin API；出问题用受控脚本移除 verifier 或停服务。
- 风险：止血依赖脚本和运维响应时间，没有在线一键熔断。
- 理由：用户明确选 B。

### D12 名单管理：受控脚本/CLI

- 结论：用脚本封装可信名单的增删、校验和审计，不手写 SQL；不做后台页面。
- 理由：用户明确选 B；首期规模小，脚本足够，且比裸 SQL 少踩审计字段。

### D13 移除可信认证者不影响已签发认证

- 结论：从可信名单移除只停止新签发；已经签发的认证继续有效，继续在 profile 上显示。
- 实现含义：`build_verification_state` 不按“当前可信名单”过滤认证记录；名单只决定 `trustedVerifierStatus` 和签发权限。
- 风险：官号被盗后，即使把它移出名单，已发出的认证仍然有效；需要单独的清理动作。
- 理由：用户明确选 C。

### D14 发送 verified / unverified 通知

- 结论：签发时给 subject 发 `verified` 通知，撤销时发 `unverified` 通知。
- 理由：客户端已经支持这两种通知和偏好开关，服务端插入成本低；被认证人应当知道状态变化。

### D15 认证文案改为 Open Campus

- 结论：认证相关说明里的 “Bluesky” 改为 “Open Campus”，先覆盖中英文。
- 理由：本站由 Open Campus 运营，继续写“由 Bluesky 选择”会误导用户。

### D16 认证永久有效

- 结论：认证不自动过期，直到手动撤销；运营侧每学期人工复核。
- 理由：首期对象少，自动过期需要后台任务、通知和续期流程，收益不大。

### D17 不做清场脚本命令

- 结论：不提供 `revoke-all` / `purge` 子命令；事故清场用手写 SQL，步骤写进 runbook。
- 风险：结合 D10（不限制 subject）、D11（没有 admin API）和 D13（移除 verifier 不影响旧认证），官号被盗后的止血依赖运维手速和 SQL 正确性。
- 缓解：runbook 提供经过测试的事务模板，并在执行前强制备份数据库。
- 理由：用户明确选 B，首期不扩大脚本权限面。

### D18 “Learn more” 保留 Bluesky 博客链接

- 结论：保留现有 Bluesky 博客链接，文案改成中性的“了解认证机制”，不再写“在 Bluesky 上了解”。
- 理由：用户明确选 A；首期不新建站内认证说明页，也不假装已有本地文档。

### D19 初始可信名单只放官方号

- 结论：只把 `official.open.oak.md` 加入 `trusted_verifiers`。
- 理由：`system.open.oak.md` 只是既有 issuer；按 D13 不过滤认证记录，它的认证仍会显示，不需要额外的 verifier 身份。

## 实现记录（2026-12-04）

- 后端：新增 `server/src/xrpc/verification.rs`，接入 `createRecord` / `deleteRecord` / `applyWrites`，补 `verified` / `unverified` 通知和分组通知渲染。
- 数据：新增 migration v12 `server/src/db/verification.sql`（`trusted_verifiers`、`verification_audit_log`）。
- 审计：`app_password_id` 从 JWT claims 写入 `verification_audit_log`，CLI 名单变更也写审计。
- 运维：新增 `open-campus-server trusted-verifier` 子命令、`scripts/trusted-verifier.sh` 和 runbook 的名单管理/事故清场 SQL。
- 前端：认证相关文案改为 Open Campus，链接文案改为中性的“了解认证机制”；更新 `en` / `zh-CN` / `zh-TW` / `zh-HK` 并重新编译。
- 测试：
  - `cargo test --manifest-path server/Cargo.toml`：145 passed，0 failed，1 ignored。
  - `just check-server`：通过。
  - `just smoke-isolated`：全部通过。
  - `just lint-web`：通过。
  - `just test-web`：452 passed。
- 尚未执行：生产部署；生产 `trusted_verifiers` 尚未写入官方 DID。
- 部署前注意：当前工作区还有未提交的内容过滤、Following 等改动；`deploy-server.sh` / `deploy-web.sh` 会发布整棵工作树。未确认这些改动也要上线前，不要直接跑部署脚本。建议先单独提交/切分支，只带 Trusted Verifier 相关改动。

已知限制：

- `importRepo` / CAR 恢复到 verification 记录时仍会走签发校验，可能写通知/审计；未做专门的导入旁路。
- 无 subject 白名单、无在线 admin 熔断、无 `revoke-all` 脚本；事故清场按 runbook 的事务 SQL。
- 官方号成为 verifier 后，客户端点击 badge 打开 verifier 说明，不展示 `system` 的既有认证列表；该记录仍由 API 返回。

## 实现计划（已执行）

### 范围

做：

- 官方号成为 Trusted Verifier，可在客户端签发/撤销认证。
- AppView 返回 `trustedVerifierStatus = "valid"`。
- 服务端写入 `verifications`、发送 `verified` / `unverified` 通知、记录审计。
- 受控 CLI 管理可信名单。
- 认证文案从 Bluesky 改为 Open Campus。

不做：

- subject 白名单、admin API、`revoke-all` 脚本、自动过期、公网联邦、后台页面。

### 1. 数据库迁移 v12

新增 `server/src/db/verification.sql`：

```sql
CREATE TABLE IF NOT EXISTS trusted_verifiers (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    note TEXT,
    created_at TEXT NOT NULL,
    created_by TEXT
);

CREATE TABLE IF NOT EXISTS verification_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    issuer_did TEXT NOT NULL,
    subject_did TEXT,
    uri TEXT,
    app_password_id TEXT,
    details_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);
```

在 `server/src/db/migrations.rs` 增加 version 12。迁移只建表，不插入官方号；生产环境用 CLI 加入，避免新环境里 DID 还不存在时触发外键。

### 2. AppView 视图

改 `server/src/views.rs::build_verification_state`：

- `verifications` 仍按 `subject_did` 全量返回，不按当前可信名单过滤（D13）。
- 单次查询同时取认证行和 `EXISTS(trusted_verifiers)`，避免每个 profile 两次往返。
- 有认证或 DID 在可信名单时返回 `Some`：
  - `verifiedStatus`：有认证行时为 `"valid"`，否则 `"none"`。
  - `trustedVerifierStatus`：在名单内为 `"valid"`，否则 `"none"`。
  - `verifications`：现有行，`isValid = true`。
- 这样官方号即使还没有签发任何认证，也会显示 scalloped verifier 标识。

### 3. PDS 写入与撤销

新增 `server/src/xrpc/verification.rs`，并把 `app.bsky.graph.verification` 接入 `server/src/xrpc/repo.rs`：

- `create`：
  - issuer 必须在 `trusted_verifiers`，否则 4xx。
  - `subject` 必须存在、`is_external = 0`、`account_type = 'active'`、不是 issuer 自己。
  - 同一 issuer/subject 不能重复。
  - `handle_snapshot` / `display_name_snapshot` 以数据库为准，忽略客户端传值。
  - 写 `verifications`，同时写 `aux_records`，让 `getRecord` / `listRecords` 能读。
  - 插入 `notifications`：`reason = 'verified'`，recipient = subject，author = issuer。
- `delete`：
  - 只能删除 issuer 自己的记录。
  - 删除 `verifications` 和 `aux_records`。
  - 插入 `notifications`：`reason = 'unverified'`。
- `applyWrites` 复用同一套 create/delete，避免批量接口绕过校验。
- 未受信任账号直接调用返回明确错误，不静默成功。

### 4. 审计

- 在 `server/src/auth.rs` 增加返回完整 `Claims` 的 helper，保留 `app_password_id`。
- `createRecord` / `deleteRecord` / `applyWrites` 成功后在同一个事务里写 `verification_audit_log`：
  - `action`：`create` / `delete`
  - `issuer_did`、`subject_did`、`uri`
  - `app_password_id`
  - `created_at`
- CLI 的名单增删也写审计，`actor` 记录为 `script:<user>@<host>`。

### 5. 受控 CLI 与包装脚本

- 在 `server/src/main.rs` 增加子命令，启动服务前分流：
  - `open-campus-server trusted-verifier list`
  - `open-campus-server trusted-verifier add <did> --note <text> --actor <text>`
  - `open-campus-server trusted-verifier remove <did> --actor <text>`
- CLI 跳过 `validate_security()`，只打开 DB 和执行迁移。
- 增加 `scripts/trusted-verifier.sh` 或 `just` 配方，封装容器内执行：
  - 生产：`podman exec open-campus-api open-campus-server trusted-verifier add did:plc:...`
  - 本地：对 `server/data/open-campus.db` 执行同一命令。
- runbook 增加事故清场 SQL：备份后在一个事务里删除该 issuer 的 `verifications`、`aux_records` 和通知，并写一条 `revoke-all` 审计。

### 6. 前端文案

改 `social-app` 子模块：

- `src/components/verification/VerifierDialog.tsx`：`selected by Bluesky` → `selected by Open Campus`。
- `src/components/dialogs/nuxs/InitialVerificationAnnouncement.tsx`：同步改。
- `src/components/verification/VerificationsDialog.tsx`：链接文案改为中性的“了解认证机制”，URL 保持 Bluesky 博客（D18）。
- 更新 `zh-CN` / `zh-TW` / `zh-HK` / `en` 的 `messages.po`，重新跑 `intl:extract` / `intl:compile`。
- 前端改动在 `social-app` 子模块单独提交，主仓记录子模块指针。

### 7. 测试

- 集成测试：
  - 可信 verifier 签发成功，profile 返回 `verifiedStatus = "valid"`。
  - 非可信账号签发返回 4xx。
  - 自认证、外部镜像账号、停用账号被拒绝。
  - 重复签发被拒绝。
  - 撤销后 profile 不再返回该认证，并产生 `unverified` 通知。
  - 从可信名单移除后，旧认证仍显示（D13），但新签发失败。
  - 审计行包含 `app_password_id`。
  - CLI add/remove 生效并写审计。
- `getRecord` / `listRecords` 对 verification 返回记录。
- 扩展 `scripts/smoke.py` 或新增独立冒烟用例。
- 手工验收：官号登录 → 认证测试账号 → 对方收到通知、主页出现蓝勾 → 撤销 → 收到 unverified 通知。

### 8. 部署与验收

- 生产先 `VACUUM INTO` 备份数据库。
- 构建并部署 API 镜像；前端文案改动需要同时重建 edge/web。
- 部署后用 CLI 把官方 DID 加入可信名单。
- 验证：
  - `getProfile?actor=official.open.oak.md` 返回 `trustedVerifierStatus = "valid"`。
  - 测试账号被认证后返回 `verifiedStatus = "valid"`，`issuer` 是官方 DID。
  - 官号未被加入名单前，`createRecord` 签发返回 4xx。
- 回滚：回退镜像；表是新增的，保留无害；必要时用 SQL 删除 `trusted_verifiers` 行停止新签发（D13 下不会影响旧认证）。

### 验收标准

- [ ] 官方号资料页显示 scalloped verifier 标识和“你是可信认证者”文案。
- [ ] 官方号能给本站活跃账号签发认证，对方主页显示“Verified by Open Campus 官方”。
- [ ] 被认证方收到 `verified` 通知；撤销后收到 `unverified` 通知。
- [ ] 非可信账号看不到“认证此账号”入口，直接调接口也失败。
- [ ] `system.open.oak.md` 对官方号的既有认证仍然显示。
- [ ] `verification_audit_log` 能查到每次签发/撤销的操作者和时间。
- [ ] 可信名单 CLI add/remove 可用，且写审计。
- [ ] 中英文认证说明不再出现“由 Bluesky 选择”。

## 待定问题

无。剩余事项属于实现细节，不再改变方案方向。
