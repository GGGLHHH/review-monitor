# 能把消息免费送进微信（群或个人）的官方 / 半官方渠道（截至 2026-12-09）

> 调研范围：腾讯 iLink / 微信 ClawBot、企业微信（群机器人 webhook、客户群群发、智能机器人）、公众号测试号 / 服务号模板消息、PushPlus、Server酱。
> 场景：中国大陆个人微信；目标是向一个**普通个人微信群**发消息并 @ 指定成员，费用尽量为零，每天几条到几十条。
> 说明：腾讯系域名（developer.work.weixin.qq.com、developers.weixin.qq.com、open.work.weixin.qq.com）在本次调研环境里无法直连，企业微信文档是通过 Wayback Machine 2026 年快照读到的原文；部分企业微信社区的官方回复只能通过搜索摘要间接看到，下文会注明。

## 问题一：腾讯 iLink / 微信 ClawBot（ilinkai.weixin.qq.com）能否发群消息、主动推送、@ 成员？对账号和版本有什么要求？是否免费？

### Takeaway
截至 2026-12，iLink/ClawBot **只支持单聊（direct），不支持群聊，也没有 @ 能力**。官方插件把会话类型写死为 "direct"，“支持群聊”的 issue 从 2026-04 起一直挂着，官方没有答复。主动推送受“用户 24 小时内发过消息”和“最多 10 条”这两条限制，2026-11 起还有大量“发送返回 ret=0 却没送达”的报告。它是腾讯官方提供的通道，目前没看到收费，但完全满足不了“发进个人微信群 + @ 成员”的需求。

### Cited Findings
- **官方插件身份与版本**：npm 包 `@tencent-weixin/openclaw-weixin`，作者 "Tencent"，package.json 的 license 写的是 MIT；latest = 2.4.10（2026-10-11 发布），beta = 3.0.0-beta-1（2026-11-20 发布）；源码仓库 Tencent/openclaw-weixin 最后一次 push 在 2026-11-20，1082 star，227 个未关闭 issue；GitHub API 识别出的仓库许可证是 "NOASSERTION"（与 package.json 的 MIT 不一致，可能是 LICENSE 文件格式不标准）— [npm registry](https://registry.npmjs.org/@tencent-weixin/openclaw-weixin)；[GitHub 仓库](https://github.com/Tencent/openclaw-weixin)
- **只支持单聊（源码一手证据）**：3.0.0-beta-1 的 `src/channel.ts` 声明 `chatTypes: ["direct"]`，`inferTargetChatType` 只认 `xxx@im.wechat` 这种单聊目标；`src/messaging/inbound.ts` 把 `ChatType` 固定为 `"direct"` — [Tencent/openclaw-weixin 源码](https://github.com/Tencent/openclaw-weixin)（npm 3.0.0-beta-1 tarball 内容）
- **`group_id` 只是类型里的一个字段，不代表能用**：官方协议文档原文：“`group_id` 等字段只表示类型定义包含该字段，不保证插件支持对应功能。” — [docs/protocol_zh_CN.md](https://github.com/Tencent/openclaw-weixin/blob/main/docs/protocol_zh_CN.md)
- **社区第三方文档有一份写着“群聊原生支持（group_id 字段）”**，但同一份文档又写了“群聊可能需要额外权限”和 `ChatType: "direct"`，前后矛盾（资料截至 2026-03）— [hao-ji-xing/openclaw-weixin weixin-bot-api.md](https://github.com/hao-ji-xing/openclaw-weixin/blob/main/weixin-bot-api.md)；与官方协议文档的说法相矛盾 — [protocol_zh_CN.md](https://github.com/Tencent/openclaw-weixin/blob/main/docs/protocol_zh_CN.md)
- **“支持群聊”的诉求一直没被处理**：issue #42《能否支持微信群聊》（2026-04-09）、#236（2026-07-24）、#327《希望支持群聊功能》（2026-09-27）都还开着，里面没有维护者的回复 — [#42](https://github.com/Tencent/openclaw-weixin/issues/42)、[#236](https://github.com/Tencent/openclaw-weixin/issues/236)、[#327](https://github.com/Tencent/openclaw-weixin/issues/327)
- #42 下有用户在 2026-08-20 总结：“微信 ClawBot 只能由账号所有者私聊使用，不能加入普通微信群，也不能接收群内消息”；“企业微信智能机器人只能用于企业内部单聊和内部群，不能加入包含普通微信用户的外部群” — [#42 评论](https://github.com/Tencent/openclaw-weixin/issues/42)
- **@ 能力**：issue #363（2026-10-28）请官方确认“群消息 @ 列表”，原话是“getupdates 无结构化 at 信息，只能文本匹配昵称”，至今没有官方答复。#327 里有一位自建客户端的用户说“群聊我们也在用”，但他的客户端收不到结构化的 @ 列表。这条说法**没有其他来源能证实**，和官方插件只支持 direct 的事实也对不上 — [#363](https://github.com/Tencent/openclaw-weixin/issues/363)、[#327](https://github.com/Tencent/openclaw-weixin/issues/327)
- **CowAgent（原 chatgpt-on-wechat，48k star，MIT，2026-12-09 仍有提交）的 weixin 通道**同样写死单聊：`channel/weixin/weixin_message.py` 第 38 行 `self.is_group = False  # Weixin plugin only supports direct chat` — [zhayujie/CowAgent](https://github.com/zhayujie/CowAgent/blob/master/channel/weixin/weixin_message.py)
- **主动推送依赖 context_token**：发送时要带上用户最近一条入站消息里的 `context_token`；协议文档写道：“发送函数在缺少令牌时记录警告并继续发送，这不能证明服务端一定接受该请求” — [protocol_zh_CN.md](https://github.com/Tencent/openclaw-weixin/blob/main/docs/protocol_zh_CN.md)
- **24 小时 / 10 条限制**：issue #202（2026-06-15）写道：“用户 24 小时无主动交互，context_token 直接失效……有效会话内机器人主动消息仅 10 条上限”。维护者 PumpkinYing 在 2026-06-18 回复：“已经催促产品同事重新评估了”。截至 2026-12-01，这个 issue 仍开着，没有后续进展 — [#202](https://github.com/Tencent/openclaw-weixin/issues/202)
- PushPlus 的 ClawBot 渠道文档（2026-11-12 更新）写的限制是：“绑定后需要主动发起一次对话，才能下发消息”“每下发10次消息后，需要主动发起一次对话”“每隔24小时，也需要有一次主动对话” — [PushPlus ClawBot 渠道](https://www.pushplus.plus/doc/channel/clawbot.html)
- 实测时间窗口比 24 小时更短：#309（2026-09-14）报告用户约 15 小时没有入站消息后，发送就返回 `ret=-2 errmsg=prepare failed`；用户发一条消息后能恢复；bot 自己的出站消息不会续期 token；2026-11-06 有人用 2.4.10 复现了同样的问题。#389（2026-11-14）报告某次被拒收后，“收到用户新消息后立即恢复” — [#309](https://github.com/Tencent/openclaw-weixin/issues/309)、[#389](https://github.com/Tencent/openclaw-weixin/issues/389)
- **2026-11 起的严重问题：假成功、静默丢消息**：#385（2026-11-12）报告 11-12 之后新建的 Bot 调用 `sendmessage` 只返回 `{"ret":0}`，不带 `message_id`，手机收不到；11-05 建的老 Bot 正常。2026-11-19 有人补了一组对照数据，分界点在 19:06 到 19:09 之间，带实名 ticket、换 IP 都没用。同类 issue 还有 #387、#399、#411、#415（2026-12-05），都没关闭 — [#385](https://github.com/Tencent/openclaw-weixin/issues/385)、[#415](https://github.com/Tencent/openclaw-weixin/issues/415)
- **账号与绑定要求**：3.0.0-beta 引入了实名授权（`bot_spam_ticket`，接口在 weixin110.qq.com）和手机 PIN 校验（`verifyPin`）。README 写道：绑定“本人的微信 ClawBot”时直接出二维码，“连到他人的 Bot 时仍先完成实名授权” — [README.zh_CN.md / CHANGELOG（npm 3.0.0-beta-1）](https://github.com/Tencent/openclaw-weixin)
- **客户端版本**：2026-03-22 发布时的报道写道：“将微信更新到 v8.0.70 或更高版本，低版本不支持 ClawBot 插件”，并建议“至少每 24 小时主动向 ClawBot 发送 1 条消息进行保活” — [蓝点网 2026-03-22](https://www.landian.news/archives/112284.html)
- **运行环境**：官方插件要求 Node.js ≥ 22.13.0、OpenClaw ≥ 2026.3.22（peer 依赖 ≥ 2026.5.12）。如果不跑 OpenClaw，社区也有直接调 HTTP API 的 SDK，例如 zhumin2/wechat-clawbot（Python，零依赖，MIT，2026-11-01 有更新）、climashscape/wechat-clawbot-skill（CLI，推送到自己的微信，MIT，2026-10-21 有更新）、nightsailer/wechat-clawbot（MIT，2026-03-31）、jeffkit/ilink-hub（Rust 多路复用，2026-11-05） — [npm README](https://github.com/Tencent/openclaw-weixin)；[zhumin2/wechat-clawbot](https://github.com/zhumin2/wechat-clawbot)；[climashscape/wechat-clawbot-skill](https://github.com/climashscape/wechat-clawbot-skill)；[nightsailer/wechat-clawbot](https://github.com/nightsailer/wechat-clawbot)；[jeffkit/ilink-hub](https://github.com/jeffkit/ilink-hub)
- **速率**：#142（2026-05-11）报告多次遇到 "rate limited"。官方从未公开过速率上限 — [#142](https://github.com/Tencent/openclaw-weixin/issues/142)；[hao-ji-xing weixin-bot-api.md](https://github.com/hao-ji-xing/openclaw-weixin/blob/main/weixin-bot-api.md)
- **服务条款风险**：社区文档转述的条款称，腾讯可以“随时”限速、拦截或终止服务 — [hao-ji-xing weixin-bot-api.md](https://github.com/hao-ji-xing/openclaw-weixin/blob/main/weixin-bot-api.md)

### Inferences
- ClawBot 的模型是：**一个独立的 Bot 身份，与绑定它的微信号之间单聊**。它不是让你的“小号”以个人身份往群里发言，所以“小号进群 + @ 人”这个设想用 iLink **从结构上就做不到**。
- 就算改成“单聊推给每个接收人”，每个人也都得各自绑定或连接一个 Bot，还得每 24 小时（实测可能更短）主动给 Bot 发一条消息，且每 10 条额度用完就要再发一次。差评告警恰恰是“没人说话时也要推”的场景，这些限制在这里几乎是致命的。
- 2026-11 的“ret=0 无 message_id 静默丢失”问题至今没解决。若要接入，至少要把“响应里没有 message_id”判为失败，并准备一条降级通道。
- 费用方面：官方没有任何收费说明，社区也没有人提到收费。可以认为“目前免费”，但没有书面承诺。

### Gaps
- 微信官方没有面向开发者公开的 ClawBot 产品条款或能力说明页（weixin.qq.com 系页面本次无法直连），10 条和 24 小时的精确规则只能依据 issue 和第三方文档。
- #327 里有人说“自建客户端直连 iLink 能收群消息”，这件事无法核实：不清楚是否需要白名单，也不清楚能否主动向群发消息。
- 安卓和 PC 端是否全面开放，本次没有找到一手资料。

## 问题二：企业微信——群机器人 webhook 能否用于外部群？客户群里有个人微信用户时，有没有官方方式发消息并 @？互通现状如何？个人或小团队能否免费注册？

### Takeaway
企业微信的“消息推送（原‘群机器人’）”webhook 免费、零门槛，支持用 userid 或手机号 @ 成员，但**只能加进企业内部群**。外部群（有个人微信用户的群）按企业微信官方社区的答复不支持添加群机器人、智能机器人和自建应用。唯一的官方 API 路径是“客户群群发”，但它**必须由群主或成员在手机上确认后才会发出**，有频次上限，也没有 @ 参数，没法做无人值守的告警。

### Cited Findings
- **webhook 文档现状**：文档标题已改为“消息推送（原‘群机器人’）”，“最后更新：2025/08/07”（Wayback 快照时间 2026-12-08）。支持 text、markdown、markdown_v2、image、news、file、voice、template_card 八种消息 — [消息推送配置说明（Wayback 2026-12-08 快照）](http://web.archive.org/web/20261208083647/https://developer.work.weixin.qq.com/document/path/91770)
- **@ 方式**：文本消息的 `mentioned_list` 是“userid的列表，提醒群中的指定成员(@某个成员)，@all表示提醒所有人”，`mentioned_mobile_list` 是“手机号列表，提醒手机号对应的群成员”；text 和 markdown 支持在内容里写 `<@userid>` 来 @ 人（markdown_v2 不支持）；text 内容最长 2048 字节 — [同上](http://web.archive.org/web/20261208083647/https://developer.work.weixin.qq.com/document/path/91770)
- **频率**：原文是“每个消息推送发送的消息不能超过20条/分钟” — [同上](http://web.archive.org/web/20261208083647/https://developer.work.weixin.qq.com/document/path/91770)
- **外部群不能加群机器人**：根据搜索结果摘要，企业微信运营人员在官方社区回复过“外部群是不支持添加群机器人的”“外部群不支持添加智能机器人以及自建应用”，并建议“通过创建群发接口添加企业群发消息的任务并通知成员发送给相关客户/客户群”（本次无法直连这条社区原帖，以下是原帖地址） — [企业微信开发者社区问答](https://developer.work.weixin.qq.com/community/question/detail?content_id=16844140633146929375)；[微信开放社区：企业微信外部群什么时候可以支持添加机器人？](https://developers.weixin.qq.com/community/develop/doc/000ea0714fc9e043508cde47351400)
- V2EX 2025-12-25 的帖子写道：“企业微信官方给的群聊机器人是不能加在外部群聊的”，回帖的结论是“合规的没有，违法的易封号”“只有自动回复” — [V2EX t/1181149](https://www.v2ex.com/t/1181149)
- 有些 CSDN 和掘金文章声称可以“在外部群右上角添加群机器人”拿到 webhook，但这些都是 SCRM 服务商的营销文，与官方答复矛盾，本笔记不采信 — [CSDN 示例](https://blog.csdn.net/2501_94198109/article/details/156989571)；与之矛盾的是 [V2EX t/1181149](https://www.v2ex.com/t/1181149)
- **客户群群发（add_msg_template）**：“最后更新：2025/11/17”。原文写道：“调用该接口并不会直接发送消息给客户/客户群，需要成员确认后才会执行发送”；`chat_type=group` 时 `sender` 必填，`chat_id_list` 最多 2000 个群；“每位客户/每个客户群每月最多可接收条数为当月天数……可在企业微信-群发助手-设置群发规则中调整为每周接收七条或每天接收一条”；在抓到的参数说明里没有看到 @ 成员的字段 — [创建企业群发（Wayback 2026 快照）](https://web.archive.org/web/2026/https://developer.work.weixin.qq.com/document/path/92135)
- **智能机器人**：2026 年的文档目录里有“智能机器人”（接收消息、被动回复、主动回复消息、长连接、API 模式）这一节 — [文档目录（同上快照）](https://web.archive.org/web/2026/https://developer.work.weixin.qq.com/document/path/92135)。至于它能否进外部群，只有一篇腾讯云社区文章声称“2026 年 11 月 8 日……企业微信 5.0.12 智能机器人进驻侧边栏，获得企业内外上下文”，没有官方公告佐证 — [腾讯云开发者社区文章](https://developer.cloud.tencent.com/article/2781493)
- **Server酱对企业微信应用消息的评价**（2026-07-28 更新）：企业微信应用消息“免费、额度宽松、内容显示完整，问题在配置链路长”，需要“注册企业微信、创建应用并开启微信插件”，消息会送到个人微信里的企业微信应用会话 — [Server酱：微信推送 API 怎么做](https://sct.ftqq.com/wechat-push/)
- **未认证企业的规模**：多篇第三方文章（2026-08 前后）称，未认证企业的外部联系人规模为 100 位，认证后免费 2000 位；早期版本是 200。这些都不是官方原文 — [第三方汇总（搜索摘要来源之一）](https://xiaokefu.com.cn/blog/44446.html)

### Inferences
- 免费又能 @ 人的官方组合**只有一种**：建一个企业微信内部群，把要 @ 的人以“企业成员”身份拉进来（他们需要安装企业微信或接受邀请），再用 webhook 的 `mentioned_mobile_list` @ 他们。这本质上是**把群搬到企业微信**，不是发进原来的个人微信群。
- 走“企业微信应用消息 + 微信插件”，个人微信里能收到通知，但这是一对一的应用会话，不是群聊，也没有 @。
- “外部群（客户群）”最接近“个人微信群”的形态，可官方 API 只能发群发任务等人确认，做不到实时告警，也不能 @。

### Gaps
- 企业微信官方帮助中心关于“外部群能否添加机器人”的原文页面本次无法直连，只看到了搜索摘要里的官方答复片段。
- 个人或小团队免费注册企业微信（不认证）在 2026-12 是否仍然可行、群机器人对未认证企业有没有新限制，本次没有拿到官方原文（work.weixin.qq.com 无法访问）。
- 企业微信“5.0.12 智能机器人可获取企业内外上下文”这条说法没有核实，不清楚它能否进外部群、能否主动发言。

## 问题三：公众号测试号模板消息、服务号模板/订阅消息、PushPlus、Server酱能否发到群？能否覆盖多人？免费额度是多少？每个接收人要做什么？

### Takeaway
这些渠道**全都不能发进微信群**，只能推到每个接收人和某个公众号（或企业微信应用）之间的单聊。要覆盖多人，每个接收人都得扫码关注或加入。免费额度：PushPlus 微信渠道实名用户每天 200 次，Server酱 Turbo 免费版每天 5 条，测试号模板消息额度很高但最多 100 个关注者（这些数据来自旧资料）。

### Cited Findings
- **PushPlus 渠道**：官方文档列出“微信、短信、语音、邮件、微信ClawBot、QQ、企业微信、钉钉、飞书……”；“您可以免费使用我们绝大部分的功能，像短信、语音等有较大成本的推送渠道按量计费” — [PushPlus 文档首页](https://www.pushplus.plus/doc/)
- **PushPlus 额度**：微信渠道“每人每日可请求次数为200次”；未实名用户 0 次，实名用户 200 次，会员 2000 次；实名用户“1分钟内接收5次请求”；相同内容 1 小时内最多发 3 条 — [PushPlus 额度说明](https://www.pushplus.plus/doc/help/limit.html)
- **PushPlus 会员**：“10元/月”；会员“可创建群组数、单群组内用户数等额度均大幅提升” — [PushPlus 会员功能](https://www.pushplus.plus/doc/function/vip.html)
- **PushPlus 一对多**：“需要先让用户加入到创建好的群组中。然后在发送消息接口上对一个topic参数，发送的消息将会推送到群组中所有的用户”；接收人“使用APP或微信扫码即可加入到群组中”。这里的“群组”是 PushPlus 自己的订阅组，不是微信群 — [PushPlus 一对多消息](https://www.pushplus.plus/doc/function/more.html)
- **PushPlus 的 ClawBot 渠道**同样受 iLink 的“10 次 / 24 小时需对方主动对话”限制；“一个微信号只能绑定一个ClawBot”（2026-11-12 更新） — [PushPlus ClawBot 渠道](https://www.pushplus.plus/doc/channel/clawbot.html)
- **PushPlus 也能转发到企业微信群机器人**（`/doc/extend/cpbot.html`），落点仍然是企业微信内部群 — [PushPlus 文档首页（链接目录）](https://www.pushplus.plus/doc/)
- **Server酱 Turbo**：“注册即为免费会员，每天最多 5 条；新用户自动获得 7 天全功能试用”；会员“每天最多可发 1000 条”，“每分钟不超过 50 条”；价格为 8 元/月、39 元/12 个月、180 元/60 个月（促销价）；排查步骤要求接收人“没有取消关注/屏蔽服务号”（页面 2026-07-28 更新） — [Server酱 FAQ](https://sct.ftqq.com/docs/getting-started/faq/)
- **Server酱对“个人微信”的立场**：“微信开放平台没有提供「给自己的微信号发消息」的接口”，各类“个人微信 API”多是协议逆向，有封号风险（2026-07-28） — [Server酱：微信推送 API 怎么做](https://sct.ftqq.com/wechat-push/)
- **公众号测试号**：用户列表“最多100个”，模板消息每日调用上限 100000。**来源是 2020 年前后的旧资料，2026 年是否仍然如此未能核实** — [CSDN 测试号说明（旧）](https://blog.csdn.net/weixin_42667608/article/details/110427044)；[测试号管理页](https://mp.weixin.qq.com/debug/cgi-bin/sandbox?t=sandbox%2Findex)
- **服务号模板消息**：多篇第三方资料称个人主体不能注册服务号，只能注册订阅号，订阅号没有模板消息主动推送能力（二手资料） — [有赞：服务号和订阅号的区别](https://www.youzan.com/cms/article/79097.html)；[掘金：只有认证后的服务号才能申请模板消息](https://juejin.cn/post/7268122742401302539)

### Inferences
- 每天几条到几十条的量，PushPlus 实名后的免费额度（200 次/天）足够；Server酱免费版（5 条/天）不够，要付费（约 8 元/月）。
- 这些渠道都是“每人一条通知”，群里的人只能各自在服务号会话里看到，没有群内讨论的上下文，也做不到“@ 某几个人”。想近似“@ 指定成员”，可以只推给那几个人（PushPlus 一对多群组，或者多次一对一推送）。
- 测试号方案要自己搭服务端接口，接收人上限 100、要扫码关注，模板展示样式也受限，而且官方定位是“测试”，稳定性没有保障。

### Gaps
- 微信公众平台 2026 年对测试号和模板消息的最新规则（包括 2023 年模板消息改版后的展示效果）本次无法直连官方文档核实。
- PushPlus 免费账号的群组数和单群组人数上限，文档里没有找到具体数字。

## 问题四：有没有任何官方许可的方式能做到“个人微信群 + @ 成员”？

### Takeaway
**截至 2026-12-09，没有找到任何官方许可的方式。** 微信 ClawBot 只能单聊；企业微信的机器人和自建应用进不了含个人微信用户的外部群；客户群群发需要人工确认、也不能 @；PushPlus、Server酱、公众号模板消息都只能推单聊。能实现的都是 Hook、iPad 协议、桌面自动化这类非官方方案，有封号风险。

### Cited Findings
- ClawBot 官方插件 `chatTypes: ["direct"]`；“支持群聊”的 issue（#42、#236、#327）没有官方回应 — [Tencent/openclaw-weixin](https://github.com/Tencent/openclaw-weixin)；[#327](https://github.com/Tencent/openclaw-weixin/issues/327)
- 企业微信外部群不支持添加群机器人、智能机器人和自建应用，官方建议改用群发接口（社区官方答复，经搜索摘要转引） — [企业微信开发者社区问答](https://developer.work.weixin.qq.com/community/question/detail?content_id=16844140633146929375)
- 客户群群发“需要成员确认后才会执行发送” — [创建企业群发（Wayback 2026 快照）](https://web.archive.org/web/2026/https://developer.work.weixin.qq.com/document/path/92135)
- #42 的评论（2026-08-20）把现状总结为：企业只能“继续人工统计，或者接触 Hook、模拟协议、桌面自动化等不稳定且有封号风险的非官方方案” — [#42](https://github.com/Tencent/openclaw-weixin/issues/42)
- V2EX（2025-12-25）也说：“合规的没有，违法的易封号”；变通办法是“监测消息 然后在内部群生成,人工复制到外部群” — [V2EX t/1181149](https://www.v2ex.com/t/1181149)

### Inferences
- 若坚持用“普通个人微信群 + @ 成员 + 小号发言”，只能走非官方方案（另一位研究者负责这部分）。官方渠道在这一点上可以确定是死路，前提就要调整。
- 合规且免费、又最接近需求的替代方案，按接近程度排列：
  1. **把群迁到企业微信内部群**（成员加入企业，可以继续用企业微信或个人微信的插件收通知），用 webhook + `mentioned_mobile_list` @ 人：免费、无需确认、20 条/分钟，完全满足模板和 @ 的需求。代价是成员要装企业微信或加入企业。
  2. **PushPlus 一对多（实名用户免费 200 次/天）**：把“@ 指定成员”改成“只推给指定成员”。每人扫码关注 PushPlus 服务号并加入群组，程序通过 HTTP 调用即可，接入成本最低。
  3. **ClawBot 单聊**：免费且官方，但要保活（24 小时内用户主动发消息、10 条额度），而且 2026-11 起有静默丢消息的风险，不建议作为主通道。
- 对接入成本的判断：上面三种都是“HTTP POST 一个 JSON”的级别，Rust 的 reqwest 或 Kotlin 的 OkHttp 都能直接调，不需要随程序跑常驻服务（ClawBot 除外，它要长轮询 getupdates 来刷新 context_token，等于要一个常驻进程）。

### Gaps
- 微信是否计划给 ClawBot 开放群聊，没有找到任何官方路线图或表态。
- 企业微信“智能机器人”2026 年下半年的新版本有没有放开外部群，没能核实。建议在企业微信管理后台做一次最小实验：建一个含 1 个个人微信用户的外部群，看“添加机器人”入口在不在。成功的信号是入口存在并能拿到 webhook；失败的信号是入口缺失或灰显。
