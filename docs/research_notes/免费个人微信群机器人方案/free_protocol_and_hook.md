# 免费个人微信群机器人方案：协议类与注入（hook）类（截至 2026-12-09）

> 调研范围：中国大陆个人微信（Windows 客户端 Weixin 4.x / 3.9.x、iPad/Pad 协议、网页版/UOS 协议），不含 WeChat 国际版、企业微信。
> 方法：GitHub 元数据和 issue 主要通过 `gh api` 直接读取（2026-12-09 读取），新闻与公告通过网页检索与抓取。微信公众号原文（mp.weixin.qq.com）抓取失败，公告内容来自转载媒体，已注明。
> 使用场景：本地「差评监控」程序通过一个专用小号，向普通个人微信群发模板消息并 @ 指定成员，每天几条到几十条，要求免费。

## 问题 1：WeChatPadPro（github.com/WeChatPadPro/WeChatPadPro）是否开源、是否免费、是否安全、最近更新情况、能否在群里 @ 成员

### 结论
WeChatPadPro **不是开源项目**。仓库没有许可证，也没有服务端源码，只发布了闭源二进制和 Docker 镜像。自建的社区版运行时要向作者的远程「授权服务」申请授权码，这个服务从 2025-10 到 2026-12-08 一直反复故障（404/502/不可用），维护者在 issue 里的答复是让用户改用收费的云端产品 gwpad.com。所以在 2026 年 12 月，它**既不能算免费，也不能算可靠可用**。另外还有多起「登录后很快被封号」的报告。

### 有出处的发现
- **许可证与源码**：GitHub API 返回 `license: null`，仓库根目录只有 `.env`、`.env.example`、`README.md`、`deploy/`（只含 `docker-compose.yml` 和 `.env`）、`static/`、`version.txt` 和几篇使用说明 md，**没有任何服务端源码** — [仓库根目录](https://github.com/WeChatPadPro/WeChatPadPro)；[deploy 目录](https://github.com/WeChatPadPro/WeChatPadPro/tree/main/deploy)
- **只发二进制包**：Releases 只提供各平台的 zip 二进制，例如 `wechatpadpro_vios18.61-861_20250822_windows-amd64.zip` — [Releases](https://github.com/WeChatPadPro/WeChatPadPro/releases)
- 有用户报错「无法读取路由文件 ./api/router/router.go: no such file or directory」，说明源码并不在用户手里（issue #185/#186，2025-11） — [issue #185](https://github.com/WeChatPadPro/WeChatPadPro/issues/185)
- **公开接口和官网接口不是同一套**：用户问「github 上开源的接口和 wx.knowhub.cloud 官网上的接口不一样，是否有两套源码？」，维护者 luolin-ai 回复「是的」（2026-01-20） — [issue #197](https://github.com/WeChatPadPro/WeChatPadPro/issues/197)
- **最近更新**：最新 Release 是 **v2.01（2025-08-22）**，基于 iOS 18.61、协议版本 861，Release 说明为「修復webhok…可以切換win 或者車載接口」。之后的提交（最近一次 2026-11-07）**全部是改 README 和群二维码** — [Release v2.01](https://github.com/WeChatPadPro/WeChatPadPro/releases)；[commits](https://github.com/WeChatPadPro/WeChatPadPro/commits/main)
- **新版本收费**：README 首行写着「🚀 v8080以更新在贊助群獲取」，徽章标注版本 868 / iOS 18.7。付费群图片的 alt 文本为「微信赞助199付費入群二維碼」，群权益里写着「搶先體驗最新868」 — [README](https://github.com/WeChatPadPro/WeChatPadPro)
- **项目已转向云端收费**：README 现在的「项目介绍」写的是 **GWPad（WeChatPadPro Cloud）**，「面向开发者、软件服务商和企业业务系统，提供基于微信 PAD 协议的第三方 API 接入能力」，API 地址为 `https://api.wechatpadpro.com/v1` — [README](https://github.com/WeChatPadPro/WeChatPadPro)
- gwpad.com 分为「云端托管」和「本地部署」两种方案，价格栏显示「正在读取价格…」，页面上没有公开金额。页面说明「免费创建账号不等于购买套餐」，试用资格要登录后才知道。云端方案「登录、在线状态与运行维护集中到云端」，页面自称与微信官方无隶属或授权关系 — [gwpad.com](https://gwpad.com/)
- **授权码机制**：「一個授權碼`key`僅限一個 WeChat 號使用」。本地社区版靠 `/admin/GenAuthKey1` 生成授权码，这个接口会去请求上游服务 `adminkeyservice.knowhub.cloud` — [README](https://github.com/WeChatPadPro/WeChatPadPro)；[issue #205](https://github.com/WeChatPadPro/WeChatPadPro/issues/205)
- **授权服务长期故障**（标题和日期都来自 GitHub）：
  - 2025-10-21 #179「授权服务是不是挂了，显示404」
  - 2025-10-23 #180、2025-10-25 #181「授权码验证服务不可用」
  - 2026-01-07 #196「授权服务返回错误状态码: 502」
  - 2026-02-12 #201「授权服务又嘎了,显示404」
  - 2026-09-17 #217：用户在容器内请求 `https://adminkeyservice.knowhub.cloud/api/v1/public/auth/validate`，得到「HTTP/1.1 404 Not Found」（IP 154.211.22.209）。**2026-11-23 维护者答复「用gwpad.com」**
  - **2026-12-08 #222**：社区版 `wechatpadpro/wechatpadpro:v18.6`（Docker Hub 上 latest 与 v18.6 是同一摘要）调用 GenAuthKey1，返回「生成授权码失败: 授权服务返回错误状态码: 502」，README 里写的 `/login/GenAuthKey2` 返回 404。维护者答复「正在修复 如需着急——qwpad.com」
  
  来源：[issue #217](https://github.com/WeChatPadPro/WeChatPadPro/issues/217)；[issue #222](https://github.com/WeChatPadPro/WeChatPadPro/issues/222)；[issue 列表](https://github.com/WeChatPadPro/WeChatPadPro/issues)
- **授权码怎么拿、要不要钱，官方一直没公开回答**：#212（2026-03-13）问「授权码价格是多少？是否有试用版？」，2026-09-29 又有人追问「授权码是否收费？」，维护者只回了「新版吗」。#219（2026-09-28）要「可核验的官方收费说明」，维护者只给了 Cloud Swagger 链接和一句「有本地也有云端部署链接在网站注册登陆」 — [issue #212](https://github.com/WeChatPadPro/WeChatPadPro/issues/212)；[issue #219](https://github.com/WeChatPadPro/WeChatPadPro/issues/219)
- **付费后的服务体验**：多条「已付费，如何加群」的 issue 无人处理，例如 #189、#191、#202、#203、#208、#210、#214，以及 #216「已经赞助几天了没人理了」（2026-07-29） — [issue 列表](https://github.com/WeChatPadPro/WeChatPadPro/issues)
- **封号报告**：
  - #167（2025-09-14）「刚跑通流程登录成功就被封号了」，另一位用户回复「登录成功试了一条消息 然后就被警告了」（2025-11-19）
  - #172（2025-10-06）「看起来被封了7天」，另一位用户「登一天不到，下线了然后微信提示【疑似使用外挂，请按要求解除风险，再使用】」
  - #200（2026-02-10）「我的账号登录上去5分钟就被封禁了」
  
  来源：[#167](https://github.com/WeChatPadPro/WeChatPadPro/issues/167)；[#172](https://github.com/WeChatPadPro/WeChatPadPro/issues/172)；[#200](https://github.com/WeChatPadPro/WeChatPadPro/issues/200)
- **网络行为异常**：#200 报告 docker-compose 部署后「防火墙显示有10000多个会话持续被创建，其中7000多个是DNS查询，另外还有几千个连接是发向微信的」 — [issue #200](https://github.com/WeChatPadPro/WeChatPadPro/issues/200)
- **跟数据外发有关的配置项**（这里只是如实列出配置项，未证实它们会上传账号数据）：
  - `.env.example` 里有 `WEB_DOMAIN`，注释为「留空则不上报状态」
  - `GH_WXID`，注释为「推广公众号微信ID（用于新用户首次登录时推广）」；README 写作「ghWxid: 引流關注的公眾號wxid」
  
  来源：[.env.example](https://github.com/WeChatPadPro/WeChatPadPro/blob/main/.env.example)；[README](https://github.com/WeChatPadPro/WeChatPadPro)
- 仓库的 `sensitive_patterns.txt` 里有 `regex:154\.211\.[0-9]{1,3}\.[0-9]{1,3}`，与 #217 中授权服务解析到的 154.211.22.209 在同一网段 — [sensitive_patterns.txt](https://github.com/WeChatPadPro/WeChatPadPro/blob/main/sensitive_patterns.txt)；[issue #217](https://github.com/WeChatPadPro/WeChatPadPro/issues/217)
- **README 自己写的风控要求**：
  - 「必須設置同城市的Socks5代理」
  - 「新用戶首次登入…24 小時內首次登入必定掉線一次」
  - 「登入後48小時內為非安全期」
  - 「3天後基本穩定,7天後更穩定」
  
  来源：[README 风控指南](https://github.com/WeChatPadPro/WeChatPadPro)
- **群相关接口的已知问题**：#183（2025-11-04）`/message/GroupMassMsgText` 报错「DecodePackHeader err: len(respData) <= 32」 — [issue #183](https://github.com/WeChatPadPro/WeChatPadPro/issues/183)
- **第三方集成**：LangBot 有 WeChatPadPro 适配器，调用 `/login/GetLoginQrCodeNew` 和 `/message/SendTextMessage`。2026-12-08 有人照 LangBot 文档部署，卡在授权码这一步 — [issue #222](https://github.com/WeChatPadPro/WeChatPadPro/issues/222)
- README 的功能清单包括：消息收发（文字、图片、名片、动图、文件）、群管理（建群、拉人、踢人、群公告），还有自动抢红包、转账红包等 — [README](https://github.com/WeChatPadPro/WeChatPadPro)

### 推断
- **免费这一点在 2026-12 不成立**。社区版二进制可以免费下载，但能不能用取决于作者的远程授权服务，而这个服务一年多来时好时坏，维护者明确在引导用户去收费的 gwpad.com。新版本（868/880）只在 199 元的付费群里发。
- **账号安全无法验证**。核心是闭源二进制，运行时要连作者的授权服务器，配置里有「上报状态」和「推广公众号」这类钩子。小号的登录凭证（Pad 协议的 token/data62 等）会落在这个闭源程序里，云端版则直接存在第三方服务器上。没找到「上传账号数据」的直接证据，但从结构上排除不了。2026-12-03 的微信公告也专门点名了「托管服务」的凭证风险（见问题 3）。
- **接入代价**：需要 MySQL + Redis + 二进制或 Docker、同城 socks5 代理、扫码登录，还要扛过 48 小时风控期，对一个桌面 exe 或安卓 app 来说太重。即使能跑起来，也很可能被封。
- **README 是繁体中文、行文像营销稿**（#220 的用户也吐槽了这一点），README 里的版本号和接口名与实际镜像不一致（#222），整体维护质量较低。

### 未解决的问题
- **没能用一手资料确认 WeChatPadPro 的 `SendTextMessage` 是否支持 @ 群成员**，也就是请求体里有没有 `AtWxIDList` 之类的字段。README 只列出了群管理命令（例如在群里「@某人 333」踢人），本次没拿到 Swagger 全文。Pad 协议本身支持群 @，但该项目当前镜像的具体字段要以本地 Swagger 为准。
- gwpad.com 的实际价格要登录后才能看到，没查到。
- 没有对二进制做逆向或抓包，所以「是否上传账号数据」只能说未知。

## 问题 2：有没有支持微信 4.x 的免费 hook 方案？网页版协议在 2026 年还能不能登录？

### 结论
- **免费、开源、能用的 hook 方案**目前基本没有。
  - WeChatFerry 已在 2026-07-10 归档，最后只适配到 3.9.12.51。
  - wxhelper 和 puppet-xp 停留在 3.9.x。
  - 3.9.x 客户端从 2025 年底起陆续出现「版本过低，无法登录」。
  - 支持 4.x 的 hook 要么只公开了闭源 DLL、4.x 版本要进 QQ 群领取（miloira/wxhook 和 pywechat），要么没有许可证、只针对单一版本，比如 aixed/WeChat-Hook 只支持 4.1.10.27。
- **网页版和 UOS 协议**（wechat4u、itchat-uos、puppet-wechat4u）的仓库已经 2 到 3 年没更新。2025 年起的 issue 大量报告「登录后立刻被登出」和封号，可以视为 **2026 年已不可用**。

### 有出处的发现
**Hook 类：**
- **WeChatFerry**（lich0821/WeChatFerry，MIT）
  - GitHub 显示「This repository was archived by the owner on Jul 10, 2026」。
  - 最后一次代码提交是 2025-05-25 的「final commit」，2026-03-21 被 revert 并更新了 README。
  - 更新日志里最后写明适配的版本是 **v39.5.0，对应微信 3.9.12.51**，功能清单含「发送文本消息（可 @）」。
  
  来源：[WeChatFerry](https://github.com/lich0821/WeChatFerry)；[commits](https://github.com/lich0821/WeChatFerry/commits)
- WeChatFerry 停更的原因没有官方说明。V2EX 楼主在 2025-06-09 发帖称「公众号被查封」、项目停止维护，回复者把原因概括为「不可抗力」。这只是社区说法 — [V2EX t/1137352](https://www.v2ex.com/t/1137352)
- 百科类二手资料说归档日期是 2025-05-27，与 GitHub 页面显示的 2026-07-10 不一致。**以 GitHub 页面为准** — [GitHub 页面](https://github.com/lich0821/WeChatFerry)
- **wechatferry/wechatferry**（Node 封装，含 `@wechatferry/puppet`，MIT）
  - 最后一次推送是 2025-07-18。
  - 2025-11-19 #67「微信4.1.4版本无法使用，回退到文档的3.9.12.17版本无法正常登录，强制要求更新」。
  - 2026-01-17 #73「3.9.12.17微信客户端显示版本过低无法登录了」。
  - 2026-09-17 #81「微信显示旧版本无法登录」（版本 3.9.12.17）。
  - 免责声明里还有「严禁进行二次开发」「24小时内删除」等条款。
  
  来源：[wechatferry/wechatferry](https://github.com/wechatferry/wechatferry)；[issues](https://github.com/wechatferry/wechatferry/issues)
- **ttttupup/wxhelper**（MIT）：README 写的支持版本只到 3.9.5.81，最后一次提交是 2025-04-23，并声明「可能会造成封号等后果」 — [wxhelper](https://github.com/ttttupup/wxhelper)
- **miloira/wxhook**（MIT，最近推送 2026-12-06）
  - 仓库描述列出的支持版本一直到「4.2.1.11版本（微信最新版本）」。
  - 但**开源的 Python 包**写死了 `self.version = "3.9.5.81"`，核心是仓库里的闭源二进制 `wxhook/tools/wxhook.dll`（约 592KB），另外还有 `faker.exe` 和 `start-wechat.exe`。
  - 同时支持 3.x 和 4.x 的新框架 **pywechat「请进QQ群：1130912095获取」**，接口清单里有「发送群at消息」，还有「bypass_version=True 自动解除微信3.x低版本登录限制」。
  - 收不收费、源码是否开放，页面上都没写。issue 列表为空。
  
  来源：[wxhook](https://github.com/miloira/wxhook)；[wxhook/tools](https://github.com/miloira/wxhook/tree/master/wxhook/tools)
- **aixed/WeChat-Hook**（**无许可证**，2266 星，最近推送 2026-12-08）
  - 目标版本「`4.1.10.27`」，Windows x64。
  - 通过 `version.dll` 代理加载，「默认监听地址：`0.0.0.0:30001`」。
  - 作者称「当前 main 分支已移除 VMP 保护、远程授权校验…」。
  - 提供 `POST /SendTextMsg {wxidorgid, msg}`，以及 XML 转发、数据库查询等接口。
  - 文档里**没看到 @ 成员的参数**。
  
  来源：[aixed/WeChat-Hook](https://github.com/aixed/WeChat-Hook)
- **wechaty/puppet-xp**（Apache-2.0，最近推送 2025-07-29）：README 写的最高支持 WeChat 3.9.10.27（npm 2.1.1），要求「install an NPM version that matches your WeChat client version」 — [puppet-xp](https://github.com/wechaty/puppet-xp)

**3.9 客户端被禁止登录的情况：**
- 第三方「低版本修复」工具 sqcddzx/WechatVersionTool 自述用于解决「微信3.9客户端版本过低，请升级微信，登录不了的问题」，支持 3.9.10.x 到 3.9.12.x 和 4.x。说明 3.9 系列会被服务端拒绝登录 — [WechatVersionTool](https://github.com/sqcddzx/WechatVersionTool)
- 腾讯没有就 3.9 停止登录发过可找到的官方公告，检索结果都是社区文章。官方的具体时间点未核实 — [知乎问题](https://www.zhihu.com/question/1968436438497462180)

**网页版和 UOS 协议：**
- **nodeWechat/wechat4u**：最后一次推送 2024-07-26，无许可证字段。README 写着「支持uos协议…请先微信实名认证后使用」。issue 停在 2024-12 — [wechat4u](https://github.com/nodeWechat/wechat4u)
- **why2lyj/ItChat-UOS**（MIT）：最后一次推送 2023-02-10。
  - #35（2025-01-10）「最新，已经无法登录了。登录成功后，立刻退出了」，回复里有「账号被封了一个月」「同遇到，且账号被封」。
  - #37（2025-09-29）「才调用了一把就给我封了…15天禁止扫码登录」，2025-12-08 有人回复「我也是」。
  
  来源：[#35](https://github.com/why2lyj/ItChat-UOS/issues/35)；[#37](https://github.com/why2lyj/ItChat-UOS/issues/37)
- **wechaty/puppet-wechat4u**：最后一次推送 2024-05-31。#91（2025-01-09）「登录的时候可以正常登录，同步信息之后自动退出」，报错 `AssertionError: '1102' == 0` — [#91](https://github.com/wechaty/puppet-wechat4u/issues/91)
- 有第三方项目记录，UOS 桌面版登录返回 1203「当前微信版本过低，暂无法登录，请前往微信官网下载最新的微信 Linux 版后重新登录」。这是二手检索摘要，原始页面没有打开核实 — [yujielab/WeChat PR #2](https://github.com/yujielab/WeChat/pull/2)

### 推断
- 要在 2026-12 用 hook 方案，基本只能**把 Windows 微信固定在某个 4.x 版本，再加载来源不明的闭源 DLL**。微信一升级就会失效，而 3.9 已经登不上去，没法靠「锁定旧版本」长期稳定运行。对一个要分发给用户的 Rust exe 来说，这意味着要一起分发注入器和 DLL。杀毒软件很可能报毒，也存在许可证和法律风险（aixed 没有许可证，wechatferry 禁止二次开发）。
- aixed/WeChat-Hook 默认监听 `0.0.0.0`，会把发送接口暴露到局域网，接入时至少要改成只监听 127.0.0.1。
- 网页版和 UOS 协议对新项目已无实际价值。

### 未解决的问题
- miloira 的 pywechat 是否收费、DLL 是否可信，无法核实（只在 QQ 群里发布）。
- aixed/WeChat-Hook 的 4.1.10.27 版本是否支持群 @（文档里没看到 at 参数），以及微信当前最新版是否还允许 4.1.10.27 登录，都没有核实。
- 腾讯强制停用 3.9.x 的官方时间表没找到。

## 问题 3：Gewechat 为什么停更？腾讯 2025 年「打击违规获取及利用微信终端用户数据」公告说了什么？之后的执法和封号情况如何？

### 结论
- Gewechat 的 README 明确写着「本项目已停止维护」，历史服务、镜像和技术支持都不再提供。README 把停更背景直接指向微信 2025-04-30 发布的《针对违规获取及利用微信终端用户数据行为的打击公告》。
- 更重要的是，**2026-12-03 微信安全中心发布了新的《针对在微信使用"外挂"行为的打击公告》**，明确把「私自构造通信协议」「自动化脚本」「模拟按键」操控微信、「自动回复」以及「托管服务代为登录」列为打击对象，处置方式为分级处置。这直接覆盖了协议类、hook 类和 UI 自动化类机器人。

### 有出处的发现
- **Gewechat 现状**：
  - 仓库标题改为「Gewechat（技术归档）」，原文：「**本项目已停止维护。** Gewechat 的历史运行服务、Docker 镜像、部署方式及技术支持均不再提供」。
  - 「停止维护背景可参阅：[针对违规获取及利用微信终端用户数据行为的打击公告](https://mp.weixin.qq.com/s/A6h4ZLTE2EPrY7kJ5fHE2g)」。
  - 仓库「**不包含完整服务端实现**」，只剩 Java 调用示例。
  - 末尾把读者引向商业服务「GeWeAPI 文档（doc.geweapi.com）」。
  - README 最近更新于 2026-08-06。GitHub API 显示仓库**没有**被设为 archived，许可证为 Apache-2.0（只覆盖客户端示例代码）。
  
  来源：[Gewechat README](https://github.com/Devo919/Gewechat)
- **Gewechat 原本也不是完全开源**：README 写明「图中的服务端组件并未在本仓库中开源」。它的服务端以 Docker 镜像形式分发，停更后不再提供 — [Gewechat README](https://github.com/Devo919/Gewechat)
- **2025-04-30 公告内容**（来源是新浪/IT之家转载，微信公众号原文抓取失败）：
  - 发布方：微信安全中心。
  - 打击对象：以「AI 管理用户微信聊天记录」等名义「绕过微信安全技术措施，违法违规获取或利用微信终端用户数据」的第三方工具。
  - 类型分两种：**注入类**（「通过代码注入或智能体提示词注入」获取聊天记录）和**转储类**（授权后监听或录屏，转储语音和聊天记录）。
  - 依据：国家法律法规以及《腾讯微信软件许可及服务协议》《微信个人账号使用规范》。
  - 对用户的提醒：「不要安装或使用任何访问本地聊天记录的第三方工具」。
  
  来源：[新浪科技 2025-04-30](https://finance.sina.com.cn/tech/digi/2025-04-30/doc-ineuyanv0207308.shtml)；[每日经济新闻](https://www.nbd.com.cn/articles/2025-04-30/3862514.html)
- 2025-05-11 微信安全中心再次提醒，重申会持续打击 — [新浪财经 2025-05-11](https://finance.sina.com.cn/roll/2025-05-11/doc-ineweivz6540239.shtml)
- **2026-12-03 新公告《针对在微信使用"外挂"行为的打击公告》**（来源是澎湃转载观察者网、腾讯新闻，没有拿到原文全文）：
  - 禁止「利用模拟按键、自动化脚本，或私自构造通信协议的外挂程序操控微信」，范围是「包括但不限于」。
  - 典型情形：「账号多开、自动回复、批量管理聊天记录、批量添加好友、虚拟定位及自动发布朋友圈」。
  - 处置：技术识别加用户举报，开展专项清理，「平台将按违规程度采取分级处置」。
  - 关于托管：「将微信个人账号交由第三方外挂或托管服务代为登录、操作，实质上是将账号登录凭证及操作控制权移交第三方」，相关服务器不在微信安全防护体系内。
  - 同时提醒开发者「不要开发或运营干扰微信正常运行、危害用户数据安全的插件或服务」。
  
  来源：[澎湃 2026-12-04](https://www.thepaper.cn/newsDetail_forward_34622341)；[腾讯新闻 2026-12-03](https://news.qq.com/rain/a/20261203A0FPDV00)；[21财经 2026-12-04](https://m.21jingji.com/article/20261204/herald/ef3ee9cddab9dfe6c859f22fee9358d8.html)
- **实际封号情况**（只有社区个案，没有官方统计）：
  - WeChatPadPro：#167、#172（「疑似使用外挂，请按要求解除风险」，封 7 天）、#200（5 分钟被封）。
  - ItChat-UOS：#35（封一个月）、#37（15 天禁止扫码登录）。
  
  来源：见问题 1、问题 2 的链接
- 2025 年中前后，Gewechat、WeChatFerry 相继停更，社区开始转向 WeChatPadPro — [V2EX](https://www.v2ex.com/t/1137352)；[linux.do 讨论标题（页面 403，未读全文）](https://linux.do/t/topic/430202)

### 推断
- 2025-04 的公告主要针对「读取本地聊天记录」的注入和转储工具。按 Gewechat README 的说法，这份公告是项目停更的背景之一。2026-12 的公告范围要宽得多，**本项目「小号自动往群里发消息」正好落在「自动化脚本 / 私自构造通信协议操控微信」的范围里**。无论走 Pad 协议、PC hook 还是 UI 自动化，公告发布后的这段时间都是风控最严的时候。
- 「分级处置」的具体措施没有公开。从社区个案看，常见的是警告、限制登录 7 到 30 天、要求「解除风险」，最坏可能永久封号。用专用小号可以把损失限制在这个号上，但小号一旦被封，监控通知链路就断了。

### 未解决的问题
- 两份公告的原文（mp.weixin.qq.com）都没抓到全文。2026-12-03 公告「分级处置」的具体档位未知。
- 公告发布后没有公开的执法数据（封了多少号、打击了哪些项目）。
- Gewechat 停更是否还有其他原因（比如法律函件），没有一手证据。

## 问题 4：wechaty 生态现在还有哪些免费 puppet 可用？

### 结论
wechaty 本体仍在维护（2026-12-09 还有推送），但**目前没有一个既免费又能稳定登录当前微信的 puppet**。
- 免费的 puppet-wechat 和 puppet-wechat4u 走网页或 UOS 协议，已经失效。
- puppet-xp 和 @wechatferry/puppet 依赖 3.9.x 客户端，这个版本已被禁止登录。
- Pad 协议的 PadLocal、Paimon 是收费服务，只有 7 天试用或「贡献者计划」长期 token，2026 年申请渠道也不稳定。

### 有出处的发现
- wechaty/wechaty（Apache-2.0）最近推送于 2026-12-09，README 列出的包有 `wechaty-puppet`、`wechaty-puppet-service`、`wechaty-puppet-mock` 等 — [wechaty](https://github.com/wechaty/wechaty)
- **官方 Token 页列出的服务商**：
  - Paimon（WeChat，Pad，Beta）
  - PadLocal（WeChat，Pad，Beta）
  - WorkPro（企业微信）
  - WXWork、Donut 已弃用
  
  免费方式有两种：「Short-term TOKEN（7 days）」，以及加入 Wechaty Contributor Program（要求有合并过的 PR）后拿长期 token。页面没有标价 — [Wechaty Tokens](https://wechaty.js.org/docs/puppet-services/tokens)
- 2026 年在 puppet-supports 仓库仍有人申请试用（#794、#796、#800、#802）。#781 的申请者称「pad-local.com is down (the domain no longer resolves in 2026)」，这是用户说法，未经官方确认 — [puppet-supports #781](https://github.com/wechaty/puppet-supports/issues/781)；[#800](https://github.com/wechaty/puppet-supports/issues/800)
- **免费 puppet 的现状**：
  - `wechaty/puppet-wechat`（网页协议）：最后推送 2022-07-14
  - `wechaty/puppet-wechat4u`：最后推送 2024-05-31，2025-01 报告登录后自动退出
  - `wechaty/puppet-padlocal`（客户端，需付费 token）：最后推送 2023-07-04
  - `wechaty/puppet-xp`：最高支持 3.9.10.27，最后推送 2025-07-29
  - `@wechatferry/puppet`：基于 WeChatFerry 3.9.12.17，2026 年被报告版本过低无法登录
  
  来源：[puppet-wechat](https://github.com/wechaty/puppet-wechat)；[puppet-wechat4u](https://github.com/wechaty/puppet-wechat4u)；[puppet-padlocal](https://github.com/wechaty/puppet-padlocal)；[puppet-xp](https://github.com/wechaty/puppet-xp)；[wechatferry #73](https://github.com/wechatferry/wechatferry/issues/73)
- puppet-xp 的 issue #245（2024-11-28）标题是「wechaty已死，需要iPad协议的微信API组件…联系我」，这是广告帖，但反映了社区的普遍看法 — [puppet-xp issues](https://github.com/wechaty/puppet-xp/issues)

### 推断
- wechaty 只是抽象层，能不能用取决于底层 puppet。2026-12 免费的路基本都走不通，收费的 Pad 服务又和 WeChatPadPro 一样是第三方托管，同样在 2026-12 公告点名的「托管服务」范围内。
- 对本项目（Rust/Kotlin）来说，引入 wechaty 还要额外带一个 Node 运行时，不划算。

### 未解决的问题
- Paimon、PadLocal 在 2026-12 的实际价格和是否还接受新用户，没查到一手资料。

## 补充：官方方向的旁证（不属于本组范围，供报告撰写者参考）

### 结论
2026 年出现了腾讯官方的「微信 ClawBot（OpenClaw 插件，iLink 协议）」，可以把个人微信接入 Agent。但从现有资料看，它**只明确支持单聊**，能不能用在群聊、能不能 @ 成员都不清楚，需要负责官方方案的同事核实。

### 有出处的发现
- 第三方源码分析称，腾讯通过 OpenClaw 开放了个人微信 Bot API，官方名称是「微信 ClawBot 插件功能」，接入域名为 `ilinkai.weixin.qq.com`。群聊方面「可能需要额外权限」，源码里有 `group_id` 字段，文中没有提到 @ 成员。分析基于 `@tencent-weixin/openclaw-weixin@1.0.2`，截至 2026-03 — [hao-ji-xing/openclaw-weixin 分析文档](https://github.com/hao-ji-xing/openclaw-weixin/blob/main/weixin-bot-api.md)
- LangBot 文档「个人微信（OpenClaw）」：要求手机微信 8.0.69 及以上，功能写的是「单聊、流式输出、白名单控制」，没有提群聊 — [LangBot 文档](https://langbot.app/docs/zh/usage/platforms/wechat/weixin)

### 推断
- 如果官方通道以后支持群聊，会比本文所有灰色方案都更稳妥。但它是「人和 Bot 对话」的模式，能不能用小号主动往普通群推送并 @ 成员，目前没有证据。

### 未解决的问题
- ClawBot 是否支持群、是否支持主动推送、是否支持 @，都没有核实。

## 综合：对本项目的接入代价与风险（对应调研目标）

### 结论
在 2026 年 12 月，「**免费 + 稳定 + 能在个人微信群里 @ 指定成员**」这三个条件，协议类和 hook 类方案**都满足不了**。
- 协议类（WeChatPadPro）实际上要付费，授权服务时好时坏，闭源，被封概率高。
- hook 类要锁定特定 4.x 版本、加载闭源或无许可证的 DLL，微信一升级就失效。
- 网页类已经失效。
- 微信在 2026-12-03 刚发布专门打击外挂的公告。

如果仍要走这条路，代价最低的是「Windows 端注入式 hook，本地 HTTP 调用」：Rust 程序直接 POST 到 127.0.0.1 就能发消息，不需要额外服务。但前提是接受封号和随时失效的风险，并且只在用户自己的机器上使用、不分发 DLL。

### 有出处的发现
- 各方案的关键事实见问题 1 到问题 4 的引用，包括：WeChatPadPro 授权服务在 2026-12-08 返回 502（[#222](https://github.com/WeChatPadPro/WeChatPadPro/issues/222)）；WeChatFerry 2026-07-10 归档（[WeChatFerry](https://github.com/lich0821/WeChatFerry)）；3.9.12.17 无法登录（[wechatferry #81](https://github.com/wechatferry/wechatferry/issues)）；2026-12-03 外挂打击公告（[澎湃](https://www.thepaper.cn/newsDetail_forward_34622341)）。
- 接入方式上，hook 方案都是在微信进程里起一个本地 HTTP 服务，例如 aixed 的 `127.0.0.1:30001/SendTextMsg`、wxhelper 的默认端口 19088（[wxhelper](https://github.com/ttttupup/wxhelper)；[aixed](https://github.com/aixed/WeChat-Hook)），在形式上和本项目「通过本地 HTTP 调用发送能力」的设计是匹配的。

### 推断
- **安卓 Kotlin app 这条线**：上面所有 hook 和 Pad 方案都不能直接在安卓手机上跑。Pad 协议需要服务器加代理，hook 需要 Windows 微信。安卓端只能调用一个由 Windows 主机提供的发送服务，或者改走其他方案（比如安卓无障碍自动化，同样在 2026-12 公告的「模拟按键、自动化脚本」范围内）。
- **风险清单**：
  1. 小号被封，通知中断。
  2. 微信版本升级后失效，需要人工维护版本。
  3. 闭源 DLL 或二进制的供应链风险：可以读取小号聊天记录和数据库，可能外发数据，杀毒软件可能报毒。
  4. 合规风险：违反《微信个人账号使用规范》。本组织做反诈宣传，使用被官方定性为「外挂」的工具本身就有声誉风险。
  5. 许可证风险：WeChatPadPro 没有许可证，aixed 没有许可证，wechatferry 禁止二次开发。
- **建议的最小验证实验**（如果一定要试）：
  - 用一个可以随时放弃的小号，在一台独立的 Windows 机器上，把 Weixin 固定在 hook 支持的版本，每天只发 5 到 10 条群消息并 @ 1 到 2 人，连续观察 14 天。
  - 只改变「是否带 @」这一个变量。
  - 判断标准：失败信号是出现「疑似使用外挂」提示、被强制登出或被要求升级；成功信号是 14 天无警告。
  - 需要记录的数据：每天发送数、风控提示出现的时间、微信版本。

### 未解决的问题
- 所有方案在 2026-12-03 公告发布后的实际封号率都没有数据，需要实测。
- 群 @ 在 4.x hook（aixed）和 WeChatPadPro 当前镜像里的具体参数没有通过一手文档核实。
