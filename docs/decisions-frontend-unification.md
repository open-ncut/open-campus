# 前端代码整理与 UI / 交互统一决策记录（Frontend Unification）

- 日期：2026-12-07
- 状态：已确认决策与分阶段方案，待当前登录墙/邀请制基线提交后执行
- 范围：`open-campus/social-app`（Web / PWA / Android APK）及 `open-campus` 前端检查脚本与设计规范文档

## 1. 已确定决策（D1–D10）

### D1 讨论强度：深挖

- 结论：采用「深挖」级别对齐全部技术、视觉、交互与工程边界后再动手重构。
- 理由：整理横跨多个自研模块、上游 `OPEN_CAMPUS_CLOSED` 隔离边界、双端视觉、会话 token 自动续期与 Lingui 多语言编译链路，提前排清隐含冲突可避免改造中途返工。

### D2 保留决策记录

- 结论：将所有已敲定的规范与分阶段重构蓝图落盘至 [`docs/decisions-frontend-unification.md`](./decisions-frontend-unification.md)。
- 理由：作为后续分阶段重构以及未来新增校园功能时必须遵守的统一准绳。

### D3 整理边界与上游同步策略：自研模块全面统一 + 上游壳页面按 `OPEN_CAMPUS_CLOSED` 裁剪入口

- 结论：
  - 自研与深度定制模块全面按现代架构重构与统一；
  - 上游高频壳页面（`src/screens/Settings/Settings.tsx`、`src/screens/Settings/AccountSettings.tsx`、`src/view/shell/Drawer.tsx`、未登录壳等）通过 `OPEN_CAMPUS_CLOSED` 条件分支裁剪/收拢不适用入口与残留品牌文案，不做破坏性搬移或重写上游核心大文件。
- 理由：既能彻底统一校园用户体验，又保留未来低成本 cherry-pick 上游 Expo / React Native 底层修复的能力。

### D4 未登录端视觉与主操作路径：Web / Android / 邀请落地页共用一套外壳，「登录」为主按钮

- 结论：
  - 涉及文件：`src/view/com/auth/SplashScreen.web.tsx`、`src/view/com/auth/NativeSplashScreen.tsx`、`src/screens/InviteLanding.tsx`、`src/view/com/auth/LoggedOut.tsx`；
  - 视觉统一：桌面端保留左右分栏，移动 Web、Android 原生首屏与 `InviteLanding` 共用同一套 Open Campus 单栏外壳（淘汰 `InviteLanding` 独立灰底卡片盒，移除 `NativeSplashScreen` 残留的 Bluesky `Logotype` 与无障碍文案）；
  - 主路径层级：在全站「登录可见 + 邀请制注册」前提下，首屏以**「登录」为主按钮（Primary）**、**「使用邀请码注册」为次按钮（Secondary）**，并在首屏底部直接露出**「认领或下架外部同步内容」**链接（直达匿名白名单路由 `LegacyMigrationSettings`，无需先点进登录表单）。
- 理由：全站已切为邀请制与登录墙，日常访客以老用户登录为主、新用户多由 `/invite/{code}` 进入，同时需保障站外原作者无需注册即可一眼找到认领/下架入口。

### D5 已登录设置与侧边栏信息架构：校园三项一级唯一入口 + 修正侧边栏邀请按钮 + 隐藏失效项

- 结论：
  - 设置一级列表保留校园自研三项唯一入口：`邀请码`（`/settings/invite-codes`）、`关联账号`（`/settings/legacy-accounts`）、`信息屏蔽`（`/settings/content-filters`）；
  - 去重与边界理顺：移除 `AccountSettings.tsx` 内重复的「关联账号」入口；理顺 `信息屏蔽`（聚焦未关注同步内容总开关与校园推荐屏蔽词，并提供跳转管理完整屏蔽词）与 `审核工具（Moderation）` 的职责说明；
  - 侧边栏修正：`OPEN_CAMPUS_CLOSED` 下将 `Drawer.tsx` 个人卡片右上角邀请动作从上游 `InviteFriendsDialog` 改为跳转 `/settings/invite-codes`；
  - 隐藏封闭模式失效项：`OPEN_CAMPUS_CLOSED` 下隐藏 `Beta features`（GrowthBook 已禁用）与原生通讯录导入 `Find and invite friends`。
- 理由：高频自研功能放在一级最易发现且无重复跳转，同时清理封闭模式下无效或指向错位的上游入口。

### D6 页面外壳与视觉规范：全面对齐 ALF 平铺分组语法 + 去套娃卡片 + 固化 `DESIGN.md`

- 结论：
  - 自研二级页面统一采用 `Layout.Screen` + `Layout.Header.Outer`（`BackButton` / `Content` / `TitleText` / `Slot`）+ `Layout.Content`，淘汰自研页旧版 `ViewHeader` 与手写外层 `ScrollView`（如 `InviteCodes.tsx`）；
  - 设置与管理类页面统一采用 `SettingsList.Container` + `SettingsList.Group` + `SettingsList.Divider` 扁平分组结构（对标 `AppearanceSettings.tsx`），去除套娃灰底边框卡片，仅在「新生成的一次性邀请码」「账号认领验证口令」等焦点内容上保留单层柔和容器；
  - 字号、间距、圆角、边框与状态标签统一使用 ALF token，消除裸像素魔法值；
  - 新建 `open-campus/DESIGN.md` 固化视觉与去 AI 味规范，并在 `open-campus/social-app/AGENTS.md` 顶部补充路标。
- 理由：消除各页之间和上游原生界面之间的「拼贴感」，通过 `DESIGN.md` 防止后续开发继续引入套娃卡片和硬编码样式。

### D7 操作逻辑与状态反馈契约：分级二次确认 + 乐观静默开关 + 全链路错误重试 + 双端弹窗控件

- 结论：
  - **二次确认（`Prompt.Basic`）**：凡损配额、不可逆删改或丢弃已填内容的操作——**撤销邀请码**（提示不可恢复且不返还当月配额）、**已关联账号切为「停用（opt_out）」或验证下架**、**作者提前结束投票**、**发帖编辑器移除已填文字/图片的草稿投票**——统一弹 `Prompt.Basic` 二次确认；普通帖子**点击投票**保持 X 式单击即投；
  - **开关与动作 Toast 边界**：偏好类即时开关（隐藏未关注同步内容、推荐屏蔽词点选、关联账号「同步/暂停」与「徽章显示」）采用乐观更新/局部忙碌态，**成功不弹 Toast，仅失败回滚并弹错误 Toast**；显式产出/变更动作（生成邀请码、复制口令/链接、完成认领/下架、快捷屏蔽来源）弹明确结果 Toast（可逆动作附带撤销）；
  - **错误与重试**：所有页面/区块/弹窗异步加载失败（含 `InviteCodes`、`InviteLanding`、`LegacyMigrationSettings`、`ShareCardDialog`、`ShortLink`）统一使用 `Admonition type="error"` + 显式「重试 / 返回」按钮（修复 `InviteLanding` 无重试、`ShortLink` 解析失败静默跳 404、`LegacyMigration` 混用旧 `ErrorMessage`）；
  - **共享控件与手势**：抽统一剪贴板复制 helper/组件；所有自研 `Dialog` 统一补齐原生 `Dialog.Handle` 与 Web `Dialog.Close`，关闭后动作严格走 `control.close(() => ...)`，关键交互接入 `useHaptics()`。
- 理由：堵住误触损失配额或丢失草稿的风险，同时避免日常高频交互被多余确认和频繁 Toast 打断，保证 Web 与 Android 手势一致。

### D8 文案与国际化（i18n / Lingui）：对齐 `sourceLocale: 'en'` + catalog 同步校验

- 结论：
  - 所有自研文案统一以**英文**作为源码字面量，并统一采用现代 Lingui 宏（`import {Trans, useLingui} from '@lingui/react/macro'`，`const {t: l, i18n} = useLingui()`），替换裸中文字符串（`LegacyMigrationSettings` / `MirrorBadge` / `Settings`）、中文源宏（`InviteCodes` / `InviteLanding` / `ContentFilters` / `ShareCard` / `SplashScreen.web`）以及旧式 `_(msg\`...\`)`；
  - 时间格式化统一使用 `i18n.date` / `formatDateTime`（替换 `legacy-migration.ts` 手写时间拼接）；
  - 同步提取并补齐 `zh-CN`（及 `zh-TW` / `zh-HK`）`.po` 翻译与编译产物，在 `just check` 中拦截未提取/未编译词条。
- 理由：消除同屏中英混排和切换英文时仍显示中文的问题，并杜绝漏运行 `intl:extract` / `intl:compile` 导致线上渲染成哈希 ID 的风险。

### D9 代码分层、会话感知 XRPC 层与大文件拆分

- 结论：
  - **领域模块化**：将自研代码归拢至 `src/features/{invites,legacyMigration,polls,contentFilters,shareCard}`（`PollComposer` 迁出旧 `src/view/com/composer/poll/`，`src/screens/` 仅留薄路由入口），单文件控制在 400 行以内，彻底拆分 `LegacyMigrationSettings.tsx`（1,294 行）、`PollComposer.tsx`（542 行）、`PollEmbed.tsx`（541 行）、`InviteCodes.tsx`（508 行）、`ShareCardDialog.tsx`（445 行）；
  - **修复裸 `fetch(accessJwt)` 过期不续期隐患**：抽共享会话感知 `campusXrpc` 请求层（登录态委托给当前 session agent 的 `fetchHandler` 以自动触发 `refreshSession` 续期与 401 门禁联动，匿名白名单接口自动走无会话请求）+ 标准 `createQueryKey` TanStack Query hooks，删除 `invite.ts` / `legacy-migration.ts` / `share-card.ts` 三套重复 `xrpcFetch` 与组件内手写 `useEffect + cancelled + useState`；
  - **单一业务规则与现代语法**：合并「外部镜像账号与同步帖判定」（`MirrorBadge.tsx` + `legacy-migration.ts` + `content-filters.ts`）为单一模块；合并复制逻辑；清理违反 React Compiler 规范的冗余 `useCallback`/`useMemo` 与已废弃的 `Button variant` 属性。
- 理由：修复短效 access token 过期后自研接口不续期的隐藏 Bug，收敛重复请求与判定逻辑，大幅降低单文件复杂度。

### D10 推进节奏与防回退门禁：先锁基线再分阶段重构 + `just check` 硬门禁

- 结论：
  - 先保留当前工作区「登录墙 + 邀请制」改动由维护者独立提交为干净基线，随后在新分支分阶段推进重构；
  - 新增前端规范检查脚本并接入 `open-campus/justfile` 的 `check`：拦截自研目录 >450 行 / 20KB 超大文件、拦截新增旧 `ViewHeader` 与裸 `fetch('/xrpc/...')`、拦截自研代码未走 Lingui 的裸中文与过期未编译 catalog。
- 理由：避免大范围重构与功能基线混在一个 diff 导致 review 和回滚困难，并通过自动化门禁防止规范随时间回退。

---

## 2. 目标目录与公共底座设计

```text
open-campus/
├── DESIGN.md                                  # 校园前端视觉与交互设计规范（去 AI 味、ALF 约定）
├── scripts/
│   └── check-frontend-conventions.sh          # 前端防回退门禁脚本（接入 just check）
└── social-app/
    ├── AGENTS.md                              # 顶部增加 DESIGN.md 与自研约定路标
    └── src/
        ├── lib/
        │   └── campus-xrpc.ts                 # 会话感知自研 XRPC 客户端（自动 refreshSession + 匿名降级）
        ├── features/
        │   ├── shared/                        # 或于 src/lib/ + src/components/ 对应位置收拢
        │   │   ├── externalMirror.ts          # 单一外部镜像/同步账号及同步帖判定规则
        │   │   └── useCopyToClipboard.ts      # 统一剪贴板复制 + Toast / Haptics 反馈
        │   ├── invites/                       # 邀请码管理 + 邀请落地页组件与 TanStack Query hooks
        │   ├── legacyMigration/               # 拆分 1,294 行：已关联账号、候选检索、3 步向导、验证状态
        │   ├── polls/                         # PollEmbed、PollComposer（迁出 src/view/）、校验与查询 hooks
        │   ├── contentFilters/                # 信息屏蔽设置区块、推荐词开关与过滤查询 hooks
        │   └── shareCard/                     # ShareCard、ShareCardDialog、ShortLink 解析与分享追踪 hooks
        └── screens/                           # 仅保留薄路由壳（InviteCodes、InviteLanding、Settings 子页等）
```

---

## 3. 交互与视觉对照速查表（Contract Matrix）

| 维度 | 统一规范（Contract） |
| --- | --- |
| 页面顶栏与滚动容器 | 自研二级页面统一 `Layout.Screen` + `Layout.Header.Outer`（`BackButton` / `Content` / `TitleText` / `Slot`）+ `Layout.Content`；禁用旧版 `ViewHeader` 与外层手写 `ScrollView` |
| 设置分组与焦点容器 | 使用 `SettingsList.Container` + `SettingsList.Group` + `SettingsList.Divider` 扁平分组；去除套娃灰底边框卡片；仅一次性邀请码/认领口令等焦点内容使用单层柔和容器；全用 ALF token |
| 不可逆 / 损配额二次确认 | **弹 `Prompt.Basic`**：撤销邀请码、关联账号切「停用（`opt_out`）」或验证下架、作者提前结束投票、移除已填内容的草稿投票；**直接执行**：帖子内点击投票（单击即投） |
| 即时开关 vs 显式动作 Toast | **即时开关**（隐藏同步内容、推荐词点选、同步/暂停、徽章显示）：乐观更新，成功静默，失败回滚并弹错；**显式动作**（生成邀请码、复制、认领/下架完成、快捷屏蔽来源）：弹结果 Toast（可逆项带撤销） |
| 加载失败与重试形态 | 统一 `Admonition type="error"` + 显式「重试 / 返回」按钮；覆盖 `InviteCodes`、`InviteLanding`、`LegacyMigrationSettings`、`ShareCardDialog`、`ShortLink`；禁用旧 `ErrorMessage` 与静默 404 |
| Dialog 双端关闭与回调 | 自研弹窗全部补齐原生 `Dialog.Handle` 与 Web `Dialog.Close`；关闭后导航/状态动作统一放在 `control.close(() => ...)` 内；关键交互配 `useHaptics()` |
| 数据请求与缓存 Key | 自研接口统一经 `campusXrpc`（登录态走 session agent `fetchHandler` 支持 token 自动续期，匿名接口走公开请求）+ `createQueryKey` TanStack Query；禁用组件内 `fetch` 与 `useEffect + cancelled` 手写请求 |
| 文案与时间国际化 | 全部使用英文源码字面量 + 现代宏 `l\`...\`` / `<Trans>`（清理裸中文、中文源宏及 `_(msg\`...\`)`）；日期时间统一 `i18n.date` / `formatDateTime`；`zh-CN`/`zh-TW`/`zh-HK` 同步提取编译 |

---

## 4. 分阶段改造清单（Phase 0 – Phase 5）

### Phase 0：锁定基线与分支准备
- 维护者先行提交当前工作区「全站登录墙 + 邀请制」未提交改动，形成干净基线；
- 确认并协调并行分支 `feat/system-notice` 的合入顺序后，从主分支切出重构分支。

### Phase 1：设计规范与公共底座
- 编写 `open-campus/DESIGN.md`，在 `open-campus/social-app/AGENTS.md` 顶部补充路标；
- 实现会话感知 `campusXrpc` 请求底座，打通登录态 `fetchHandler` 自动续期与匿名降级；
- 收拢单一外部镜像/同步判定规则（`externalMirror`）与统一剪贴板复制 `useCopyToClipboard`；
- 编写 `open-campus/scripts/check-frontend-conventions.sh` 并接入 `open-campus/justfile` 的 `check`。
- 阶段验证：
  - `just --justfile open-campus/justfile lint-web`
  - `just --justfile open-campus/justfile test-web`

### Phase 2：未登录外壳统一与邀请模块重构
- 重构 `SplashScreen.web.tsx`、`NativeSplashScreen.tsx`、`LoggedOut.tsx` 与 `InviteLanding.tsx`，统一 Open Campus 单栏/分栏外壳、「登录」主按钮 /「使用邀请码注册」次按钮层级、首屏直达「认领或下架同步内容」入口，补全失败重试并移除 Bluesky 残留资产；
- 将 `InviteCodes` 与 `InviteLanding` 逻辑迁入 `src/features/invites/`（`<400` 行/文件），改用 `Layout.Header.*` + `SettingsList.Group` + `campusXrpc` + TanStack Query，撤销邀请码接入 `Prompt.Basic` 二次确认。
- 阶段验证：
  - `just --justfile open-campus/justfile lint-web`
  - `just --justfile open-campus/justfile test-web`

### Phase 3：设置与侧边栏入口收口 + 信息屏蔽重构
- 按 D5 裁剪 `Settings.tsx`、`AccountSettings.tsx` 与 `Drawer.tsx`（去重「关联账号」、理顺「信息屏蔽」与「审核工具」边界、侧边栏邀请动作改跳 `/settings/invite-codes`、按 `OPEN_CAMPUS_CLOSED` 隐藏 `Beta features` 与通讯录导入）；
- 归拢信息屏蔽页面与过滤 hooks 至 `src/features/contentFilters/`，对齐英文源宏、乐观静默开关与错误重试。
- 阶段验证：
  - `just --justfile open-campus/justfile lint-web`
  - `just --justfile open-campus/justfile test-web`

### Phase 4：关联迁移大文件拆分与镜像徽章统一
- 将 1,294 行的 `LegacyMigrationSettings.tsx` 拆分为 `src/features/legacyMigration/` 下的职责子模块（已关联账号列表、候选账号检索、三步验证向导、异步轮询与草稿状态 hooks），路由入口保持薄封装；
- 统一使用 `SettingsList.Group`、`campusXrpc`、TanStack Query、`Admonition` 重试、停用/下架 `Prompt.Basic` 二次确认与开关静默更新；
- 清理 `MirrorBadge.tsx` 裸中文并补齐弹窗双端 `Dialog.Handle` / `Dialog.Close`，接入单一 `externalMirror` 规则。
- 阶段验证：
  - `just --justfile open-campus/justfile lint-web`
  - `just --justfile open-campus/justfile test-web`

### Phase 5：投票、分享卡与短链收拢 + i18n 与门禁收官
- 将 `PollComposer` 迁出 `src/view/`，与 `PollEmbed` 一并收拢至 `src/features/polls/` 并拆小文件；移除草稿已填内容投票增加 `Prompt.Basic` 确认；
- 将 `ShareCard`、`ShareCardDialog` 与 `ShortLink` 逻辑归拢至 `src/features/shareCard/`，接入 `campusXrpc`、`Dialog.Handle` / `Dialog.Close` 与短链解析失败重试 UI；
- 清理自研代码中的冗余 `useCallback`/`useMemo` 与废弃 `Button variant`；
- 全量运行 Lingui 提取与编译，补齐 `zh-CN`（及 `zh-TW` / `zh-HK`）翻译；
- 最终门禁验证：
  - `just --justfile open-campus/justfile check`
  - `just --justfile open-campus/justfile test-web-all`
  - `just --justfile open-campus/justfile build-web-fast`

---

## 5. 验收清单（Acceptance Checklist）

- [ ] **目录与文件体量**：所有自研模块已归拢至 `src/features/{invites,legacyMigration,polls,contentFilters,shareCard}`，无自研文件超过 450 行 / 20KB，`src/view/` 不再保留新增自研投票代码。
- [ ] **会话与 Token 续期**：所有自研 XRPC 请求统一经过 `campusXrpc` 与 TanStack Query；access token 过期时可触发自动 `refreshSession` 重试且登出/401 正确联动。
- [ ] **未登录体验（Web + Android）**：首屏与邀请落地页视觉统一、无 Bluesky 残留文案与 Logo；主按钮为「登录」、次按钮为「使用邀请码注册」、底部直达「认领/下架同步内容」。
- [ ] **已登录导航与视觉**：设置一级菜单去重完毕、`Beta features` 与通讯录导入在封闭模式下隐藏、侧边栏邀请指向 `/settings/invite-codes`；全自研页对齐 `Layout.Header` + `SettingsList.Group` 平铺风格。
- [ ] **交互契约**：撤销邀请码、账号停用/下架、提前结束投票、移除已填投票草稿均有 `Prompt.Basic` 确认；投票点击保持单击即投；开关静默乐观更新；所有异步失败态具备 `Admonition` + 重试；自研 Dialog 均含 `Dialog.Handle` / `Dialog.Close`。
- [ ] **多语言切换（`zh-CN` ↔ `en`）**：中文与英文模式下均无中英同屏混排、无硬编码未翻译中文、无未编译导致的哈希 ID；日期时间随语言切换实时更新。
- [ ] **自动化门禁与构建**：`just check`、`just test-web-all`、`just build-web-fast` 全部通过，`check-frontend-conventions.sh` 对违规样本可准确拦截。
