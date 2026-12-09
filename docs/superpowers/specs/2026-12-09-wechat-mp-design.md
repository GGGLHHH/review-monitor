# 微信公众号测试号提醒 设计（小改动）

- 日期：2026-12-09
- 状态：用户已同意方案（「好，做吧」），按此实施
- 背景：企业微信群提醒要求接收人装企业微信、加入企业。接收人只用普通微信时，用公众号测试号的模板消息：每个人在微信里单独收到一条服务通知。免费、官方，不需要服务器、不需要资料。

## 目标 / 不做
- 新增推送渠道「微信公众号（测试号）」，和 Windows 通知、企业微信并列，可单独开关。
- 只在 Windows 版（和企业微信同理，避免两端重复发）。
- 不做：接收用户消息（测试号页面的「接口配置信息」留空）、正式公众号、订阅消息。

## 怎么发
1. 用 appID + appsecret 调 `GET https://api.weixin.qq.com/cgi-bin/token?grant_type=client_credential&appid=…&secret=…` 换 access_token（有效 7200 秒）。适配器在内存里缓存，到期前 5 分钟换新；接口回 40001 / 40014 / 42001（凭证无效或过期）时换新并重试一次。
2. 对每个接收人调 `POST https://api.weixin.qq.com/cgi-bin/message/template/send?access_token=…`，请求体 `{"touser": openid, "template_id": …, "data": {字段: {"value": …}}}`；`errcode != 0` 算失败。

## 模板（用户在测试号页面新建，内容照抄）
```
{{title.DATA}}
平台：{{platform.DATA}}
星级：{{star.DATA}}
门店：{{store.DATA}}
时间：{{time.DATA}}
内容：{{content.DATA}}
```
- 新差评：title =「新差评」，其余按评价填；内容超过 200 字截断加「…」（按字符，不切坏汉字）。
- 掉线 / 恢复 / 接口连续失败 / 测试消息：title = 提醒标题，content = 正文，其余字段填「-」。
- 设置页显示这段模板文字并给「复制」按钮。

## 配置与密钥
- config.toml 新段 `[notify.wechat_mp]`：`enabled`、`app_id`、`template_id`、`open_ids`（列表）。**不进 `notify.enabled`**（保证退回旧版不丢设置，同企业微信）。
- appsecret 经 `SecretStore` 加密存（state 键 `wechat_mp_secret`），界面只显示末 4 位；不进 config.toml、日志、报错。
- 校验（核心）：app_id 以 `wx` 开头、共 18 位字母数字；template_id、openid 只允许字母数字和 `-` `_`，openid 长度 20–64；开启时三项和 appsecret 都必须有，openid 至少一个。

## 发送失败与重复
- 一条提醒要发给多人。部分人发成功、部分失败时整条算失败、按发件箱规则重试（1/5/15/15 分钟，5 次放弃）。为避免重试时给已经收到的人再发一遍，适配器在内存里记「这条提醒已经发给了哪些 openid」，重试时跳过（程序重启后这份记录会丢，最坏情况是重复一条，可以接受）。提醒的标识：差评用评价 key，系统消息用 kind + 标题 + 正文。
- 连不上（超时、DNS）返回 `Unreachable`，沿用「本轮跳过该渠道」规则；其它错误返回 `Rejected`。
- 40164（IP 不在白名单）等常见错误码在测试按钮的结果里翻译成中文提示。access_token 和 appsecret 永远不出现在错误文本里（URL 里带着它们，所以错误文本不拼 URL、不拼 ureq 的原始错误）。

## 界面（设置页新增一节「微信公众号（测试号）」）
开关、appID、appsecret（密码框）、模板 ID、接收人 openid（多行，一行一个；提示「在测试号页面的用户列表里复制」）、模板文字 + 复制按钮、「发一条测试消息」（后台线程，结果显示在旁边）。顶部横幅：开着但读不到 appsecret 时提示。

## 测试
- 核心：配置校验、模板字段填充与截断。
- 适配器：本机模拟服务（同企业微信的做法）验证换 token、缓存、过期重换、发送请求体、多人部分失败后重试只补发失败的人、errcode 映射、错误文本里没有 secret/token。
- toml 读写、`wechat_mp` 不进 `notify.enabled`、旧文件没有这段时关闭；密钥读写；组合根接线和横幅。
- 人工验收：用户申请测试号、关注、填参数、点测试按钮收到通知。
