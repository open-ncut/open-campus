# 逆向笔记

只读分析「哆啦校圈」小程序（AppID `wx9ddd73d26fdbacba`），用于核对接口与正文解密，不做写操作。

## 解包要点

PC 微信 4.x 的 `__APP__.wxapkg` 带 `V1MMWX` 加密头：

- 前 1024 字节用 `PBKDF2-SHA1(AppID, "saltiest", 1000)` + AES-256-CBC（IV `the iv: 16 bytes`）解密，取前 **1023** 字节；
- 剩余字节与 `ord(AppID[-2])` 异或，拼起来就是标准 `wxapkg`。
- 解开后在 `app-service.js` 里看 `utils/config.js`（域名）、`utils/api.js`（路由）和 `utils/ase.js`（解密）。

## 核心接口

- `cdn5.dolacc.com/index.php/api/`：时间线 `Postlist/index`（加密）、详情 `wxPostv2/visitPostCdnpw`（加密）、热榜 `wxPostv2/getTop10v3`（明文）、话题 `Wxpostv2/getAllv2Topic`（明文）
- `alipro.dolacc.cn/api/Wxpostv2/getCommentByPagev2`：分页评论（明文）
- `wm.dolacc.com/user/`：刷新令牌 `getHomeFreshkey`、`getFreshkey`

请求头只需 `x-token: x-token` 和可选 `token: <skey>`，无额外签名。

## 正文解密

仅帖子正文 `name` 加密，用 Base64 + AES-128-CBC (PKCS7)：

- Key：`IVIVIV_LUYILAFEI`
- IV：`XDXDXU_LUYILAFEI`

评论、昵称、图片、话题和热榜都是明文，不要解密。
