//! [`ReviewStore`] 的契约：每个实现都要通过的一组检查。
//!
//! 内存实现在 rm-core 自己的测试里调，SQLite 实现在 rm-adapters 的测试里调（经 feature `contract-tests`）。
//! 每个函数收一个刚打开的空库。
use super::review_store::{IngestMode, OutboxState, ReviewFilter, ReviewStore, StoreError};
use super::store_id::StoreId;
use crate::notify::{Alert, AlertKind};
use crate::reviews::{Platform, Review, ReviewKey, Rules};
use chrono::{Local, TimeZone};

const NOW: i64 = 1_800_000_000_000;

fn review(platform: Platform, feedback_id: i64, star: f32) -> Review {
    Review {
        key: ReviewKey {
            platform,
            feedback_id,
        }
        .to_string(),
        platform,
        feedback_id,
        add_time: Local
            .timestamp_millis_opt(1_794_000_000_000 + feedback_id)
            .single()
            .expect("测试用的时间戳在本地时区里有唯一的时间"),
        star,
        content: format!("c{feedback_id}"),
        replied: false,
        source: String::new(),
        poi_name: "店".into(),
        user_name: "u".into(),
    }
}

fn rules() -> Rules {
    Rules {
        meituan_max_star: 3.5,
        dianping_max_star: 3.5,
        platforms: Platform::ALL.to_vec(),
        only_unreplied: false,
    }
}

/// 同一批评价入库两次：第二次没有新差评，发件项和评价都不重复。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn ingest_dedupes_same_key(store: &mut dyn ReviewStore) {
    let batch = [
        review(Platform::Meituan, 1, 1.0),
        review(Platform::Meituan, 2, 5.0),
    ];
    let fresh = store
        .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
        .expect("入库");
    assert_eq!(fresh.len(), 1, "只有差评算新差评");
    let again = store
        .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
        .expect("再次入库");
    assert!(again.is_empty(), "已入库的评价不再算新差评");
    assert_eq!(
        store.due_outbox(NOW).expect("取发件箱").len(),
        1,
        "发件项不重复"
    );
    assert_eq!(
        store.recent(10, ReviewFilter::All).expect("取列表").len(),
        2,
        "评价不重复"
    );
}

/// 美团和点评的评价 id 相同也是两条评价。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn same_id_on_two_platforms_is_distinct(store: &mut dyn ReviewStore) {
    let batch = [
        review(Platform::Meituan, 7, 1.0),
        review(Platform::Dianping, 7, 1.0),
    ];
    let fresh = store
        .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
        .expect("入库");
    assert_eq!(fresh.len(), 2, "两个平台各算一条");
}

/// 标已读 / 未读来回切换，未读差评数跟着变。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn read_flags_toggle_and_count(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[
                review(Platform::Dianping, 1, 1.0),
                review(Platform::Dianping, 2, 2.0),
            ],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    assert_eq!(store.unread_bad_count().expect("计数"), 2, "两条都未读");
    store.mark_read("dp:1").expect("标已读");
    assert_eq!(store.unread_bad_count().expect("计数"), 1, "标已读后少一条");
    assert!(is_read(store, "dp:1"), "dp:1 已读");
    store.mark_unread("dp:1").expect("标未读");
    assert!(!is_read(store, "dp:1"), "dp:1 又未读");
    assert_eq!(
        store.unread_bad_count().expect("计数"),
        2,
        "标未读后恢复两条"
    );
}

fn is_read(store: &dyn ReviewStore, key: &str) -> bool {
    store
        .recent(10, ReviewFilter::BadOnly)
        .expect("取列表")
        .into_iter()
        .find(|stored| stored.review.key == key)
        .expect("这条差评在列表里")
        .read
}

/// 基线模式只入库、不进发件箱。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn baseline_skips_outbox(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[review(Platform::Dianping, 1, 1.0)],
            &rules(),
            &["toast"],
            IngestMode::Baseline,
            NOW,
        )
        .expect("入库");
    assert!(
        store.due_outbox(NOW).expect("取发件箱").is_empty(),
        "基线不进发件箱"
    );
    assert_eq!(
        store
            .recent(10, ReviewFilter::BadOnly)
            .expect("取列表")
            .len(),
        1,
        "基线照样入库"
    );
}

/// 差评提醒发件失败按 1 / 5 / 15 / 15 分钟重试，之后每小时一次，一直不放弃。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn review_outbox_keeps_retrying(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[review(Platform::Meituan, 1, 1.0)],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    let id = store
        .due_outbox(NOW)
        .expect("取发件箱")
        .first()
        .expect("有一条发件项")
        .id;
    let mut time = NOW;
    for (attempts, wait) in (1u32..).zip([1i64, 5, 15, 15]) {
        store.mark_failed(id, time, "boom").expect("记失败");
        let status = store.outbox_status(id).expect("查状态");
        assert_eq!(
            (status.state, status.attempts),
            (OutboxState::Pending, attempts),
            "第 {attempts} 次失败后还在等重试"
        );
        assert_eq!(
            status.next_at_ms,
            time + wait * 60_000,
            "第 {attempts} 次失败后等 {wait} 分钟"
        );
        assert!(
            store
                .due_outbox(status.next_at_ms - 1)
                .expect("取发件箱")
                .is_empty(),
            "未到时间不取"
        );
        time = status.next_at_ms;
    }
    for attempts in 5..=7u32 {
        store.mark_failed(id, time, "boom").expect("记失败");
        let status = store.outbox_status(id).expect("查状态");
        assert_eq!(
            (status.state, status.attempts),
            (OutboxState::Pending, attempts),
            "第 {attempts} 次失败后也不放弃"
        );
        assert_eq!(status.next_at_ms, time + 60 * 60_000, "之后每小时一次");
        time = status.next_at_ms;
    }
    assert_eq!(
        store.due_outbox(time).expect("取发件箱").len(),
        1,
        "到时间照样取出来再发"
    );
    assert_eq!(store.gave_up_count().expect("计数"), 0, "差评提醒不放弃");
}

/// 每个渠道一条发件项，各自标记。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn outbox_rows_per_notifier(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[review(Platform::Meituan, 1, 1.0)],
            &rules(),
            &["toast", "x"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    let due = store.due_outbox(NOW).expect("取发件箱");
    assert_eq!(due.len(), 2, "两个渠道两条");
    let first = due.first().expect("有第一条");
    store.mark_sent(first.id).expect("标已发");
    assert_eq!(
        store.due_outbox(NOW).expect("取发件箱").len(),
        1,
        "发掉的那条不再取"
    );
}

/// 已有的评价再入库会刷新「是否已回复」，已读状态和未读计数不受影响。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn existing_review_refreshes_replied(store: &mut dyn ReviewStore) {
    let mut first = review(Platform::Meituan, 1, 1.0);
    store
        .ingest(&[first.clone()], &rules(), &[], IngestMode::Alert, NOW)
        .expect("入库");
    first.replied = true;
    store
        .ingest(&[first.clone()], &rules(), &[], IngestMode::Alert, NOW)
        .expect("再次入库");
    let stored = store
        .get_review(&first.key)
        .expect("读评价")
        .expect("评价在库里");
    assert!(stored.replied, "已回复刷新了");
    assert_eq!(store.unread_bad_count().expect("计数"), 1, "仍是一条未读");
    store.mark_read(&first.key).expect("标已读");
    assert_eq!(
        store.unread_bad_count().expect("计数"),
        0,
        "标已读后没有未读"
    );
}

/// 状态键值：没有时是 `None`，后写的覆盖先写的。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn state_values_overwrite(store: &mut dyn ReviewStore) {
    assert_eq!(store.get_state("a").expect("读状态"), None, "一开始没有");
    store.set_state("a", "1").expect("写状态");
    store.set_state("a", "2").expect("写状态");
    assert_eq!(
        store.get_state("a").expect("读状态").as_deref(),
        Some("2"),
        "后写的覆盖先写的"
    );
}

/// 阈值变了重新标记差评，不补发通知。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn reclassify_relabels_without_outbox(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[review(Platform::Meituan, 1, 3.0)],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    let due_before = store.due_outbox(NOW).expect("取发件箱").len();
    let stricter = Rules {
        meituan_max_star: 2.0,
        dianping_max_star: 2.0,
        ..rules()
    };
    store.reclassify(&stricter).expect("重新标记");
    assert!(
        store
            .recent(10, ReviewFilter::BadOnly)
            .expect("取列表")
            .is_empty(),
        "3★ 在 2★ 阈值下不算差评"
    );
    assert_eq!(
        store.due_outbox(NOW).expect("取发件箱").len(),
        due_before,
        "重新标记不动发件箱"
    );
}

/// 「出现在列表里的差评都要推」：enqueue_alertable 把当前差评补进发件箱，首次基线的不补，重复调用不翻倍。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn enqueue_alertable_backfills_current_bad(store: &mut dyn ReviewStore) {
    // 首次基线：一条 1★ 差评当基线（不提醒）
    store
        .ingest(
            &[review(Platform::Meituan, 1, 1.0)],
            &rules(),
            &[],
            IngestMode::Baseline,
            NOW,
        )
        .expect("基线入库");
    // 正常新差评：1★，Alert 模式，但入库时没开任何渠道（notifiers 空）
    store
        .ingest(
            &[review(Platform::Meituan, 2, 1.0)],
            &rules(),
            &[],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    assert!(
        store.due_outbox(NOW).expect("取发件箱").is_empty(),
        "入库时没开渠道，发件箱是空的"
    );
    // 开了 toast：补发件箱——Alert 的那条补，基线那条不补
    let added = store.enqueue_alertable(&["toast"], NOW).expect("补发件箱");
    assert_eq!(added, 1, "只补可提醒的那一条");
    let due = store.due_outbox(NOW).expect("取发件箱");
    assert_eq!(due.len(), 1, "发件箱里只有可提醒那条");
    assert_eq!(
        (due[0].review_key.as_str(), due[0].notifier.as_str()),
        ("mt:2", "toast"),
        "补的是 Alert 模式那条，渠道是 toast"
    );
    // 再调一次不会重复
    let again = store.enqueue_alertable(&["toast"], NOW).expect("再补");
    assert_eq!(again, 0, "已在发件箱的不重复补");
    assert_eq!(
        store.due_outbox(NOW).expect("取发件箱").len(),
        1,
        "还是一条"
    );
}

/// 阈值放宽后，原来不是差评、现在变差评的评价，enqueue_alertable 会把它补进发件箱。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn enqueue_alertable_after_reclassify(store: &mut dyn ReviewStore) {
    // 4★，阈值 3.5 时不是差评；Alert 模式入库（可提醒），当时就算开了渠道也不会进发件箱
    store
        .ingest(
            &[review(Platform::Meituan, 1, 4.0)],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    assert!(
        store.due_outbox(NOW).expect("取发件箱").is_empty(),
        "4★ 在 3.5 阈值下不是差评，没进发件箱"
    );
    // 阈值提到 4 → 重新标记 → 4★ 变差评
    let looser = Rules {
        meituan_max_star: 4.0,
        dianping_max_star: 4.0,
        ..rules()
    };
    store.reclassify(&looser).expect("重新标记");
    let added = store.enqueue_alertable(&["toast"], NOW).expect("补发件箱");
    assert_eq!(added, 1, "现在变差评了，补一条");
    let due = store.due_outbox(NOW).expect("取发件箱");
    assert_eq!(due.len(), 1, "发件箱里只有那条 4★");
    assert_eq!(due[0].review_key.as_str(), "mt:1", "补的就是那条 4★");
}

/// 顾客改了评分（同一条评价再拉到时星级变了）：按新星级重新判定，变成差评的要能推出去。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn rescored_review_is_reevaluated(store: &mut dyn ReviewStore) {
    let mut rescored = review(Platform::Meituan, 1, 5.0);
    store
        .ingest(
            &[rescored.clone()],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    assert!(
        store.due_outbox(NOW).expect("取发件箱").is_empty(),
        "5★ 不是差评"
    );
    rescored.star = 1.0;
    store
        .ingest(&[rescored], &rules(), &["toast"], IngestMode::Alert, NOW)
        .expect("再次入库");
    assert_eq!(
        store
            .recent(10, ReviewFilter::BadOnly)
            .expect("取列表")
            .len(),
        1,
        "改成 1★ 后列表里算差评"
    );
    store.enqueue_alertable(&["toast"], NOW).expect("补发件箱");
    assert_eq!(
        store.due_outbox(NOW).expect("取发件箱").len(),
        1,
        "改分后成了差评，要推"
    );
}

/// 不存在的发件项：查状态、记失败、标已发都报 [`StoreError::OutboxItemMissing`]。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn unknown_outbox_id_is_missing(store: &mut dyn ReviewStore) {
    assert!(
        matches!(
            store.outbox_status(999),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "查不存在的发件项"
    );
    assert!(
        matches!(
            store.mark_failed(999, NOW, "boom"),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "给不存在的发件项记失败"
    );
    assert!(
        matches!(
            store.mark_sent(999),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "把不存在的发件项标已发"
    );
}

/// 门店缓存：一开始为空，写进去按原顺序读回，写空切片清掉。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn cached_store_ids_roundtrip(store: &mut dyn ReviewStore) {
    assert!(
        store.cached_store_ids().expect("读门店").is_empty(),
        "一开始没有门店"
    );
    let ids = [
        StoreId::from("1".to_string()),
        StoreId::from("2".to_string()),
    ];
    store.set_cached_store_ids(&ids).expect("写门店");
    assert_eq!(
        store.cached_store_ids().expect("读门店"),
        ids,
        "按原顺序读回"
    );
    store.set_cached_store_ids(&[]).expect("清门店");
    assert!(
        store.cached_store_ids().expect("读门店").is_empty(),
        "写空切片就清掉"
    );
}

fn login_lost() -> Alert {
    Alert::system(
        AlertKind::LoginLost,
        "差评监控：需要重新登录",
        "后台登录已失效，监控已暂停。请打开程序登录。",
    )
}

/// 系统消息入队后原样取回：渠道、类型、标题、正文都不变。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn system_outbox_keeps_alert_text(store: &mut dyn ReviewStore) {
    let alert = login_lost();
    let id = store
        .enqueue_system("wecom", &alert, NOW)
        .expect("系统消息入队");
    assert!(
        store
            .due_system_outbox(NOW - 1)
            .expect("取系统发件箱")
            .is_empty(),
        "入队时间之前不取"
    );
    let due = store.due_system_outbox(NOW).expect("取系统发件箱");
    assert_eq!(due.len(), 1, "入队一条取回一条");
    let item = due.first().expect("有一条");
    assert_eq!(item.id, id, "id 和入队时给的一样");
    assert_eq!(item.notifier, "wecom", "渠道不变");
    assert_eq!(item.attempts, 0, "还没发过");
    assert_eq!(item.alert.kind, alert.kind, "类型不变");
    assert_eq!(item.alert.title, alert.title, "标题不变");
    assert_eq!(item.alert.body, alert.body, "正文不变");
    store.mark_system_sent(id).expect("标已发");
    assert!(
        store
            .due_system_outbox(i64::MAX)
            .expect("取系统发件箱")
            .is_empty(),
        "发掉的不再取"
    );
    assert_eq!(
        store.system_outbox_status(id).expect("查状态").state,
        OutboxState::Sent,
        "标成已发"
    );
}

/// 系统消息发送失败也按 1 / 5 / 15 / 15 分钟重试，第 5 次失败放弃。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn system_outbox_retries_then_gives_up(store: &mut dyn ReviewStore) {
    let id = store
        .enqueue_system("toast", &login_lost(), NOW)
        .expect("系统消息入队");
    let mut time = NOW;
    for (attempts, wait) in (1u32..).zip([1i64, 5, 15, 15]) {
        store.mark_system_failed(id, time, "boom").expect("记失败");
        let status = store.system_outbox_status(id).expect("查状态");
        assert_eq!(
            (status.state, status.attempts),
            (OutboxState::Pending, attempts),
            "第 {attempts} 次失败后还在等重试"
        );
        assert_eq!(
            status.next_at_ms,
            time + wait * 60_000,
            "第 {attempts} 次失败后等 {wait} 分钟"
        );
        assert!(
            store
                .due_system_outbox(status.next_at_ms - 1)
                .expect("取系统发件箱")
                .is_empty(),
            "未到时间不取"
        );
        time = status.next_at_ms;
    }
    store.mark_system_failed(id, time, "boom").expect("记失败");
    assert_eq!(
        store.system_outbox_status(id).expect("查状态").state,
        OutboxState::GaveUp,
        "第 5 次失败放弃"
    );
    assert!(
        store
            .due_system_outbox(i64::MAX)
            .expect("取系统发件箱")
            .is_empty(),
        "放弃的不再取"
    );
    assert_eq!(store.gave_up_count().expect("计数"), 1, "放弃了一条");
}

/// 放弃的条数 = 评价发件箱 + 系统发件箱。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn gave_up_count_includes_system_outbox(store: &mut dyn ReviewStore) {
    store
        .ingest(
            &[review(Platform::Meituan, 1, 1.0)],
            &rules(),
            &["toast"],
            IngestMode::Alert,
            NOW,
        )
        .expect("入库");
    let review_item = store
        .due_outbox(NOW)
        .expect("取发件箱")
        .first()
        .expect("有一条发件项")
        .id;
    let system_item = store
        .enqueue_system("toast", &login_lost(), NOW)
        .expect("系统消息入队");
    for _ in 0..5 {
        store.mark_failed(review_item, NOW, "boom").expect("记失败");
        store
            .mark_system_failed(system_item, NOW, "boom")
            .expect("记失败");
    }
    assert_eq!(
        store.gave_up_count().expect("计数"),
        1,
        "差评提醒不放弃，只有系统消息那条放弃"
    );
}

/// 不存在的系统发件项：查状态、记失败、标已发都报 [`StoreError::OutboxItemMissing`]。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn unknown_system_outbox_id_is_missing(store: &mut dyn ReviewStore) {
    assert!(
        matches!(
            store.system_outbox_status(999),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "查不存在的系统发件项"
    );
    assert!(
        matches!(
            store.mark_system_failed(999, NOW, "boom"),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "给不存在的系统发件项记失败"
    );
    assert!(
        matches!(
            store.mark_system_sent(999),
            Err(StoreError::OutboxItemMissing { id: 999 })
        ),
        "把不存在的系统发件项标已发"
    );
}

fn login_restored() -> Alert {
    Alert::system(
        AlertKind::LoginRestored,
        "差评监控：已恢复",
        "登录已恢复，监控继续。",
    )
}

fn system_state(store: &dyn ReviewStore, id: i64) -> OutboxState {
    store.system_outbox_status(id).expect("查状态").state
}

/// 入队「已恢复」时，同一渠道还没发出的「需要重新登录」作废；别的渠道、已发出的不动，作废的不算放弃。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn restored_supersedes_pending_login_lost(store: &mut dyn ReviewStore) {
    let sent_lost = store
        .enqueue_system("wecom", &login_lost(), NOW)
        .expect("系统消息入队");
    store.mark_system_sent(sent_lost).expect("标已发");
    let pending_lost = store
        .enqueue_system("wecom", &login_lost(), NOW)
        .expect("系统消息入队");
    let other_channel = store
        .enqueue_system("toast", &login_lost(), NOW)
        .expect("系统消息入队");
    let api_error = store
        .enqueue_system("wecom", &Alert::system(AlertKind::ApiError, "t", "b"), NOW)
        .expect("系统消息入队");
    let restored = store
        .enqueue_system("wecom", &login_restored(), NOW)
        .expect("系统消息入队");
    assert_eq!(
        system_state(store, pending_lost),
        OutboxState::Superseded,
        "没发出的掉线消息作废"
    );
    assert_eq!(
        system_state(store, sent_lost),
        OutboxState::Sent,
        "已发出的不动"
    );
    assert_eq!(
        system_state(store, other_channel),
        OutboxState::Pending,
        "别的渠道不动"
    );
    assert_eq!(
        system_state(store, api_error),
        OutboxState::Pending,
        "别的类型不动"
    );
    let due: Vec<i64> = store
        .due_system_outbox(NOW)
        .expect("取系统发件箱")
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(due, [other_channel, api_error, restored], "作废的不再取");
    assert_eq!(store.gave_up_count().expect("计数"), 0, "作废不算放弃");
}

/// 入队「需要重新登录」时，同一渠道还没发出的「已恢复」作废（等重试的也算没发出）。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn login_lost_supersedes_pending_restored(store: &mut dyn ReviewStore) {
    let restored = store
        .enqueue_system("wecom", &login_restored(), NOW)
        .expect("系统消息入队");
    store
        .mark_system_failed(restored, NOW, "boom")
        .expect("记失败");
    let lost = store
        .enqueue_system("wecom", &login_lost(), NOW)
        .expect("系统消息入队");
    assert_eq!(
        system_state(store, restored),
        OutboxState::Superseded,
        "等重试的已恢复消息作废"
    );
    assert_eq!(system_state(store, lost), OutboxState::Pending, "新的待发");
    assert_eq!(store.gave_up_count().expect("计数"), 0, "作废不算放弃");
}

/// 入队时间早于给定时间、还没发出的系统消息标成过期；按入队时间算，不看重试排到了什么时候。
///
/// # Panics
///
/// 实现不符合契约时。
pub fn stale_system_outbox_expires(store: &mut dyn ReviewStore) {
    const MINUTE: i64 = 60_000;
    let old = store
        .enqueue_system("wecom", &login_lost(), NOW)
        .expect("系统消息入队");
    store
        .mark_system_failed(old, NOW + 20 * MINUTE, "boom")
        .expect("记失败");
    let old_sent = store
        .enqueue_system("toast", &login_lost(), NOW)
        .expect("系统消息入队");
    store.mark_system_sent(old_sent).expect("标已发");
    let fresh = store
        .enqueue_system(
            "wecom",
            &Alert::system(AlertKind::ApiError, "t", "b"),
            NOW + 10 * MINUTE,
        )
        .expect("系统消息入队");
    let expired = store
        .expire_system_outbox(NOW + 10 * MINUTE)
        .expect("标过期");
    assert_eq!(expired, 1, "只有入队早于这个时间、还没发出的那条");
    assert_eq!(system_state(store, old), OutboxState::Expired, "旧的过期");
    assert_eq!(
        system_state(store, old_sent),
        OutboxState::Sent,
        "已发出的不动"
    );
    assert_eq!(
        system_state(store, fresh),
        OutboxState::Pending,
        "入队时间不早于给定时间的不动"
    );
    let due: Vec<i64> = store
        .due_system_outbox(i64::MAX)
        .expect("取系统发件箱")
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(due, [fresh], "过期的不再取");
    assert_eq!(store.gave_up_count().expect("计数"), 0, "过期不算放弃");
}
