# Windows 电脑版微信（4.x）UI 自动化发群消息（含 @ 成员）的开源方案调研（截至 2026-12-09）

> 调研方式：GitHub API（仓库元数据、README、issues、releases）、PyPI JSON API、官方文档站（docs.wxauto.org）、媒体转载的微信安全中心公告。仓库数据为 2026-12-09 实时抓取。
> 场景限定：中国大陆个人微信（Weixin）Windows 客户端 4.x；不是企业微信，也不是 WeChat 国际版（国际版界面语言、风控策略可能不同，以下项目基本只在简体中文 Weixin 上实测）。

## 问题 1：仍在维护、支持微信 4.x 的开源项目有哪些？许可证、收费、最近更新、能否在群里 @ 指定成员

### Takeaway
2026-12 仍在活跃维护、且明确支持群聊 @ 指定成员的免费开源方案主要有三个：**wechatauto-replica**（Apache-2.0，Python，适配到 4.2.1.11）、**WeChatAuto.SDK 社区版**（MIT，.NET，有 HTTP 服务与 Rust 客户端，但部分能力在付费 VIP）、**pywechat/pyweixin**（LGPL，Python，官方 README 写支持 4.1.6+，对 4.2 适配未公开发布）。老牌 cluic/wxauto 的开源 4.x 版（wxauto4）已于 2025-10 停更，只剩付费的 wxautox4；WXAUTO-HTTP-API 只支持 3.9，已不适用。

### Cited Findings

**A. fanyuantaier/wechatauto-replica（推荐重点评估）**
- 仓库：https://github.com/fanyuantaier/wechatauto-replica ；许可证 Apache-2.0；786 star / 329 fork；最后 push 2026-12-01 — [GitHub API](https://github.com/fanyuantaier/wechatauto-replica)
- PyPI 包名 `wechatauto-replica`，最新 1.3.0.3（2026-12-01 上传）；之前 1.3.0.2（11-24）、1.3.0.1（11-22）；Release v1.3.0（2026-11-21）标题为"微信 4.2.0.53 适配"，v1.2.9（2026-10-31）为"4.2.0 兼容" — [PyPI](https://pypi.org/project/wechatauto-replica/)；[Releases](https://github.com/fanyuantaier/wechatauto-replica/releases)
- README 自述：Windows 10/11 · Python 3.9+ · 微信 **4.1.12+**，已验证 4.1.15.13 / 4.2.0.13 / 4.2.0.53 / 4.2.1.11 — [README](https://github.com/fanyuantaier/wechatauto-replica)
- 技术路线：读消息靠**本地 SQLCipher 4 数据库解密**；发送用 **UIA + OCR 混合**（UIA 优先，失败回退"屏幕坐标 + Windows.Media.Ocr"）；README 写"Send text / file / image / reply / @member ✅ verified" — [README](https://github.com/fanyuantaier/wechatauto-replica)
- 群 @ 用法：`chat.SendMsg("大家看这个", at=["张三", "李四"])`，也支持 `at=["全体成员"]` — [GUIDE.md §10.2](https://github.com/fanyuantaier/wechatauto-replica/blob/main/GUIDE.md)
- @ 曾有 bug：issue #57（2026-11-12）报告"微信 4.1.5 以上 SendMsg(at) 显示错误"，报告者需逐字符 `SendKeys("@"+成员名)` 才能弹出候选层；PR #62（2026-11-15）修复"64 位 Windows 键盘 INPUT 联合体不完整，导致群 @ 无法键入起始符号"，#57 已关闭 — [issue #57](https://github.com/fanyuantaier/wechatauto-replica/issues/57)；[PR #62](https://github.com/fanyuantaier/wechatauto-replica/pull/62)
- 提供 CLI：`wechatauto send "hello" --to 文件传输助手 --verify`（--verify 用数据库读回确认已发出） — [README](https://github.com/fanyuantaier/wechatauto-replica)
- **维护风险**：README 顶部说明作者今年升高一，"开学后几乎没有时间继续更新（如果有时间，争取周日更新）"；中文 README 末尾注明"本库完全由AI（opencode+deepseek-v4-flash）生成" — [README](https://github.com/fanyuantaier/wechatauto-replica)；[README.zh-CN](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- **技术合规风险**：UIA 控件树靠"热激活"——"Writes the Qt accessibility gate inside Weixin.dll"（写微信进程内存中的一个字节），且会从进程内存提取数据库密钥；issue #35 中另一位开发者（SiverKing）指出这属于"破解类技术"而非纯模拟操作，作者回复承认"风险确实比纯UIA和OCR高，但远远低于hook类" — [README](https://github.com/fanyuantaier/wechatauto-replica)；[issue #35](https://github.com/fanyuantaier/wechatauto-replica/issues/35)
- README 警告："This repository may disappear at any time (DMCA, throttling, or the author deleting it)" — [README](https://github.com/fanyuantaier/wechatauto-replica)

**B. scottfly189/WeChatAuto.SDK（社区版 MIT + 付费 VIP）**
- 仓库：https://github.com/scottfly189/WeChatAuto.SDK ；许可证 MIT；346 star；最后 push 2026-12-04；最新 Release 2.0.7（2026-04-13）— [GitHub API](https://github.com/scottfly189/WeChatAuto.SDK)
- .NET 包 `WeChatAuto4x.SDK`（NuGet）；Python 封装 `wechat-auto4x-sdk` 1.0.0（PyPI，2026-07-15）— [README](https://github.com/scottfly189/WeChatAuto.SDK)；[PyPI](https://pypi.org/project/wechat-auto4x-sdk/)
- 社区版接口 `SendMessage(string who, string message, OneOf<string,string[],List<string>> atUser = default, ...)`，标注"适用范围: 社区+VIP"；能力矩阵（2026-11-22 版）中"发送文字消息（支持 @、引用）"社区版 ✓ — [llms-full.txt](https://raw.githubusercontent.com/scottfly189/WeChatAuto.SDK/master/docs/llms-full.txt)；[ability.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/ability.md)
- 社区版 58 项能力，VIP 85 项（27 项 VIP 专属）；按 wxid 精准发送、数据库读取、SSE 新消息推送等为 VIP 专属；VIP 为私有仓库，价格未公开，需联系作者 — [ability.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/ability.md)
- 社区版 `SendMessage` 返回 `Task`（不是 `Task<bool>`），文档明确"不要用返回值判断是否发到目标会话"——即社区版无发送确认 — [llms-full.txt](https://raw.githubusercontent.com/scottfly189/WeChatAuto.SDK/master/docs/llms-full.txt)
- 版本支持：此前搜索摘要称最低 4.1.9.30；官方 llms-full.txt 则写"本文不给出微信客户端具体版本号对照表"，未承诺 4.2 — [llms-full.txt](https://raw.githubusercontent.com/scottfly189/WeChatAuto.SDK/master/docs/llms-full.txt)
- "强开 UI Tree"：`IsForceOpenUITree = true`（默认 true），原理是"定位 `weixin.dll` 中的门控字节并写入"——与 replica 同类的内存写入 — [docs/why.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/why.md)
- "一键试用包" community_allin.rar 是**限时可用的 VIP 体验包**，不是社区版构建 — [README](https://github.com/scottfly189/WeChatAuto.SDK)

**C. Hello-Mr-Crab/pywechat（pyweixin 模块支持 4.x）**
- 仓库：https://github.com/Hello-Mr-Crab/pywechat ；2170 star / 562 fork；最后 push 2026-11-26；GitHub 许可证识别为 NOASSERTION，PyPI 包 `pywechat127` 声明 LGPLv3，最新 1.9.8（2026-06-10）— [GitHub API](https://github.com/Hello-Mr-Crab/pywechat)；[PyPI](https://pypi.org/project/pywechat127/)
- README：基于 pywinauto 的纯 UIAutomation，"不涉及逆向Hook操作"；适用微信 3.9.12.x、**4.1.6+**；4.x 用 `pyweixin` 模块 — [README](https://github.com/Hello-Mr-Crab/pywechat)
- 群 @：`send_messages_to_friend(friend, messages, at_members=[...], at_all=False, ...)`，注释"at_members: 群聊内所有需要@的群成员昵称列表(注意必须是群昵称)" — [src/pyweixin/WeChatAuto.py 第 3396–3429 行](https://github.com/Hello-Mr-Crab/pywechat/blob/main/src/pyweixin/WeChatAuto.py)
- 4.2 支持：issue #305（2026-11-18）"用 4.2 一直报错"，用户降级到 4.1 才能跑；作者回复"新版本的ui可见性策略与旧版本可能不同，如果旧版本可以使用那建议使用旧版本，如果需要新版本……可以csdn私信我"——4.2 适配未在仓库公开发布 — [issue #305](https://github.com/Hello-Mr-Crab/pywechat/issues/305)
- UI 树前提：README "使用UI树可见的账号进行rpa"；issue #256 用户经验为降级 4.1.8/4.1.9.30 并把注册表 `HKCU\Software\Microsoft\Narrator\NoRoam\RunningState` 设为 1（或开讲述人），但也有人反馈无效 — [README](https://github.com/Hello-Mr-Crab/pywechat)；[issue #256](https://github.com/Hello-Mr-Crab/pywechat/issues/256)

**D. claw-codes/wx4py**
- 仓库：https://github.com/claw-codes/wx4py ；AGPL-3.0；821 star；最后 push **2026-04-11**；PyPI `wx4py` 0.2.1（2026-04-11）— [GitHub API](https://github.com/claw-codes/wx4py)；[PyPI](https://pypi.org/project/wx4py/)
- 支持按群名发消息 `send_to("工作群", "收到", target_type='group')`、批量群发；README 未见"发送时 @ 指定成员"的接口（只有"被 @ 时 AI 回复"的监听功能）— [README](https://github.com/claw-codes/wx4py)
- issue #28（2026-12-01）"最新版本的微信好像一直读不到窗口控件"（微信 4.2），评论称 4.2.0 下微信会自动最小化且无法从托盘恢复；issue #19（2026-05-17）"在新的4.1.9版本，无法使用了吗" — [issue #28](https://github.com/claw-codes/wx4py/issues/28)；[issues 列表](https://github.com/claw-codes/wx4py/issues)

**E. cluic/wxauto 系列（开源版已停更，4.x 只剩付费版）**
- cluic/wxauto README 标题"wxauto (2021-2025)"，只支持微信 3.9.X，Apache-2.0，最后 push 2026-04-13 — [README](https://github.com/cluic/wxauto)
- cluic/wxauto4 README 全文只有"# 停止更新"；最后 push 2025-10-27；无许可证文件 — [cluic/wxauto4](https://github.com/cluic/wxauto4)
- issue #16（2025-11-18）评论："邮箱问过作者了，现在wxauto3.9以及wxauto4开源版本已经停止开发了。只有付费版本" — [issue #16](https://github.com/cluic/wxauto4/issues/16)
- PyPI：`wxauto4` 41.1.7（2026-09-01）；付费版 `wxautox4` 41.2.3（2026-11-02），仍在更新 — [PyPI wxauto4](https://pypi.org/project/wxauto4/)；[PyPI wxautox4](https://pypi.org/project/wxautox4/)
- 官方文档：免费版"最新支持到客户端 4.1.8.107版本"；Plus 版需激活码，"订阅期为1年，订阅期内更新免费，订阅过期后不提供更新服务"；价格页面未公开展示（动态加载，抓取为空）— [docs.wxauto.org 安装页](https://docs.wxauto.org/docs/install.html)；[Plus 页](https://docs.wxauto.org/plus.html)；[购买页](https://wxauto.org/purchase)
- `SendMsg(msg, who, clear, at, exact)` 有 `at` 参数（"@对象，不指定则不@任何人"），`AtAll` 为 Plus 专属 — [Chat 类文档](https://docs.wxauto.org/docs/class/Chat.html)
- fastknifes/wxauto4-plus 自称"wxautox4 免授权封装 — 改一行 import，省几百块授权费"，属于绕过授权，不建议使用 — [仓库](https://github.com/fastknifes/wxauto4-plus)

**F. jingyi0605/WXAUTO-HTTP-API（不适用于 4.x）**
- 最后 push 2025-07-09；README 写"集成 wxauto v39.1.8 和 wxautox v39.1.36"，"建议使用微信3.9版本"；issue #27（2025-08-03）"能否支持最新版微信"未解决；zj591227045/WXAUTO-HTTP-API 重定向到此仓库 — [README](https://github.com/jingyi0605/WXAUTO-HTTP-API)；[issues](https://github.com/jingyi0605/WXAUTO-HTTP-API/issues)

### Inferences
- "免费 + 4.x + 群 @ + 2026-12 有人维护"同时满足的只有 replica 和 WeChatAuto.SDK 社区版；pyweixin 免费版目前停在 4.1.x，4.2 要私下联系作者。
- 用户提到的"cluic/wxauto 及其 Plus 版"：免费开源路线在 4.x 上已经结束（最高 4.1.8.107）；继续走 wxauto 只能付费订阅 wxautox4，不符合"免费"诉求。
- replica 和 WeChatAuto.SDK 都通过写 Weixin.dll 内存字节来强开 UI 树，已经不是"纯模拟键鼠"。纯 UIA（pyweixin）在新版本上反而更依赖"账号恰好被放开 UI 树"这种运气。
- replica 由一名高中生借助 AI 生成并维护，迭代很快（11 月发了 4 个版本），但"巴士因子"（bus factor，即项目依赖的关键人数）为 1，并且明确预告会断更。

### Gaps
- wxautox4 的具体价格没有拿到（购买页动态加载）；"省几百块"只是第三方说法。
- WeChatAuto.SDK 社区版在微信 4.2.x 上是否可用，官方没有给出版本矩阵，issues 里也没看到 4.2 的明确报告。
- 没有找到任何项目的 @ 功能在"群昵称与微信昵称不同 / 同名成员"情况下的系统化测试结果。

## 问题 2：运行条件——是否必须解锁桌面、是否抢前台焦点、能否最小化/后台/远程桌面断开/虚拟机运行；如何不打扰使用电脑的人

### Takeaway
所有 4.x 的 UI 自动化发送方案都要求**交互式桌面已解锁、微信窗口可见（不能最小化）、发送时会抢前台焦点和剪贴板，甚至会把微信置顶或最小化遮挡窗口**。锁屏和 RDP 断开（会话切到登录桌面）时发不出去。"不打扰人"的唯一可行办法是**给它一台专用机器或虚拟机（或一个独占的 Windows 会话）**，不能和正在办公的人共用同一个桌面。

### Cited Findings
- replica 已知限制第 3 条："发送为 GUI 操作：锁屏/会话断开时窗口不响应，发送接口返回明确失败" — [README.zh-CN 已知限制](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- replica v1.2.5 changelog："置顶现在真的会生效——`ensure_visible()` 默认 `keep_topmost=True`，批量发送期间微信会压在桌面上所有窗口之上"；`_minimize_blockers()` 会最小化遮挡微信的窗口；`SPI_SETFOREGROUNDLOCKTIMEOUT` 是**全机设置**，会被临时改成 0 再恢复 — [README.zh-CN changelog v1.2.5](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- replica：文字用"剪贴板 + Ctrl+V"输入，"Ctrl+V 有可能整个落空（微信不在前台、焦点没落到输入框上）"，所以加了回车前回读校验 — [README.zh-CN](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- replica GUIDE 提到开发者自检时"曾经有一次自检把滚轮打进了压在微信上面的 IDE"——说明误操作用户窗口的风险真实存在 — [GUIDE.md](https://github.com/fanyuantaier/wechatauto-replica/blob/main/GUIDE.md)
- replica OCR 路径要求"系统语言包含中文（Windows.Media.Ocr）" — [README.zh-CN](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- wxauto4 issue #2（2025-09-15）：窗口最小化时鼠标会在桌面某处右键再报错；维护方回复"不能最小化，这是ui模拟操作的，需要微信ui界面显示着才可以进行操作" — [cluic/wxauto4#2](https://github.com/cluic/wxauto4/issues/2)
- WeChatAuto.SDK README 自己的对比表把 UI 自动化类的打扰写为"抢鼠标键盘、抢焦点"；FAQ："部分API需要将微信拖动到任务栏右边" — [docs/why.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/why.md)；[docs/faq.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/faq.md)
- WeChatAuto.SDK FAQ：在服务器上用 RDP 时，RDP 窗口最小化会导致自动化异常，需要在**发起 RDP 的客户端电脑**上运行 `EnableRdpMinimize.bat`（写 `RemoteDesktop_SuppressWhenMinimized=2`）；RDP 需要勾选剪贴板重定向 — [docs/faq.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/faq.md)；[EnableRdpMinimize.bat](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/Tools/EnableRdpMinimize.bat)
- WeChatAuto.SDK issue #13（2026-10-04）：新版微信"在微信文字输入框按鼠标的时间超过一定时间，就会变成语音输入文字"，SDK 每发一次都弹麦克风提示，已修复；issue #12：发送时自动切换输入法且切不回来 — [issue #13](https://github.com/scottfly189/WeChatAuto.SDK/issues/13)；[issues 列表](https://github.com/scottfly189/WeChatAuto.SDK/issues)
- pywechat issue #300（2026-09-07）：UI 轮询"会真实操作窗口/鼠标，用户在用电脑或打游戏时会被打扰"；建议的方案是监测走数据库，发送才动 UI — [issue #300](https://github.com/Hello-Mr-Crab/pywechat/issues/300)
- 通用 Windows 行为（博客，非微信专属）：断开 RDP 会让会话切到登录桌面，鼠标、键盘、剪贴板失效；常见规避做法是 `tscon <id> /dest:console` 把会话转回控制台 — [CSDN：UI自动化关闭远程桌面后键鼠失效](https://blog.csdn.net/xiaouncle/article/details/103035537)；[cuanmu.com：RDP 断开不锁屏](https://cuanmu.com/blog/windows-rdp-disconnect-without-lock/)

### Inferences
- 对"差评监控"场景：如果监控程序就装在店员日常办公的电脑上，每来一条差评，微信就会被拉到最前、置顶、抢走焦点和剪贴板，还可能最小化店员正在用的窗口，体验很差，并有把文字误发到别的窗口的风险。
- 比较可行的部署方式：
  1. 用一台闲置的旧 PC 或迷你主机专门跑小号微信，设为永不锁屏、不休眠；
  2. 或者用 Hyper-V / VMware 里的 Windows 虚拟机。虚拟机窗口要保持连接，或者用 `tscon` 转到控制台，同时关掉锁屏；
  3. 发送前保存剪贴板、发送后恢复，降低对同机用户的干扰（replica 已经部分做了）。
- 虚拟机运行：没有找到专门针对微信 4.x 在虚拟机里被风控的一手报告；理论上 UIA/OCR 在虚拟机里能跑，但虚拟机环境本身会不会提高风控评分，属于未知数。

### Gaps
- 没找到任何项目给出"完全后台（不抢焦点）发送"的可行实现。4.2.0 的输入框已经不接受硬件 Ctrl+V（replica changelog），PostMessage 一类方法在 Qt 自绘界面上的可行性没有一手资料。
- 没有找到"微信在虚拟机或 RDP 环境中是否会被额外风控"的一手数据。

## 问题 3：微信更新后多久失效一次？社区里的封号、风控报告（时间、原因）

### Takeaway
2025–2026 年微信 4.x 小版本更新非常频繁（4.1.5 → 4.1.8 → 4.1.9 → 4.1.11 → 4.1.13 → 4.1.15 → 4.2.0 → 4.2.1），每一档都有项目报告 UI 树消失或发送失效，**平均 1–2 个月需要适配一次**。风控方面：多数报告是"被强制下线 / 需扫码重登"，少数严重到"禁止登录电脑 / 被封 7 天 / 人脸认证"。**2026-12-03 微信安全中心发布打击"外挂"公告，点名禁止"模拟按键、自动化脚本"和"自动回复"**，这条路线的政策风险在本月明显上升。

### Cited Findings
**版本失效记录**
- 4.1.5.16 起 UI 树"瘦身"，只剩 1–2 个基础控件，旧脚本失效（2025 年下半年博客）— [CSDN 博客](https://blog.csdn.net/WWW7530471/article/details/155271233)
- WeChatAuto.SDK issue #3（2026-07-15）：作者称 4.1.9.xx / 4.1.10.xx / 4.1.11.xx "是否公开UI Tree，完全是由腾迅内部算法来判断"；建议先装 4.1.9.30 用一两周再升级，并"养号"（手机开无障碍、切英文微信等）— [issue #3](https://github.com/scottfly189/WeChatAuto.SDK/issues/3)
- replica issue #33（2026-10-09）：3 个账号中只有 1 个能读到 UIA，"结果只与账号有关"；作者解释为冷启动未"热激活"— [issue #33](https://github.com/fanyuantaier/wechatauto-replica/issues/33)
- replica changelog：微信"每次重启、升级、重新登录都会把它（Weixin.dll 门控字节）清 0"；4.2.0 输入框不再接受真键盘 Ctrl+V，预览窗 `Click()` 变成"不抛异常的假成功"；v1.3.0.3（2026-12-02）为"微信 4.2.1.11 cfg 主密钥"重要修复 — [README.zh-CN](https://github.com/fanyuantaier/wechatauto-replica/blob/main/README.zh-CN.md)
- 4.2.0.13 上 pywinauto 遍历主窗口只剩 2 个 Pane（2026-11）— [HappyOwl-Wen/wechat-notifier#1](https://github.com/HappyOwl-Wen/wechat-notifier/issues/1)
- pyweixin 在 4.2 报错（issue #305，2026-11-18）；wx4py 在 4.2 读不到控件（issue #28，2026-12-01）；wx4py 在 4.1.9 失效（issue #19，2026-05-17）— [pywechat#305](https://github.com/Hello-Mr-Crab/pywechat/issues/305)；[wx4py#28](https://github.com/claw-codes/wx4py/issues/28)；[wx4py#19](https://github.com/claw-codes/wx4py/issues/19)
- wxauto4 停在 4.1.8.107 — [docs.wxauto.org](https://docs.wxauto.org/docs/install.html)

**风控 / 封号报告（均为用户自述，样本少，无法核实）**
- pywechat #268（2026-06-05）：4.1 只调用 `send_messages_to_friend`，每天固定群发 + 随机私聊，"每隔几天会出现强制下线"；回复"微信的风控，没什么好办法" — [issue #268](https://github.com/Hello-Mr-Crab/pywechat/issues/268)
- pywechat #271（2026-06-09）：每 30 s 用 `check_new_message` 读一次，登录后不到 30 分钟被强制下线，需扫码重登 — [issue #271](https://github.com/Hello-Mr-Crab/pywechat/issues/271)
- pywechat #296（2026-08-23）：4.1.13.12 + OpenClaw 的 pyweixin-rpa skill，"一下子微信被退出登录，并且账号被禁止登录电脑"；评论称两个不常用账号中一个被禁止登电脑，另一个"隔几天会被踢下线一次，大部分都是在深夜凌晨"，常用号没事 — [issue #296](https://github.com/Hello-Mr-Crab/pywechat/issues/296)
- pywechat #300 评论（2026-11-12）：连续几天监听本地数据库文件读写，"触发风控，账号被踢下线，且需要通过人脸认证才能继续使用" — [issue #300](https://github.com/Hello-Mr-Crab/pywechat/issues/300)
- replica #35（2026-10-14）：只读数据库（每 3 s 一次）就被"禁止pc端登录"，申诉恢复；改为 30 s 后 12 小时无事；作者称自己"顶多就是被识别为账号有风险退出登录"；另一开发者断言用数据库解密"那就100%封的，只是时间可能几天，也可能一年后" — [issue #35](https://github.com/fanyuantaier/wechatauto-replica/issues/35)
- replica #36（2026-10-21）：作者答"封号应该不至于，但风控肯定是有的，只能说增加延迟能降低风控频率，但避免不了" — [issue #36](https://github.com/fanyuantaier/wechatauto-replica/issues/36)
- wx4py #18（2026-05-13）："被封7天了"（微信 4.1.8.29），无细节，作者称自己没问题 — [issue #18](https://github.com/claw-codes/wx4py/issues/18)
- replica README："a risk-control forced re-login has occurred during development" — [README](https://github.com/fanyuantaier/wechatauto-replica)

**官方政策与法律动向**
- **2026-12-03 微信安全中心公告**：依据《微信个人账号使用规范》，"禁止范围包括但不限于：利用模拟按键、自动化脚本，或私自构造通信协议的外挂程序操控微信，实现各类非正常自动化功能"；"典型情形包括账号多开、自动回复、批量管理聊天记录、批量添加好友、虚拟定位及自动发布朋友圈"；"平台将依托技术识别机制，并结合用户举报，对相关账号及行为持续开展专项清理……按违规程度采取分级处置" — [澎湃新闻转载](https://www.thepaper.cn/newsDetail_forward_34622341)；[腾讯新闻](https://news.qq.com/rain/a/20261203A0FPDV00)（原文 mp.weixin.qq.com 链接 https://mp.weixin.qq.com/s/lobLsZpWalptbwL8XCQ1Dw 抓取失败，内容以媒体转载为准）
- 2026-01-08 腾讯向 GitHub 提交 DMCA，针对规避微信本地数据库加密、导出聊天记录的工具；因 fork 网络超过 100 个，GitHub 一次处理了 **4,195 个仓库** — [github/dmca 2026-01-08-tencent.md](https://github.com/github/dmca/blob/master/2026/01/2026-01-08-tencent.md)；2026-09-11 又有一批 WeChat 相关 DMCA 通知 — [github/dmca PR #21583](https://github.com/github/dmca/pull/21583)
- wxauto4 issue #16 评论推测 wxauto 开源停更可能与律师函有关（未证实）— [cluic/wxauto4#16](https://github.com/cluic/wxauto4/issues/16)

### Inferences
- 本项目的"每天几条到几十条、只发不读"属于最低风险的用法：不轮询 UI、不批量加好友，只在事件触发时发消息。但 2026-12-03 公告把"自动化脚本操控微信"整体列为外挂，**理论上覆盖了本用法**；被识别后的分级处置可能包括限制登录电脑甚至封号，必须准备好"小号被封"的预案（例如降级为桌面通知或邮件）。
- 依赖"读数据库 / 写 Weixin.dll 内存"的方案（replica、WeChatAuto.SDK 强开 UI 树），在风控和 DMCA 两方面风险都高于纯 UIA；如果只需要发送，应尽量关掉读库功能（replica 的 `--verify` 会读库确认）。
- 版本漂移是最大的运维成本：需要**锁定微信版本**（关闭自动更新，保留安装包）。但微信会强制要求升级最低版本，锁版本只能拖延，不能根治。

### Gaps
- 没有任何官方或大样本数据说明"纯 UI 自动化、低频发送"的封号概率；上述都是个人报告。
- 2026-12-03 公告发布后的执行力度（是否已有一波清理、UI 自动化用户是否受波及）目前只有几天，尚无社区报告。
- 微信强制最低版本的节奏（多久后旧版不能登录）没有找到一手资料。

## 问题 4：从 Rust 程序调用的方式（Python 子进程、本地 HTTP 封装等）

### Takeaway
没有原生 Rust 库。现实的接法有三种：
1. Rust 起一个**常驻 Python sidecar**（replica 或 pyweixin），自己包一层 localhost HTTP 或 stdin JSON 接口；
2. 用 replica 自带的 **CLI 子进程**（`wechatauto send ... --verify`）；
3. 用 **WeChatAuto.SDK 的 HTTP 服务（Server.exe，Swagger）+ 仓库内的 Rust HTTP 客户端**。但 llms-full.txt 说 Server.exe 来自"体验包或 VIP 构建"，社区版能否免费长期使用需要实测。

WXAUTO-HTTP-API 只支持 3.9，不可用。

### Cited Findings
- replica CLI：`wechatauto send "hello" --to 文件传输助手 --verify`（"drives the real client"），子命令支持中英文；CLI 是在原有 Python API 之上的"plain callers"。README 的 CLI 示例未展示 `--at` 参数，群 @ 需要走 Python API `SendMsg(..., at=[...])` — [README](https://github.com/fanyuantaier/wechatauto-replica)；[GUIDE.md](https://github.com/fanyuantaier/wechatauto-replica/blob/main/GUIDE.md)
- replica 依赖：`pip install winsdk pypinyin`（OCR 发送路径）；issue #63（2026-11-20）"winsdk不可用，高版本Python3.13以上版本无法安装"，仍未关闭 — [README](https://github.com/fanyuantaier/wechatauto-replica)；[issue #63](https://github.com/fanyuantaier/wechatauto-replica/issues/63)
- replica issue #48（2026-11-01，open）："`WeChat()` 导致程序永久阻塞" — [issues 列表](https://github.com/fanyuantaier/wechatauto-replica/issues)
- WeChatAuto.SDK 支持"内嵌（DLL/NuGet）"和"HTTP WebAPI"两种方式；仓库 `HttpSupport/Client/` 下有 .net、c++、go、java、node、python、**rust** 客户端；HTTP 服务默认 `http://localhost:5000/swagger` — [README 项目结构](https://github.com/scottfly189/WeChatAuto.SDK)
- llms-full.txt："HTTP 服务: 与微信同一台电脑启动 Server.exe（体验包或 VIP 构建）"；community_allin.rar 是"限时可用的 VIP 体验包" — [llms-full.txt](https://raw.githubusercontent.com/scottfly189/WeChatAuto.SDK/master/docs/llms-full.txt)
- WeChatAuto.SDK 社区版要求 .NET 6+（示例用 .NET 10），Python 封装要求 Python 3.13+ — [README](https://github.com/scottfly189/WeChatAuto.SDK)
- pyweixin 用户反馈"直接在pycharm运行代码是可以的，打包成exe运行就提示找不到窗口了"（issue #265，2026-06-01）— [pywechat issues](https://github.com/Hello-Mr-Crab/pywechat/issues)
- WXAUTO-HTTP-API：Flask 风格 HTTP，默认 `0.0.0.0:5000`，但只集成 wxauto v39（3.9），最后 push 2025-07-09 — [README](https://github.com/jingyi0605/WXAUTO-HTTP-API)

### Inferences
- 推荐的接入形态：在 Rust 主程序旁边带一个 Python 3.12 嵌入式运行时，跑一个常驻的 `wx_sender` 小服务，只开 `127.0.0.1` 的 HTTP 接口：`POST /send {group, text, at:[...]}`，返回 `{ok, verified}`。Rust 端负责模板渲染、配置、重试和串行队列（同一时间只允许一个 UI 操作）。常驻进程比每次起 CLI 好：可以缓存布局校准和窗口句柄，也省掉 Python 冷启动的时间。
- 打包体积：Python 运行时 + uiautomation + pywin32 + winsdk 加起来，估计几十到上百 MB，而且对 Python 版本敏感（winsdk 不支持 3.13+）。.NET 路线需要额外附带 .NET 运行时，或者做自包含发布。
- "群、@ 的人、模板可配置"在 Rust/Slint 侧实现就行；需要注意 pyweixin 的 @ 要求用**群昵称**，replica 和 WeChatAuto.SDK 的 `atUser` 同样是按界面显示名匹配。配置界面应提示用户填"在该群里显示的名字"，并提供"测试发送到文件传输助手"的按钮。

### Gaps
- 没有实测 WeChatAuto.SDK 社区版源码能否自行编译出不限时的 Server.exe（README 的项目结构显示仓库里有 Server 源码，但官方文档说 Server.exe 来自体验包或 VIP 构建，两者表述不一致）。
- replica CLI 是否支持 `--at` 参数，README 未写明，需要看源码或 `wechatauto send --help`。

## 总体判断：2026 年 12 月这条路线是否可用、是否免费、代价与风险

### Takeaway
**技术上可用、可以免费**：replica（Apache-2.0）或 WeChatAuto.SDK 社区版（MIT）都能向个人微信群发文字并 @ 指定成员，并且在 2026-11/12 跟进到了微信 4.2.x。但它是一条**脆弱、需要持续维护、合规风险正在上升**的路线：需要专用的解锁桌面，微信每 1–2 个月更新一次就可能失效，主力项目依赖单个维护者，强开 UI 树要写微信进程内存，而且 2026-12-03 官方公告已经明确把"模拟按键、自动化脚本"列为打击对象。

### Cited Findings
- 免费且支持 @：replica（Apache-2.0）、WeChatAuto.SDK 社区版（MIT）— [replica README](https://github.com/fanyuantaier/wechatauto-replica)；[WeChatAuto.SDK ability.md](https://github.com/scottfly189/WeChatAuto.SDK/blob/master/docs/ability.md)
- 收费：wxautox4（年订阅）、WeChatAuto.SDK VIP（私有仓库）— [docs.wxauto.org/plus](https://docs.wxauto.org/plus.html)；[WeChatAuto.SDK README](https://github.com/scottfly189/WeChatAuto.SDK)
- 官方禁止："利用模拟按键、自动化脚本……操控微信，实现各类非正常自动化功能"（2026-12-03）— [澎湃新闻](https://www.thepaper.cn/newsDetail_forward_34622341)
- replica 自述："using this library you acknowledge that automating WeChat violates its user agreement; your account may be rate-limited, restricted, or banned" — [README License & Disclaimer](https://github.com/fanyuantaier/wechatauto-replica)

### Inferences
- 如果一定要走这条路，最小可行方案是：专用 Windows 机器或虚拟机 + 锁定微信版本 + replica（或 WeChatAuto.SDK 社区版）+ 常驻 Python/.NET sidecar 只暴露 localhost 接口 + 只发送不读库 + 发送前后保存/恢复剪贴板 + 失败时降级到其他通知渠道。
- 建议先做一个最小实验验证：只改变一个变量（微信版本固定为当前最新的 4.2.x），在专用虚拟机里用 replica 每天向测试群发 10 条带 @ 的消息，连续 2 周。成功信号是发送成功率 ≥95%，且没有被强制下线；失败信号是出现"登录环境异常"、禁止登录电脑，或者发送静默失败。需要记录的数据：每次发送的耗时和结果、强制下线的时间点、微信自动升级事件。
- 这份笔记不评估企业微信群机器人 Webhook 等替代路线。它们只能发到企业微信群，不能发到个人微信群；如果用户能接受换成企业微信群（个人微信用户也能被拉进企业微信的外部群，但外部群能否用 Webhook 需要另行核实），稳定性和合规性会好得多。这个对比应由负责其他路线的笔记补充。

### Gaps
- 腾讯对"低频、单号、只发通知"的 UI 自动化是否真的会执行处罚，目前没有公开数据。
- 4.2 之后（例如 4.3）是否会进一步封堵 Weixin.dll 门控字节或 Qt 无障碍接口，属于未知。
