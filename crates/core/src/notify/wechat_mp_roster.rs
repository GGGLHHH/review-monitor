//! 设置页的接收人列表：把从微信拉到的关注者并进配置里已有的接收人。
use super::wechat_mp_follower::WeChatMpFollower;
use crate::config::WeChatMpRecipient;
use chrono::{DateTime, Local};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// 拉过一次关注者之后的接收人列表：只有现在还关注着的人，关注时间新的在前，没有时间的在后
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeChatMpRoster {
    pub entries: Vec<RosterEntry>,
}

/// 列表里的一个人
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterEntry {
    pub recipient: WeChatMpRecipient,
    /// 关注的时间；微信没给就是 None
    pub subscribed_at: Option<DateTime<Local>>,
}

impl WeChatMpRoster {
    /// 把关注者并进已有的接收人：还在关注的人保留名字和开关；新关注的人名字空、默认不收提醒
    /// （免得陌生人扫码关注就收到差评）；已经不在关注者里的人去掉（发给他会被微信拒绝）。
    /// openid 重复的只留第一个
    #[must_use]
    pub fn merge_followers(
        recipients: &[WeChatMpRecipient],
        followers: &[WeChatMpFollower],
    ) -> Self {
        // 倒着收：openid 重复时后面的被前面的盖掉，留下第一个
        let known: HashMap<&str, &WeChatMpRecipient> = recipients
            .iter()
            .rev()
            .map(|recipient| (recipient.open_id.as_str(), recipient))
            .collect();
        let mut listed: HashSet<&str> = HashSet::new();
        let mut entries = Vec::new();
        for follower in followers {
            let open_id = follower.open_id.as_str();
            if !listed.insert(open_id) {
                continue;
            }
            let recipient = known.get(open_id).map_or_else(
                || WeChatMpRecipient {
                    open_id: follower.open_id.clone(),
                    name: String::new(),
                    enabled: false,
                },
                |known| (*known).clone(),
            );
            entries.push(RosterEntry {
                recipient,
                subscribed_at: follower.subscribed_at,
            });
        }
        // 稳定排序：Some 比 None 大，倒过来就是新的在前、没时间的在后，同为没时间的保持微信给的先后
        entries.sort_by_key(|entry| Reverse(entry.subscribed_at));
        Self { entries }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const ALICE: &str = "o6_alice_0000000000000000000";
    const BOB: &str = "o6_bob_00000000000000000000";
    const CAROL: &str = "o6_carol_000000000000000000";
    const DAVE: &str = "o6_dave_0000000000000000000";

    fn at(day: u32, hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
    }

    /// 收提醒的接收人
    fn receiving(open_id: &str, name: &str) -> WeChatMpRecipient {
        WeChatMpRecipient {
            open_id: open_id.into(),
            name: name.into(),
            enabled: true,
        }
    }

    /// 不收提醒的接收人
    fn muted(open_id: &str, name: &str) -> WeChatMpRecipient {
        WeChatMpRecipient {
            enabled: false,
            ..receiving(open_id, name)
        }
    }

    fn follower(open_id: &str, subscribed_at: Option<DateTime<Local>>) -> WeChatMpFollower {
        WeChatMpFollower {
            open_id: open_id.into(),
            subscribed_at,
        }
    }

    fn open_ids(roster: &WeChatMpRoster) -> Vec<&str> {
        roster
            .entries
            .iter()
            .map(|entry| entry.recipient.open_id.as_str())
            .collect()
    }

    #[test]
    fn keeps_name_and_switch_of_known_followers() {
        let roster = WeChatMpRoster::merge_followers(
            &[receiving(ALICE, "店长"), muted(BOB, "后厨")],
            &[
                follower(ALICE, Some(at(1, 9))),
                follower(BOB, Some(at(2, 9))),
            ],
        );
        assert_eq!(
            roster.entries,
            [
                RosterEntry {
                    recipient: muted(BOB, "后厨"),
                    subscribed_at: Some(at(2, 9)),
                },
                RosterEntry {
                    recipient: receiving(ALICE, "店长"),
                    subscribed_at: Some(at(1, 9)),
                },
            ]
        );
    }

    #[test]
    fn new_followers_have_no_name_and_do_not_receive() {
        let roster = WeChatMpRoster::merge_followers(
            &[receiving(ALICE, "店长")],
            &[
                follower(ALICE, Some(at(1, 9))),
                follower(BOB, Some(at(3, 9))),
            ],
        );
        assert_eq!(
            roster.entries[0],
            RosterEntry {
                recipient: muted(BOB, ""),
                subscribed_at: Some(at(3, 9)),
            },
            "陌生人扫码关注了也不会自动收到差评"
        );
    }

    #[test]
    fn unfollowed_recipients_are_dropped() {
        let roster =
            WeChatMpRoster::merge_followers(&[receiving(ALICE, "店长")], &[follower(BOB, None)]);
        assert_eq!(open_ids(&roster), [BOB], "不再关注的人从列表里去掉");
    }

    #[test]
    fn newest_first_and_undated_last() {
        let roster = WeChatMpRoster::merge_followers(
            &[receiving(CAROL, ""), receiving(DAVE, "")],
            &[
                follower(ALICE, Some(at(1, 9))),
                follower(BOB, None),
                follower(CAROL, Some(at(5, 9))),
                follower(DAVE, Some(at(1, 18))),
            ],
        );
        assert_eq!(open_ids(&roster), [CAROL, DAVE, ALICE, BOB]);
    }

    #[test]
    fn duplicates_are_listed_once() {
        let roster = WeChatMpRoster::merge_followers(
            &[receiving(ALICE, "店长"), muted(ALICE, "老板")],
            &[
                follower(ALICE, Some(at(1, 9))),
                follower(BOB, Some(at(2, 9))),
                follower(BOB, Some(at(3, 9))),
            ],
        );
        assert_eq!(open_ids(&roster), [BOB, ALICE]);
        assert_eq!(roster.entries[1].recipient.name, "店长", "留第一个");
        assert_eq!(roster.entries[0].subscribed_at, Some(at(2, 9)));
    }

    #[test]
    fn nobody_following_is_empty() {
        let roster = WeChatMpRoster::merge_followers(&[receiving(ALICE, "店长")], &[]);
        assert!(roster.entries.is_empty());
    }
}
