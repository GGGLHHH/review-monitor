# 安卓无障碍服务自动操作安卓版微信发群消息并 @ 成员（2026 年 12 月现状）

> 调研时间：2026-12-09。所有日期都按来源原文标注。GitHub 仓库的元数据（最近 push、release、许可证、星数）是当天用 GitHub API 实时取的。
> 一句话结论：**技术上还能勉强做，但 2026 年下半年起这条路明显变窄**。原因有三：
> 1. 微信从 8.0.52 起对普通无障碍服务隐藏控件树。
> 2. AutoJs6 已于 2026-12-02 宣布永久停止维护。
> 3. 微信安全中心 2026-12-03 发公告，点名打击"模拟按键、自动化脚本"类外挂。
>
> 作为"免费、可靠、长期跑"的生产方案，**不推荐**。如果一定要做，只能当作小号上的、可随时失效的兜底通道。

## 问题 1：开源/免费工具（AutoX.js、Auto.js 各分叉、Hamibot、自写 AccessibilityService）在 2026 年的维护状态与新版安卓微信的兼容性

### Takeaway
- **AutoJs6**：2026-12-02 宣布永久停维，最终版 6.8.1，仓库 2026-12 归档。
- **原版 Auto.js**：早已归档。
- **AutoX.js（aiselp 分叉）**：仍在维护，最新 v7.2.5（2026-11-08）。
- **Hamibot**：App 仍有 2026 年的版本（1.6.7，来自第三方下载站），但 GitHub 仓库自 2023-11 起没有 push，而且是商业平台模式。

工具本身都还能装能跑，但问题在微信：**从 8.0.52 起，微信只对"白名单"无障碍服务（主要是系统的 SelectToSpeakService "随选朗读"类名）或开着读屏的环境暴露控件树**，其余服务读到的是空树或混淆节点。这一点在 2026 年 10–11 月仍被多份一手 issue/PR 证实，所以所有基于控件选择器的现成脚本对新版微信基本失效。

### Cited Findings

**工具维护状态（GitHub API，2026-12-09 实时）**

- **AutoJs6**（SuperMonster003/AutoJs6）：MPL-2.0，约 6.7k 星。
  - README 原文："AutoJs6 于 2026/12/02 宣布永久停止维护 (#603)，最终版本名称为 6.8.1……仓库于 2026/12 归档为只读。域名 autojs6.com 在 2027/03/23 到期后不再属于本项目"。
  - 最近几个 release：6.8.1（2026-12-04/05）、6.8.0（2026-11-03）、6.7.0（2026-03-14）。
  - 来源：[AutoJs6 README](https://github.com/SuperMonster003/AutoJs6)；[停维公告 #603](https://github.com/SuperMonster003/AutoJs6/issues/603)；[v6.8.1 release](https://github.com/SuperMonster003/AutoJs6/releases/tag/v6.8.1)
- **原版 Auto.js**（hyb1996/Auto.js，现重定向到 clearw5/Auto.js）：已归档，最后 push 2023-02-11。AutoJs6 README 记载它"于 2020/03/13 停止维护，最终版本 4.1.1 Alpha2"。来源：[hyb1996/Auto.js](https://github.com/hyb1996/Auto.js)；[AutoJs6 README](https://github.com/SuperMonster003/AutoJs6)
- **AutoX.js**（aiselp/AutoX）：未归档，约 2.0k 星，最近 push 2026-12-08。
  - 最近 release：v7.2.5（2026-11-08）、v7.2.4（2026-10-03）、v7.2.3（2026-07-27）。v7.2.5 的说明只有依赖瘦身和日志增强，没有任何微信适配。
  - 原 kkevsekk1/AutoX 仓库地址现在返回 404，AutoJs6 README 的相关项目表里 AutoX 指向 aiselp/AutoX。
  - 来源：[aiselp/AutoX](https://github.com/aiselp/AutoX)；[v7.2.5 release](https://github.com/aiselp/AutoX/releases/tag/v7.2.5)
- **AutoX.js 的许可证**：README 写明继承 hyb1996 的"MPL-2.0 + **非商业性使用**"，又声明本项目采用 GPL-V2，并要求"均需按照 MPL-2.0+非商业性使用 和 GPL-V2 的相关要求使用"。GitHub 识别为 NOASSERTION，即许可证状态不清晰。来源：[aiselp/AutoX README](https://github.com/aiselp/AutoX)
- **Hamibot**（hamibot/hamibot）：GitHub 仓库最近 push 2023-11-01，许可证 NOASSERTION，没有 release。
  - 多个第三方下载站把 1.6.7 列为 2026 年的当前版本（这类站点可信度一般）。
  - 官网定价页只列了"专属版"私有部署（¥249/498/1666 每月），没有写免费版额度。
  - 第三方站称免费额度为"配对额度 1、定时额度 1、请求额度 100"，**未能在官方页面核实**。
  - 来源：[hamibot/hamibot](https://github.com/hamibot/hamibot)；[Hamibot 定价](https://hamibot.com/pricing)；[第三方下载站 appskong](https://www.appskong.com/app/240.html)

**与新版微信的兼容性**

- **AutoJs6 #463（2025-11-08 开）"微信升级到 8.0.58 后，就不能进行布局分析了"**
  - 作者 SuperMonster003 在 2025-11-10 解释："微信有一套自己的无障碍服务白名单，但仅仅是无障碍服务 ID 完整名称的后半部分。前半部分的包名没有做验证……典型的是 com.google.android.accessibility.selecttospeak.SelectToSpeakService"。
  - 作者同时表示 AutoJs6"并不支持也不会在近期打算支持微信控件识别的特殊适配"，并担心"微信未来很可能会改变白名单的验证（加上包名验证等）"。
  - 2026-03-20 有用户反馈：同时运行 Hamibot 1.6.7 后，AutoJs6 在微信 8.0.69 中的布局分析就成功了。
  - 2026-10-26/28 有用户反馈："打开系统自带的无障碍功能，如随选朗读，可以绕过 autojs6 无法获取布局的限制"，另一位用户确认"这个确实可以"。
  - 来源：[AutoJs6 #463](https://github.com/SuperMonster003/AutoJs6/issues/463)
- **AutoJs6 #432（2025-07-29）**：作者称"目前 AutoJs6 还没有办法获取新版本微信应用的布局"，并引用一篇掘金文章。有用户补充（2025-08-04）：掘金上的"骚方法""能去除微信上面那层浮层，但实际有些控件还是一样获取不到的，比如聊天界面的联系人，能看到文字，但 text/desc 就是没值"。来源：[AutoJs6 #432](https://github.com/SuperMonster003/AutoJs6/issues/432)；[掘金文章](https://juejin.cn/post/7485949593508642852)
- **AutoJs6 #520（2026-04-03）**："其他应用都可以找到布局，微信找不到，可是开了其他应用的无障碍，又能蹭到权限可以找到布局信息"。来源：[AutoJs6 #520](https://github.com/SuperMonster003/AutoJs6/issues/520)
- **AutoX 的三个相关 issue，均被机器人以"长期未活动"自动关闭，没有官方修复**：
  - #125（2025-09-10）：微信 8.0.61 + Android 15/ColorOS 15，"任何界面均无法获取到任何控件信息"。
  - #188（2026-06-24）：微信 8.0.69，"微信及其小程序里面的文字都无法获取"。
  - #72（2025-04）：无障碍取不到微信控件，但用 Shizuku 可以正常获取。
  - 来源：[AutoX #125](https://github.com/aiselp/AutoX/issues/125)；[AutoX #188](https://github.com/aiselp/AutoX/issues/188)；[AutoX #72](https://github.com/aiselp/AutoX/issues/72)
- **typing233/super-aide PR #10（2026-10-20 合并）**："微信 8.0.52 起不让无障碍读界面：手机上的 8.0.79 对任何无障碍程序（连系统自带的 uiautomator）只给一个空节点。它只对开着读屏（触摸浏览）或在服务端白名单里的服务放行；实测触摸浏览要在微信进程启动前就开着才算数"。
  - 该项目的应对：用设备端 ML Kit OCR 从截图认字，再用"无障碍输入法（API 33+）"往焦点输入框写字。
  - 实测环境：HONOR MagicOS 10，微信 8.0.79。
  - 来源：[super-aide PR #10](https://github.com/typing233/super-aide/pull/10)
- **ccch1mneyyy/dsh-Go 的两个 issue（2026-10-30、2026-11-02）**：
  - 微信页面读屏固定返回"共 0 项"，截图正常（不是 FLAG_SECURE）。同机 QQ 能读到 34 项、短信 21 项。
  - 有维护者记录："另一款应用用 Shizuku 的 input tap 能操作微信"。
  - 来源：[dsh-Go #102](https://github.com/ccch1mneyyy/dsh-Go/issues/102)；[dsh-Go #377](https://github.com/ccch1mneyyy/dsh-Go/issues/377)
- **伪装类名的做法在 2026-11 仍有项目在用**：kachofugetsu09/akashic-android-shell PR #40（2026-11-23 合并）新增入口类 com.google.android.accessibility.selecttospeak.SelectToSpeakService，"以通过微信 8.0.52+ 的系统读屏类名放行校验"。注意该 PR 的验证记录只有构建和单元测试，**没有微信真机运行结果**。来源：[akashic-android-shell PR #40](https://github.com/kachofugetsu09/akashic-android-shell/pull/40)
- **2025 年的绕过教程（同一原理）**：用同名系统类注册服务以绕过节点混淆。其中一篇称 2025 年的商业版"Auto.js Pro 高级版"采用这种做法（Auto.js Pro 是付费闭源产品）。来源：[CSDN 2025-03](https://blog.csdn.net/weixin_37496178/article/details/146541873)；[CSDN 2025-05](https://blog.csdn.net/A622828/article/details/147897330)
- **jev-chat-jarvis（2026 年爆火的聊天副驾项目，约 8.6k 星）**：
  - 一篇 2026 年的文章称：该项目在微信 8.0.78 真机跑通后，9 月 23 日发布 v1.4，更新日志标题为"微信停止支持"。原因是微信对部分账号/设备的聊天界面开启了防截屏（FLAG_SECURE），App 进入微信后只显示"微信已限制读取"。
  - 该项目 v1.7 release（2026-10-05）的"已知限制"写明："隐藏界面内容或禁止截屏的 App 不支持……在第三方聊天 App 里使用可能不符合其用户协议，账号有被限制的风险"。同一版本把"无障碍服务的注册名称改为 Jev 自己的名称"。
  - 注意：GitHub 上 v1.4 的 release 已不存在，"微信停止支持"只能以二手文章为证。
  - 来源：[lininn.cn 文章](https://lininn.cn/page/jev-chat-jarvis-wechat-block-2026)；[jev-chat-jarvis v1.7 release](https://github.com/jev-chat/jev-chat-jarvis/releases/tag/v1.7)
- **专门做"微信群发"的开源无障碍项目都很旧或很小**：
  - hi-craft/Wechat-AccessibilityService 适配的是微信 7.0.3，README 写明"此项目停止更新，每个版本的微信都会换 className"。
  - zihan880/wechat-accessibility-bot（2026-08 更新，1 星，无许可证）只是监听通知后模拟点击回复，README 没有任何微信版本或 @ 的说明。
  - 来源：[hi-craft/Wechat-AccessibilityService](https://github.com/hi-craft/Wechat-AccessibilityService)；[zihan880/wechat-accessibility-bot](https://github.com/zihan880/wechat-accessibility-bot)

### Inferences
- 2026 年 12 月还能免费拿来用的 JS 自动化宿主只剩 **AutoX.js（aiselp）** 一个仍在维护。AutoJs6 的 6.8.1 可以继续用，但以后不会再跟进新版安卓或微信。AutoX 的许可证带"非商业性使用"字样，GitHub 识别为 NOASSERTION，要用前需要自行评估（反诈宣传属非商业用途，大概率没问题，但条款本身表述不清）。
- 微信的屏蔽是分层的：
  1. **控件树对非白名单服务为空或混淆**：2025 年起普遍出现，2026-10 在 8.0.79 上仍然成立。
  2. **白名单只校验类名后缀**：截至 2026-10/11 仍有用户和项目报告可行，但随时可能被加上包名校验。
  3. **部分账号/设备的聊天页开启防截屏**（2026-09 起见报），这会让 OCR 兜底也失效。

  三层叠加后，任何方案都要按"随时失效"来设计。
- 现成脚本市场里的"微信群发"脚本几乎都是按控件 ID/文本写的，在 8.0.52+ 上不能指望开箱即用。

### Gaps
- 没有找到微信官方说明白名单的具体规则（服务端下发还是客户端写死、是否已加包名校验）。2026-11 之后是否仍有效只有零星用户反馈，**必须在目标机、目标微信版本上实测**。
- Hamibot 免费版在 2026 年的确切额度，以及它为什么能让微信暴露控件树（是否同样伪装了类名），都没有找到一手说明。
- AutoJs6 6.8.1 release 里提到的"伴生无障碍插件（如 3-Adapt A11y）"，查不到公开仓库，无法确认是不是作者在 #463 里设想的那种"伪装无障碍插件"。
- WeChat 国际版的行为没有找到任何来源。现有资料全部来自中国大陆版微信（8.0.5x–8.0.79）。

## 问题 2：能否可靠地打开指定群、输入 @ 并选中指定成员、发送文本；熄屏/锁屏下能否执行；需要的权限和厂商限制

### Takeaway
- **发一段纯文本到指定群**：用"系统分享 Intent → 选择聊天 → 发送"或坐标/OCR 方案，2026 年有人实测成功。
- **真正的 @ 指定成员**：要在输入框键入"@"，再从微信弹出的成员选择页里点中具体的人。这一步依赖读到选择页的控件（或 OCR 精确定位），**没有找到任何 2026 年针对新版微信的一手成功案例**。可靠性只能靠自己实测。
- **熄屏/锁屏**：没有一手资料证明无障碍服务能在安全锁屏下操作微信。实际只能用"不设锁屏密码 + 先唤醒屏幕"的专用机方式。
- **侧载 APK**：Android 13+ 的"受限设置"要求手动允许后才能开启无障碍。

### Cited Findings
- **dsh-Go #102（2026-10-30）**：微信元素树为空时，"代发微信消息时可行（已验证成功）：intent(share, app=微信) → 选『仅一次』→ 在『选择一个聊天』里点联系人 → 点『发送』"。但"选聊天框也是无元素的，仍要坐标点击"，而且截图和点击不是原子操作，"在聊天列表里这意味着可能点错人"。来源：[dsh-Go #102](https://github.com/ccch1mneyyy/dsh-Go/issues/102)
- **无节点时输入文字的办法**：同一 issue 下的评论（2026-11-05）指出，Android 13+ 可以用 FLAG_INPUT_METHOD_EDITOR + AccessibilityInputConnection.commitText，"在完全不暴露无障碍节点的情况下向焦点输入框提交文字"。super-aide 在微信 8.0.79 上实际采用了这种"无障碍输入法（API 33+）"的做法。来源：[dsh-Go #102](https://github.com/ccch1mneyyy/dsh-Go/issues/102)；[super-aide PR #10](https://github.com/typing233/super-aide/pull/10)
- **微信控件的 clickable 属性不可信**："微信控件的 clickable 属性不真实，小窗状态下 clickable(false) 但实测可以点击，所以在做点击操作时可以先尝试点击再向上查找可点祖先层"（2026-10-26）。来源：[AutoJs6 #463](https://github.com/SuperMonster003/AutoJs6/issues/463)
- **控件 ID 随版本变化**：AutoJs6 作者（2025-08-23）称"微信不同版本的控件 ID 属性 (id/fullId/idHex) 会发生变化，导致自动化脚本难以通过 ID 属性唯一确定控件"，并建议"如确实需要，可尝试使用 Shizuku/Root 等高权限发送按键事件的方式替代无障碍自动化操作"。来源：[AutoJs6 #433](https://github.com/SuperMonster003/AutoJs6/issues/433)
- **即使绕过了浮层，部分控件仍拿不到文字**：2025-08 有用户反馈"聊天界面的联系人，能看到文字，但 text/desc 就是没值"。如果群成员选择页也是这样，就只能靠 OCR 去匹配成员昵称。来源：[AutoJs6 #432](https://github.com/SuperMonster003/AutoJs6/issues/432)
- **"读屏"放行方式的副作用**：靠开启触摸浏览让微信放行时，"触摸浏览要在微信进程启动前就开着才算数，一直开着又会改掉全手机的触摸方式"。靠开启"随选朗读"放行时，代价是"调节音量时会多一个无障碍音量"。来源：[super-aide PR #10](https://github.com/typing233/super-aide/pull/10)；[AutoJs6 #463](https://github.com/SuperMonster003/AutoJs6/issues/463)
- **Android 官方 AccessibilityService API**：提供 dispatchGesture（向触屏派发手势）、takeScreenshot / takeScreenshotOfWindow（截屏）、getInputMethod（"may be used to input text"）、performGlobalAction（BACK/HOME/NOTIFICATIONS/LOCK_SCREEN 等全局动作）。官方参考页没有专门说明锁屏状态下的行为。来源：[Android AccessibilityService 参考](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService)
- **受限设置**：Android 13 起，对应用商店以外安装的应用，默认阻止开启无障碍和通知监听权限，需要在"应用信息 → 右上角菜单 → 允许受限设置"后才能开启。Android 15 的 Enhanced Confirmation Mode 进一步改为按出厂预置白名单判断（该报道是 2024 年对预览版的描述，各厂商落地情况不一）。AutoJs6 6.8.1 的更新说明称"无障碍受限设置可通过 Shizuku 或 Root 自动解除"。来源：[CleanBrowsing 指南](https://cleanbrowsing.org/support/mobile/disable-restricted-settings-android)；[Android Authority（2024）](https://www.androidauthority.com/android-15-enhanced-confirmation-mode-3436697/)；[AutoJs6 v6.8.1](https://github.com/SuperMonster003/AutoJs6/releases/tag/v6.8.1)
- **无障碍服务长时间运行会掉**：AutoJs6 有多个未关闭的 issue 反映此问题，例如"无障碍服务经常故障"#426、"无障碍服务运行一段时间出现故障"#229。6.8.1 修复了"伴生无障碍插件……被系统强行停止后其无障碍服务被关闭"的问题，修复方式是借助 Root、"修改安全设置"或 Shizuku 权限重新开启。来源：[AutoJs6 #426](https://github.com/SuperMonster003/AutoJs6/issues/426)；[AutoJs6 #229](https://github.com/SuperMonster003/AutoJs6/issues/229)；[AutoJs6 v6.8.1](https://github.com/SuperMonster003/AutoJs6/releases/tag/v6.8.1)
- **锁屏相关的旧资料**：只找到多年前的博客。一篇提到"禁用锁屏键只是隐藏了锁屏界面，并不是真正解锁"。另有资料称 KeyguardManager 只能查询状态、不能直接解锁，disableKeyguard 已不被 Google 推荐。这些都是早年 CSDN 博客，参考价值有限。来源：[CSDN（旧）](https://blog.csdn.net/cjh94520/article/details/50328927)；[腾讯云开发者社区](https://cloud.tencent.com/developer/article/1591887)

### Inferences
- **@ 的可行流程（推测，需实测）**：
  1. 打开目标群：用分享 Intent，或从会话列表 / 搜索进入。
  2. 用 AccessibilityInputConnection 或 ACTION_SET_TEXT 在输入框写入"@"。
  3. 等微信弹出"选择提醒的人"页面。
  4. 在搜索框输入成员昵称，点选第一项（或用 OCR 定位）。
  5. 回到输入框补写正文，点"发送"。

  第 3–5 步全部依赖能读到节点（白名单服务或开着随选朗读），否则只能 OCR + 坐标点击。按 dsh-Go 的描述，坐标点击存在"点错人 / 发错群"的风险。
- **只在文本里写"@张三"不一定算 @**：根据对微信的一般了解，单纯分享一段含"@张三"的文本很可能不会触发真正的 @ 提醒，因为微信的 @ 要通过成员选择器插入。这一点**没有找到一手来源，需要实测确认**。
- **熄屏/锁屏结论（推测）**：无障碍服务无法替用户通过安全锁屏（PIN/密码/指纹）。可行做法是：专用闲置机不设锁屏密码或用"滑动解锁"，发送前用 WakeLock 唤醒，执行时保持亮屏，发完再用 GLOBAL_ACTION_LOCK_SCREEN 锁屏。这一点没有一手实测来源。
- **厂商后台限制**：国产 ROM（MIUI/HyperOS、ColorOS、MagicOS、OriginOS）普遍会杀后台、自动关闭无障碍。需要手动设置自启动、关闭电池优化、锁定最近任务。2026 年的 issue 里"无障碍服务运行一段时间出现故障"仍未解决，说明 7×24 小时稳定性不能保证。

### Gaps
- 没有找到 2026 年针对微信 8.0.7x 的"@ 指定群成员"一手成功或失败报告，也没找到相关开源实现。
- 没有找到"成员选择页"在白名单服务下能否读到昵称文本的实测。
- 不清楚各厂商 2026 年系统对亮屏唤醒、自动锁屏的具体限制。
- 无障碍服务在锁屏状态下能否收到事件、能否操作，Android 官方没有明确说明，也没有找到权威实测。

## 问题 3：与"差评监控"安卓 app 结合的方式（同一 app 内实现无障碍服务 vs 另装脚本工具 + intent/HTTP 触发）

### Takeaway
- **方案 A：在现有 Kotlin app 里自写 AccessibilityService。** 链路最短，可以直接读配置（群名、@ 名单、模板）。但要自己处理三件事：
  - 微信白名单：要么伪装成 SelectToSpeakService 类名，要么让用户另开随选朗读。
  - OCR 兜底。
  - Android 13+ 受限设置。

  伪装类名有平台合规风险，2026 年已有项目被指为"P1"问题。
- **方案 B：另装 AutoX.js 跑脚本，由 app 通过 Intent/广播/HTTP 触发。** 省去写无障碍代码，但同样绕不开微信屏蔽。而且 AutoJs6 已停维，只剩 AutoX 一个可选，引入的是一个许可证不清、对微信无专门适配的第三方依赖。
- **Windows 版 exe**：只能通过局域网 HTTP 把发送请求转给这台手机。

### Cited Findings
- **同 app 内伪装类名的写法**：akashic-android-shell 把真实服务改成 open class，新增入口类 com.google.android.accessibility.selecttospeak.SelectToSpeakService 并注册到 Manifest，再用 proguard -keep 防止被混淆（2026-11-23）。来源：[akashic-android-shell PR #40](https://github.com/kachofugetsu09/akashic-android-shell/pull/40)
- **伪装类名的合规质疑**：sssssjw11/touxian issue #5（2026-10-10，标为 P1）指出，在 com.google.android.accessibility.selecttospeak 包名下注册 SelectToSpeakService 并设置 isAccessibilityTool=true，"会造成服务身份、真实用途和用户看到的系统无障碍服务名称不一致，也可能触及平台对无障碍 API、欺骗性界面和绕过安全控制的审核边界"，建议改用与产品一致的名称。来源：[touxian #5](https://github.com/sssssjw11/touxian/issues/5)
- **AutoJs6 作者拒绝内置伪装**：他不希望"将一个软件服务修改为与其功能并不相符的名称"，并设想过做成独立插件 APK（如"autojs6-plugin-disguised-accessibility"），"通过 IPC/Binder 给 AutoJs6 提供节点树"（2025-12-28），但不确定是否落地。来源：[AutoJs6 #463](https://github.com/SuperMonster003/AutoJs6/issues/463)
- **AutoX.js 的特性**：README 列出"可作为 Tasker 插件使用""支持使用 Root 权限……运行 shell 命令"、v7 支持 Shizuku、内置 Node.js 引擎（Javet）可跑 npm 包，可以把 JS 打包成独立 APK。来源：[aiselp/AutoX README](https://github.com/aiselp/AutoX)
- **AutoJs6 的"服务端模式"和打包能力**：6.8.1 修复了"Android 17 及以上开启服务端模式时开关立即自行关闭，局域网发现启动失败"等问题。打包应用现在可以"不声明无障碍服务或通知监听服务"。来源：[AutoJs6 v6.8.1](https://github.com/SuperMonster003/AutoJs6/releases/tag/v6.8.1)
- **"手机 app + 本地 HTTP"的架构先例**：zihan880/wechat-accessibility-bot 采用"Android 无障碍 APP ⇄ Termux 内 FastAPI 服务（HTTP + Bearer Token）"的结构，用模拟点击发送消息。该项目只有 1 星、没有许可证，只能作架构参考。来源：[zihan880/wechat-accessibility-bot](https://github.com/zihan880/wechat-accessibility-bot)
- **Shizuku 是另一条路**：有用户反馈"使用 shizuku 可以正常获取"微信控件（2025-04），也有维护者记录到 Shizuku 的 input tap 能操作微信（2026-11）。来源：[AutoX #72](https://github.com/aiselp/AutoX/issues/72)；[dsh-Go #377](https://github.com/ccch1mneyyy/dsh-Go/issues/377)

### Inferences
- **对本项目更合理的形态（推测）**：
  - 在现有安卓 Kotlin app 里加一个"发送器"模块，包含一个 AccessibilityService 和一个前台 Service。前台 Service 监听局域网 HTTP 端口（带 token），让 Windows exe 也能调用。
  - 发送流程：唤醒 → 分享 Intent 或进入指定群 → 输入 "@" → 选人 → 写入正文 → 发送 → 截图/读节点确认 → 返回结果。
  - 群名、@ 名单、模板都存在 app 配置里，由 app 界面和 exe 界面同步。

  这样避免引入停维或许可证不清的第三方运行时，也方便把每一步失败都回报给上游。
- **引入 AutoX.js 的额外代价**：要多装一个 App、多开一个无障碍服务，跨 App 触发还会受各 ROM 的后台限制。而且它并不解决微信屏蔽这个核心难题，收益有限。
- **是否伪装类名是关键决策**：
  - 伪装：能读到节点，@ 选人更可靠，但服务名会显示成"随选朗读"类，存在合规和道德风险，也可能随微信加包名校验而失效。
  - 不伪装：需要用户在手机上同时开启系统"随选朗读"（据 2026-10 用户反馈可行），或者完全走 OCR。
- **"免费"的边界**：开源工具和自写代码都不要钱，真正的成本是开发和持续适配的工时，以及小号被封的风险。

### Gaps
- 没有核实 AutoX.js / AutoJs6 是否提供"外部 Intent / 广播 / HTTP 触发指定脚本"的官方接口及其参数（README 只提到 Tasker 插件）。
- 不清楚在同一台机器上同时开两个无障碍服务（本 app + 系统随选朗读）时，各厂商 ROM 的稳定性如何。

## 问题 4：封号/风控报告，以及微信对无障碍自动化的检测情况

### Takeaway
- **官方明确禁止**：微信安全中心 2026-12-03 发布公告，明确禁止"利用模拟按键、自动化脚本……操控微信，实现各类非正常自动化功能"，并称将"依托技术识别机制，并结合用户举报"进行分级处置。
- **已有封号实例**：社区有 2026-06 用 AutoJs6 操作微信被封小号的报告。
- **客户端层面的检测**：微信至少在做"无障碍服务白名单 + 节点混淆 + 部分界面防截屏"。

是否会通过无障碍服务名、操作节奏等主动识别并封号，没有官方细节。用专用小号、低频（每天几条到几十条）能降低风险，但**不能视为安全**。

### Cited Findings
- **微信安全中心公告（2026-12-03，北京日报客户端等转载）**：
  - 禁止范围："模拟按键、自动化脚本，或私自构造通信协议的外挂程序操控微信，实现各类非正常自动化功能"。
  - 典型情形："账号多开、自动回复、批量管理聊天记录、批量添加好友、虚拟定位及自动发布朋友圈"。
  - 处置："平台将按违规程度采取分级处置"。
  - 来源：[腾讯新闻转载](https://news.qq.com/rain/a/20261203A0DDE400)；[搜狐转载](https://m.sohu.com/a/1109956825_163278)
- **AutoJs6 #433"操作微信有过被封号的情况吗？"**：用户 zhang-fafa 在 2026-06-15 回复"会封，刚刚被封了。还好用的小号"。这是孤立的用户反馈，没有细节（频率、行为、处罚时长）。来源：[AutoJs6 #433](https://github.com/SuperMonster003/AutoJs6/issues/433)
- **AutoJs6 作者的观点（2025-08-23）**："目前有一些反馈，表示微信对无障碍服务名称进行验证，以规避 Auto.js 系列应用对于微信控件的自动化操作……AutoJs6 可能不适于微信这类自动化操作敏感的应用"。来源：[AutoJs6 #433](https://github.com/SuperMonster003/AutoJs6/issues/433)
- **jev-chat-jarvis v1.7（2026-10-05）的"已知限制"**："在第三方聊天 App 里使用可能不符合其用户协议，账号有被限制的风险"。另有二手文章称，微信对部分账号和设备的聊天界面开启了防截屏，项目在 2026-09-23 停止支持微信。来源：[jev-chat-jarvis v1.7](https://github.com/jev-chat/jev-chat-jarvis/releases/tag/v1.7)；[lininn.cn](https://lininn.cn/page/jev-chat-jarvis-wechat-block-2026)
- **社区对风险的判断（仅搜索摘要，未打开原帖，可信度有限）**：LINUX DO 帖子称"微信机器人圈子最近严打，封号很严重"。搜索摘要显示有人认为 GUI 自动化"有封号风险，但相对最安全"，安卓 Hook 方案触发风控时"往往会波及一大片账号"。来源：[LINUX DO](https://linux.do/t/topic/1785134)
- **伪装系统类名属于"绕过安全控制"**，已被其他项目列为合规问题。来源：[touxian #5](https://github.com/sssssjw11/touxian/issues/5)

### Inferences
- **风险档位**：本场景（一个小号、在自己的群里、每天几条到几十条、内容是业务告警）在行为特征上远比"批量加人 / 自动回复 / 群发营销"温和。但在新公告下，它仍属于"自动化脚本操控微信"，**没有任何免封保证**。由于公告点名了"自动回复"，可以预期 2026-12 之后客户端检测会更紧。
- **能做的风险控制**：
  - 使用专用小号，不绑重要支付。
  - 控制频率，随机化点击间隔，避免夜间爆发式发送。
  - 合并告警，例如几分钟内的多条差评合成一条。
  - 失败时降级为通知人工转发，而不是反复重试。
  - 设计时预留"换通道"的开关，例如改用企业微信群机器人 webhook 或其他官方通道。这部分属于其他调研方向，这里只作提示。
- **检测手段（推测）**：微信能在客户端枚举当前启用的无障碍服务（白名单机制本身就证明了它在检查服务名）。因此"启用了非白名单服务"或"启用了伪装类名但包名不对"的状态，理论上都可能上报为风控信号。这是推测，没有一手证据。

### Gaps
- 没有找到微信官方关于"无障碍服务自动化"的专门检测或处罚说明。《微信个人账号使用规范》原文未能直接打开核对，只核对了新闻转载的公告文字。
- 没有找到 2026 年"低频、单群、告警类"无障碍发送的长期运行样本（例如持续数月没被封的报告），无法量化封号概率。
- 有搜索摘要提到"腾讯 2026 年通过 ClawBot 插件开放官方个人号 Bot API（iLink），目前仅支持 iOS 微信、不能主动推送"，来源是[知乎文章](https://zhuanlan.zhihu.com/p/2019677743126704371)。本人未核实，且超出本笔记范围，留给负责官方通道的调研。
