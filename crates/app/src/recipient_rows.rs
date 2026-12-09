//! 设置页「微信公众号」接收人列表和配置、拉到的关注者之间的换算。
use crate::ui::RecipientRow;
use chrono::{DateTime, Local};
use rm_core::config::WeChatMpRecipient;
use rm_core::notify::WeChatMpRoster;
use std::collections::HashSet;

/// 配置里的接收人 → 界面上的行（还没拉过关注者：不显示关注时间）
pub fn rows_from_recipients(recipients: &[WeChatMpRecipient]) -> Vec<RecipientRow> {
    recipients.iter().map(row_from_recipient).collect()
}

/// 拉完关注者、并好的列表 → 界面上的行
pub fn rows_from_roster(roster: &WeChatMpRoster) -> Vec<RecipientRow> {
    roster
        .entries
        .iter()
        .map(|entry| {
            let mut row = row_from_recipient(&entry.recipient);
            row.followed_at = followed_text(entry.subscribed_at).into();
            row
        })
        .collect()
}

/// 界面上的行 → 配置里的接收人（名字去掉首尾空白）
pub fn recipients_from_rows(
    rows: impl IntoIterator<Item = RecipientRow>,
) -> Vec<WeChatMpRecipient> {
    rows.into_iter()
        .map(|row| WeChatMpRecipient {
            open_id: row.open_id.to_string(),
            name: row.name.trim().to_string(),
            enabled: row.receiving,
        })
        .collect()
}

/// 刷新完给人看的一句话：几个人在关注、几个是新来的
pub fn refresh_summary(before: &[WeChatMpRecipient], roster: &WeChatMpRoster) -> String {
    let known: HashSet<&str> = before
        .iter()
        .map(|recipient| recipient.open_id.as_str())
        .collect();
    let newcomers = roster
        .entries
        .iter()
        .filter(|entry| !known.contains(entry.recipient.open_id.as_str()))
        .count();
    if newcomers > 0 {
        format!("关注者 {} 人，新来 {newcomers} 人", roster.entries.len())
    } else {
        format!("关注者 {} 人", roster.entries.len())
    }
}

fn row_from_recipient(recipient: &WeChatMpRecipient) -> RecipientRow {
    RecipientRow {
        open_id: recipient.open_id.clone().into(),
        name: recipient.name.clone().into(),
        receiving: recipient.enabled,
        test_ok: true,
        ..RecipientRow::default()
    }
}

fn followed_text(subscribed_at: Option<DateTime<Local>>) -> String {
    subscribed_at.map_or_else(String::new, |at| {
        at.format("关注于 %m-%d %H:%M").to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use rm_core::notify::WeChatMpFollower;

    const ALICE: &str = "oXQZk3CWGGFVKBzec8WbcEdRw-U4";
    const BOB: &str = "oXQZk3DrS2GzikStXc6MVcsUDyxI";

    fn recipient(open_id: &str, name: &str, enabled: bool) -> WeChatMpRecipient {
        WeChatMpRecipient {
            open_id: open_id.into(),
            name: name.into(),
            enabled,
        }
    }

    fn follower(open_id: &str, hour: u32) -> WeChatMpFollower {
        WeChatMpFollower {
            open_id: open_id.into(),
            subscribed_at: Some(Local.with_ymd_and_hms(2026, 12, 9, hour, 58, 0).unwrap()),
        }
    }

    #[test]
    fn recipients_roundtrip_through_rows() {
        let recipients = [recipient(ALICE, "小青龙", true), recipient(BOB, "", false)];
        let rows = rows_from_recipients(&recipients);
        assert_eq!(rows[0].name, "小青龙");
        assert!(rows[0].receiving);
        assert_eq!(rows[0].followed_at, "", "没拉过关注者不显示时间");
        assert_eq!(recipients_from_rows(rows), recipients);
    }

    #[test]
    fn names_are_trimmed() {
        let row = RecipientRow {
            open_id: ALICE.into(),
            name: "  店长 ".into(),
            receiving: true,
            ..RecipientRow::default()
        };
        assert_eq!(
            recipients_from_rows([row]),
            [recipient(ALICE, "店长", true)]
        );
    }

    #[test]
    fn roster_rows_show_follow_time_and_drop_unfollowed() {
        let roster = WeChatMpRoster::merge_followers(
            &[recipient(ALICE, "小青龙", true)],
            &[follower(BOB, 17)],
        );
        let rows = rows_from_roster(&roster);
        assert_eq!(rows.len(), 1, "不再关注的人不显示");
        assert_eq!(rows[0].open_id, BOB);
        assert_eq!(rows[0].followed_at, "关注于 12-09 17:58");
        assert!(!rows[0].receiving, "新来的默认不收");
    }

    #[test]
    fn summary_counts_followers_and_newcomers() {
        let before = [recipient(ALICE, "小青龙", true)];
        let roster =
            WeChatMpRoster::merge_followers(&before, &[follower(ALICE, 9), follower(BOB, 17)]);
        assert_eq!(refresh_summary(&before, &roster), "关注者 2 人，新来 1 人");
        let same = WeChatMpRoster::merge_followers(&before, &[follower(ALICE, 9)]);
        assert_eq!(refresh_summary(&before, &same), "关注者 1 人");
    }
}
