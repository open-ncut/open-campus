# 主题色切换 — 决策记录

状态：已实现
日期：2026-12-06

## 背景

`social-app` 目前只有 ALF 的 light / dark / dim 三套主题，「外观」设置里可以切颜色模式、深色主题、字体、字号，但没有换主色/强调色的入口。Android 的 `colorAccent` 在构建时由 `app.config.js` 写死为 `#006AFF`。

## 已确定

### 1. 先做预设主色，再演进到任意颜色

第一版做预设主色（A），同时定好「主色 → 三套 palette」的接口，之后接任意 hex（C）只换数据来源。

理由：预设色可提前校验对比度；派生逻辑和状态层一次到位，避免 C 阶段重写。

### 2. 保留决策记录

结论与理由持续记录在本文件。

### 3. 需求来源是用户建议

真实用户反馈驱动，第一版必须真的可用。

### 4. 目标表面

UI、插画、启动图、`theme-color`/状态栏、邮件跟随主色；分享卡片不跟。

理由：分享卡片有独立社交表达属性，且已有完整主题系统。

### 5. 一个色相，三套模式自动派生

用户只选一个主色，light / dark / dim 自动生成对应 palette。

理由：避免为明暗模式各选一次；黄色等色相在深色下需要更亮的一档。

### 6. 插画改为中性可着色资产

插画/应用内启动页重做成单色或中性 SVG，运行时用主色着色；不为每个预设预生成图片。

理由：任意颜色都能覆盖，新增预设不需要重新出图。

### 7. App 图标固定，只让运行时 chrome 跟随

桌面/PWA 图标保持品牌色；`theme-color`、状态栏/导航栏、favicon、启动背景跟随主色。

理由：iOS/Android/PWA 图标无法用运行时生成的任意颜色；换图标需预置资源 + 系统级切换，收益低。

### 8. 主色跟账号同步

主色作为账号偏好同步，客户端本地缓存一份用于首屏。

理由：跨设备一致；邮件由服务端渲染，需要读得到用户选择。

### 9. 邮件改为 HTML 并按用户主色渲染

一套共享 HTML 模板，5 类事务邮件（密码重置、邮箱验证、邮箱变更、账号删除、登录）全覆盖，只换标题和正文。

备注：现有邮件是 `text/plain`；Resend 同时传 `text` + `html`，sendmail 改成 multipart/alternative。模板必须内联样式，不依赖外部图片/字体。

### 10. 邀请卡保持现状

本期不动 `features/inviteFriends` 的 6 套主题，全局主色不介入。

理由：已上线功能，避免回归。

### 11. 原生启动图改为中性

白/黑 + 中性 logo，不随主色变化。

理由：启动图在 JS 加载前显示，读不到用户偏好。

### 12. 预设由生成器产出

6 个预设全部由 OKLCH 生成器产出，不做逐档手调；预设是生成结果固化，任意色用同一套规则。

理由：避免「预设好看、自定义难看」的两套视觉逻辑。

### 13. 预设数量与色相

6 个：默认蓝、青、紫、粉、橙、靛/墨绿。

选色原则：避开红、绿（错误/成功语义），每个都要过三套模式和状态栏的对比度。

### 14. 对比度分阶段处理

v1 在预设阶段做对比度校验并固化；任意色（C）上线前必须补自动夹取。

理由：预设可控，任意色不可控；不能把不可读的按钮留给用户。

### 15. 默认预设也走生成器，接受色差

默认蓝由生成器产出，不精确沿用 `#006AFF` / dark `#0F73FF`；App 图标保持品牌蓝，接受 UI 与图标之间的轻微色差。

后果：现有用户会看到默认主题的蓝色发生轻微变化。

### 16. 任意色上线前必须补对比度门禁

C 阶段在运行时和服务端都做对比度夹取/回退，不依赖用户自觉。

## 技术决定（由实现方定）

- **同步载体**：复用 `app.bsky.actor.getPreferences/putPreferences` 的 preferences 数组，增加自定义 `$type` 条目；用 sdk 的 `updatePreferences` 做原始数组的 read-modify-write，未知类型会保留，不新增独立接口。
- **首屏**：本地 persisted 缓存是首屏来源；Web 的 `theme-init.js` 仍只处理明暗模式，主色在 React 挂载后应用；新设备可能看到一次切换。
- **服务端邮件**：不实现完整 OKLCH；优先使用客户端写入的已生成 `color`，回退到预设 id 映射和品牌蓝，并按对比度选择头部前景色。主色从 `user_preferences.preferences_json` 读取。
- **生成器**：在 `src/alf/util/` 自研 OKLCH 转换与 palette 派生，不引入新的颜色库；`ThemeProvider` 已有 `themesOverride`，直接接入。

## 实现进度

### 第一步（已完成）

- 新增 `src/alf/util/oklch.ts`：sRGB ↔ OKLCH、色域裁剪、按目标 WCAG 相对亮度反解颜色。
- 新增 `src/alf/accentPresets.ts` / `src/alf/accent.ts`：6 个预设、三套模式 palette 生成、缓存。
- `persisted` 增加可选 `accent` 字段，旧数据不会因 schema 校验失败被整体丢弃。
- `useThemePrefs` 增加 accent；`App` / `App.web` 通过 `themesOverride` 注入。
- 外观设置新增 Accent color 色板：44px 触控区、选中勾、无障碍标签。
- 测试：OKLCH 往返、6 预设 × 3 模式主色阶、按钮/链接对比度与默认蓝偏差 ≤ 0.1、未知值回退。
- 预览：`/tmp/opencode/theme-color-preview.html`。

实现中发现：

- 橙色在浅色模式的主按钮色为 `#C05400`（偏深），因为按钮固定白字，必须压到 4.5:1。想要亮橙，需要改成「按主色选择前景色」，属后续改动。
- dim 模式主按钮对比度基线是 3.96（现有设计如此），生成器保证不劣化。
- 默认蓝由生成器产出后有 ±1–3 的通道偏移（如 `#E5F0FF` → `#E6EFFF`），符合第 15 条的取舍。

### 第二步（已完成）

- 新增 `social.opencampus.defs#accentPref` lexicon（`lexicons/social/opencampus/defs.json`），客户端通过 `updatePreferences` 做串行 read-modify-write，未知偏好类型保留。
- 新增 `src/state/queries/accent-pref.ts` / `accent-pref-core.ts`：解析、读取、写入；无法识别的值保留但不覆盖。
- 新增 `src/state/shell/accent-sync.tsx`：登录后读取账号偏好，服务端有值时覆盖本地；账号无值时把本地值写回；读取期间用户改动不会被覆盖；登出仅本地。
- 设置页写入改为本地 + 账号同步。
- Web 的 `theme-color` 跟随主色（`useColorModeTheme`），浏览器 chrome 与界面一致。
- 启动图改为中性：`splash-neutral.png` / `splash-neutral-dark.png` / `android-splash-logo-dark.png`，`app.config.js` 背景改为白色 / `#151D28`。
- 启动页插画替换为 CC0 Open Doodles，放在 `assets/illustrations-neutral/`；原 `assets/illustrations/` 版权作品保持不动、不再被引用。Web 启动页 logo 改为跟随主色。
- 启动页插画进一步改为内联 SVG（`reading.svg` → `splashArt.ts`），运行时替换线稿和强调色，插画本体跟随主色；`.webp` 变体保留作 fallback。
- Android 发布脚本 `scripts/android-release/prepare-assets.mjs` 的插画背景/线条改为中性灰。
- 首屏继续使用本地 persisted 缓存；服务端值在挂载后应用，新设备可能看到一次切换。
- 测试：`parseAccentPref` 5 项；`pnpm typecheck`、`just lint-web` 通过。
- 预览：`/tmp/opencode/illustration-preview.html`、`/tmp/opencode/splash-art-preview.html`。

第二步的取舍：

- 启动页插画已支持运行时着色；`assets/images/` 下的次级插画在 Web 仍是原图，Android 发布脚本会替换为中性 doodle。
- 账号切换时本地主色是设备级值，新账号没有偏好时会沿用它；颜色偏好不敏感，暂不按账号隔离。

### 第三步（已完成）

- `accentPref` 增加 `color` 字段：客户端把生成后的 light `primary_500` 一起同步，服务端优先用它，避免两边预设表漂移；旧数据回退到 `accent` id 映射，再退回品牌蓝。
- 5 类事务邮件共用一套 HTML 模板：内联样式、table 布局、不依赖外部图片/字体，头部用主色，前景色按 WCAG 对比度自动选白或深色。
- Resend 同时发送 `text` + `html`；sendmail 改为 `multipart/alternative`，正文统一 CRLF。
- 服务端发送前从 `user_preferences.preferences_json` 读取该 DID 的偏好；读取失败或没有偏好时使用品牌蓝，不阻塞邮件发送。
- 新增 6 个 Rust 单测：预设/自定义色解析、偏好 JSON 解析、对比度前景、HTML 转义、邮件内容、multipart 结构。
- 预览：`/tmp/opencode/email-preview-blue.html`、`email-preview-orange.html`、`email-preview-light.html`。

第三步的取舍：

- 邮件是浅色主题；不跟随 dim/dark，邮件客户端对深色模式的支持不可控。
- 主色只用于头部和强调；正文、验证码保持中性，避免浅色主色导致可读性问题。
- 邮件模板目前是英文，和现有邮件正文一致。

## 待定（执行层面）

- `assets/images/` 次级插画是否也改成可着色 SVG。
- 6 个预设的具体色相/彩度参数，需要出图验收。
- 邮件是否需要中文化/深色模式适配。
