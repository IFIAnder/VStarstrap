use crate::bilibili::auth::get_or_login_credential;
use crate::bilibili::danmaku::{connect_and_stream, LiveEvent};
use crate::bilibili::room::{get_room_info, send_danmaku};
use crate::config::AppConfig;
use crate::models::{
    BiliCredential, FriendRequestItem, LinkerEvent, LogKind, SharedDashboard, StatusTone,
};
use crate::roblox::{FriendRequestOutcome, RobloxFriendClient, ROBLOX_USER_AGENT};
use chrono::Local;
use regex::Regex;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};

struct QueueState {
    queued_keys: HashSet<String>,
    cooldowns: HashMap<String, Instant>,
}

#[derive(Clone)]
struct RuntimeContext {
    cfg: Arc<AppConfig>,
    dashboard: SharedDashboard,
    http_client: Client,
    credential: BiliCredential,
    real_room_id: u64,
    bot_uid: u64,
    roblox: RobloxFriendClient,
    event_tx: Option<broadcast::Sender<LinkerEvent>>,
    queue_state: Arc<Mutex<QueueState>>,
}

impl RuntimeContext {
    fn emit_event(&self, event: LinkerEvent) {
        if let Some(ref tx) = self.event_tx {
            let _ = tx.send(event);
        }
    }

    async fn safe_send_danmaku(&self, text: &str) {
        match send_danmaku(&self.http_client, &self.credential, self.real_room_id, text).await {
            Ok(()) => {
                self.dashboard
                    .info(format!("已发送直播间反馈弹幕: {text}"))
                    .await
            }
            Err(e) => {
                self.dashboard
                    .error(format!("发送直播间反馈弹幕失败 ({text}): {e}"))
                    .await;
            }
        }
    }

    async fn refresh_cooldowns(&self) {
        let now = Instant::now();
        let mut guard = self.queue_state.lock().await;
        guard.cooldowns.retain(|_, exp| *exp > now);
        let count = guard.cooldowns.len();
        drop(guard);
        self.dashboard.set_cooldown_count(count).await;
    }
}

/// One manual chat message from the reply box plus the caller's result channel.
pub type DanmakuRequest = (String, oneshot::Sender<Result<(), String>>);

pub async fn run_engine(
    cfg: Arc<AppConfig>,
    dashboard: SharedDashboard,
    event_tx: Option<broadcast::Sender<LinkerEvent>>,
    control: Option<mpsc::Receiver<DanmakuRequest>>,
) -> Result<(), &'static str> {
    cfg.validate().map_err(|_| "请检查联动配置。")?;

    let http_client = Client::builder()
        .user_agent(ROBLOX_USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(cfg.request_timeout_secs))
        .build()
        .map_err(|_| "无法初始化 B 站网络连接。")?;

    dashboard
        .info("正在初始化 RB-Linker (Rust 异步引擎)...")
        .await;
    dashboard
        .info(format!(
            "已载入自动回复关键词 {} 条。",
            cfg.keyword_replies.len()
        ))
        .await;
    dashboard
        .info(format!(
            "礼物自动感谢状态: {}",
            if cfg.auto_thank_gift_enabled {
                "开启"
            } else {
                "关闭"
            }
        ))
        .await;
    dashboard
        .info(format!(
            "好友申请队列: cooldown={}s interval={}s max_queue={}",
            cfg.friend_request_cooldown_secs,
            cfg.friend_request_interval_secs,
            cfg.max_friend_request_queue_size
        ))
        .await;

    let credential = get_or_login_credential(&http_client, &cfg, &dashboard).await?;
    let real_room_id = get_room_info(&http_client, cfg.bili_room_id).await?;
    let bot_uid = credential.uid();

    let roblox = RobloxFriendClient::new(
        &cfg.roblox_security_cookie,
        cfg.request_timeout_secs,
        None,
        None,
    )
    .map_err(|_| "无法初始化 Roblox 连接，请检查 Roblox 配置。")?;
    dashboard
        .set_roblox_status("等待验证", StatusTone::Info)
        .await;
    dashboard
        .info(format!(
            "房间初始化完成: real_room_id={} bot_uid={}",
            real_room_id, bot_uid
        ))
        .await;

    let ctx = RuntimeContext {
        cfg: cfg.clone(),
        dashboard: dashboard.clone(),
        http_client,
        credential,
        real_room_id,
        bot_uid,
        roblox,
        event_tx,
        queue_state: Arc::new(Mutex::new(QueueState {
            queued_keys: HashSet::new(),
            cooldowns: HashMap::new(),
        })),
    };

    let (req_tx, req_rx) = mpsc::channel::<FriendRequestItem>(cfg.max_friend_request_queue_size);

    // All workers live inside this future. Dropping the engine on Stop also
    // drops the socket, QR polling and in-flight replies, never detaches them.
    tokio::join!(
        run_friend_queue_worker(ctx.clone(), req_rx),
        run_accept_loop(ctx.clone()),
        run_bilibili_listener_forever(ctx.clone(), req_tx),
        run_danmaku_worker(ctx, control),
    );
    Ok(())
}

/// Sends manual replies from the overlay reply box through the same signed-in
/// Bilibili session the engine already holds.
async fn run_danmaku_worker(ctx: RuntimeContext, control: Option<mpsc::Receiver<DanmakuRequest>>) {
    let Some(mut control) = control else {
        std::future::pending::<()>().await;
        return;
    };
    while let Some((text, reply)) = control.recv().await {
        let result = match send_danmaku(&ctx.http_client, &ctx.credential, ctx.real_room_id, &text)
            .await
        {
            Ok(()) => {
                ctx.dashboard
                    .info(format!("已发送直播间弹幕: {text}"))
                    .await;
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                ctx.dashboard
                    .error(format!("发送直播间弹幕失败 ({text}): {message}"))
                    .await;
                Err(message)
            }
        };
        let _ = reply.send(result);
    }
}

async fn run_bilibili_listener_forever(
    ctx: RuntimeContext,
    req_tx: mpsc::Sender<FriendRequestItem>,
) {
    let friend_cmd_re = Regex::new(r"^#好友\s+(.+?)$").expect("valid friend command regex");

    loop {
        ctx.dashboard
            .set_bili_status("连接中", StatusTone::Info)
            .await;
        ctx.dashboard
            .info(format!(
                "正在连接 B 站直播间监听: room_id={}",
                ctx.real_room_id
            ))
            .await;

        let (ev_tx, mut ev_rx) = mpsc::channel::<LiveEvent>(256);
        let stream = connect_and_stream(&ctx.http_client, &ctx.credential, ctx.real_room_id, ev_tx);
        let handle_events = async {
            while let Some(event) = ev_rx.recv().await {
                match event {
                    LiveEvent::Verified => {
                        ctx.dashboard
                            .set_bili_status("已连接", StatusTone::Ok)
                            .await;
                        ctx.dashboard
                            .info("B 站直播间连接已建立，开始监听实时弹幕。")
                            .await;
                    }
                    LiveEvent::Danmaku {
                        uid,
                        username,
                        text,
                    } => {
                        ctx.emit_event(LinkerEvent::Danmaku {
                            uid,
                            username: username.clone(),
                            text: text.clone(),
                        });
                        let is_self = uid == ctx.bot_uid;
                        let trimmed = text.trim();

                        if let Some(caps) = friend_cmd_re.captures(trimmed) {
                            let roblox_input = caps[1].trim().to_string();
                            if is_self {
                                ctx.dashboard
                                    .push_log(
                                        LogKind::CommandMuted,
                                        "好友指令(已忽略)",
                                        format!("{username}: {text} (机器人自身弹幕)"),
                                    )
                                    .await;
                                continue;
                            }
                            ctx.dashboard
                                .push_log(
                                    LogKind::Command,
                                    "好友指令",
                                    format!("{username}: {text}"),
                                )
                                .await;
                            try_enqueue(&ctx, &req_tx, username, Some(uid), roblox_input).await;
                        } else {
                            let note = if is_self { " (机器人自身)" } else { "" };
                            ctx.dashboard
                                .push_log(
                                    LogKind::Danmaku,
                                    "弹幕",
                                    format!("{username}: {text}{note}"),
                                )
                                .await;

                            if !is_self {
                                if let Some((kw, reply)) = ctx
                                    .cfg
                                    .keyword_replies
                                    .iter()
                                    .find(|(k, _)| text.contains(k.as_str()))
                                {
                                    ctx.dashboard
                                        .info(format!("命中关键词 [{kw}]，准备自动回复。"))
                                        .await;
                                    ctx.safe_send_danmaku(reply).await;
                                }
                            }
                        }
                    }
                    LiveEvent::Gift {
                        username,
                        gift_name,
                        num,
                    } => {
                        ctx.dashboard
                            .push_log(
                                LogKind::Gift,
                                "礼物",
                                format!("{username}: {gift_name} x{num}"),
                            )
                            .await;
                        if ctx.cfg.auto_thank_gift_enabled {
                            ctx.safe_send_danmaku(&ctx.cfg.auto_thank_gift_message)
                                .await;
                        }
                    }
                }
            }
        };
        let (result, ()) = tokio::join!(stream, handle_events);
        match result {
            Ok(()) => {
                ctx.dashboard
                    .set_bili_status("重连中", StatusTone::Warn)
                    .await;
                ctx.dashboard
                    .warn(format!(
                        "B 站直播监听已断开，{} 秒后自动重连。",
                        ctx.cfg.reconnect_delay_secs
                    ))
                    .await;
            }
            Err(e) => {
                ctx.dashboard
                    .set_bili_status("弹幕连接失败，正在重试", StatusTone::Error)
                    .await;
                ctx.dashboard
                    .error(format!(
                        "B 站直播监听异常: {e}，{} 秒后自动重连。",
                        ctx.cfg.reconnect_delay_secs
                    ))
                    .await;
            }
        }

        tokio::time::sleep(Duration::from_secs(ctx.cfg.reconnect_delay_secs.max(1))).await;
    }
}

async fn try_enqueue(
    ctx: &RuntimeContext,
    tx: &mpsc::Sender<FriendRequestItem>,
    requester_name: String,
    requester_uid: Option<u64>,
    roblox_input: String,
) {
    ctx.refresh_cooldowns().await;
    let key = roblox_input.trim().to_ascii_lowercase();
    if key.is_empty() {
        return;
    }

    let mut guard = ctx.queue_state.lock().await;
    if let Some(exp) = guard.cooldowns.get(&key) {
        let rem = exp.saturating_duration_since(Instant::now()).as_secs();
        drop(guard);
        ctx.dashboard
            .warn(format!("好友申请命中冷却 ({roblox_input})，剩余 {rem}s。"))
            .await;
        return;
    }
    if guard.queued_keys.contains(&key) {
        drop(guard);
        ctx.dashboard
            .warn(format!("好友申请已在队列中，跳过重复排队: {roblox_input}"))
            .await;
        return;
    }

    let item = FriendRequestItem {
        requester_name: requester_name.clone(),
        requester_uid,
        roblox_input: roblox_input.clone(),
        normalized_key: key.clone(),
    };

    match tx.try_send(item) {
        Ok(()) => {
            guard.queued_keys.insert(key);
            let qlen = guard.queued_keys.len();
            drop(guard);
            ctx.dashboard.set_queue_size(qlen).await;
            ctx.dashboard
                .info(format!(
                    "好友申请已入队: input={roblox_input} requester={requester_name} queue={qlen}"
                ))
                .await;
        }
        Err(_) => {
            drop(guard);
            ctx.dashboard
                .warn(format!("好友申请队列已满，暂无法加入: {roblox_input}"))
                .await;
        }
    }
}

async fn run_friend_queue_worker(ctx: RuntimeContext, mut rx: mpsc::Receiver<FriendRequestItem>) {
    while let Some(item) = rx.recv().await {
        process_friend_request(&ctx, &item).await;
        {
            let mut guard = ctx.queue_state.lock().await;
            guard.queued_keys.remove(&item.normalized_key);
            guard.cooldowns.insert(
                item.normalized_key.clone(),
                Instant::now() + Duration::from_secs(ctx.cfg.friend_request_cooldown_secs),
            );
            let qlen = guard.queued_keys.len();
            drop(guard);
            ctx.dashboard.set_queue_size(qlen).await;
        }
        ctx.refresh_cooldowns().await;

        tokio::time::sleep(Duration::from_secs(
            ctx.cfg.friend_request_interval_secs.max(1),
        ))
        .await;
    }
}

async fn process_friend_request(ctx: &RuntimeContext, item: &FriendRequestItem) {
    ctx.dashboard
        .set_roblox_status("发送申请中", StatusTone::Info)
        .await;
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

    let Some(roblox_profile) = ctx.roblox.resolve_user_profile(&item.roblox_input).await else {
        let reason = format!("无法解析 Roblox 用户: {}", item.roblox_input);
        ctx.dashboard.warn(&reason).await;
        ctx.emit_event(LinkerEvent::FriendRequestFailed {
            roblox_input: item.roblox_input.clone(),
            roblox_id: None,
            roblox_username: None,
            bili_uid: item.requester_uid,
            bili_username: item.requester_name.clone(),
            reason,
            created_at: now,
        });
        ctx.dashboard
            .set_roblox_status("已连接", StatusTone::Ok)
            .await;
        return;
    };

    match ctx.roblox.send_friend_request(roblox_profile.user_id).await {
        FriendRequestOutcome::Sent => {
            ctx.dashboard.inc_sent().await;
            ctx.emit_event(LinkerEvent::FriendRequestSent {
                roblox_id: roblox_profile.user_id,
                roblox_username: roblox_profile.username.clone(),
                bili_uid: item.requester_uid,
                bili_username: item.requester_name.clone(),
                created_at: now,
            });
            if ctx.cfg.send_feedback {
                ctx.safe_send_danmaku(&format!(
                    "[bot]:Roblox 好友{}的好友申请已发送请查看",
                    roblox_profile.user_id
                ))
                .await;
            }
        }
        FriendRequestOutcome::Exists => {
            ctx.dashboard
                .info(format!(
                    "Roblox 用户 {} 已是好友或申请已存在，跳过重复添加。",
                    roblox_profile.username
                ))
                .await;
            ctx.emit_event(LinkerEvent::FriendRequestExists {
                roblox_id: roblox_profile.user_id,
                roblox_username: roblox_profile.username.clone(),
                bili_uid: item.requester_uid,
                bili_username: item.requester_name.clone(),
                created_at: now,
            });
        }
        FriendRequestOutcome::Failed(reason) => {
            ctx.dashboard
                .error(format!(
                    "向 {} 发送好友申请失败: {reason}",
                    roblox_profile.username
                ))
                .await;
            ctx.emit_event(LinkerEvent::FriendRequestFailed {
                roblox_input: item.roblox_input.clone(),
                roblox_id: Some(roblox_profile.user_id),
                roblox_username: Some(roblox_profile.username.clone()),
                bili_uid: item.requester_uid,
                bili_username: item.requester_name.clone(),
                reason: "Roblox 未能发送好友申请".into(),
                created_at: now,
            });
        }
    }
    ctx.dashboard
        .set_roblox_status("已连接", StatusTone::Ok)
        .await;
}

async fn run_accept_loop(ctx: RuntimeContext) {
    let mut previous: Option<HashSet<u64>> = None;
    loop {
        ctx.dashboard
            .set_roblox_status("轮询中", StatusTone::Info)
            .await;
        match ctx.roblox.list_pending_requests().await {
            Ok(ids) => {
                ctx.dashboard
                    .set_roblox_status("已连接", StatusTone::Ok)
                    .await;
                if !ids.is_empty() {
                    ctx.dashboard
                        .info(format!("检测到 {} 个待处理 Roblox 好友申请。", ids.len()))
                        .await;
                }
                // Pending requests are a snapshot, not a stream of new arrivals.
                // Only announce a new ID once, and only after a successful poll.
                let old = previous.replace(ids.iter().copied().collect());
                for requester_id in ids {
                    if !ctx.cfg.auto_accept {
                        // First poll is a baseline, not a burst of old notifications.
                        if old.as_ref().is_some_and(|set| !set.contains(&requester_id)) {
                            let profile = ctx.roblox.get_user_profile(requester_id).await;
                            ctx.emit_event(LinkerEvent::FriendRequestReceived {
                                roblox_id: requester_id,
                                roblox_username: profile.username,
                                created_at: Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
                            });
                        }
                        continue;
                    }
                    ctx.dashboard
                        .set_roblox_status("通过申请中", StatusTone::Info)
                        .await;
                    match ctx.roblox.accept_friend_request(requester_id).await {
                        Ok(true) => {
                            ctx.dashboard.inc_accepted().await;
                            let profile = ctx.roblox.get_user_profile(requester_id).await;
                            ctx.emit_event(LinkerEvent::FriendRequestAccepted {
                                roblox_id: profile.user_id,
                                roblox_username: profile.username,
                                created_at: Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
                            });
                            if ctx.cfg.send_feedback {
                                ctx.safe_send_danmaku(&format!(
                                    "[bot]:Roblox 好友{requester_id}的好友申请已通过"
                                ))
                                .await;
                            }
                        }
                        Ok(false) => {
                            ctx.dashboard
                                .warn(format!(
                                    "自动通过好友申请未成功: requester_id={requester_id}"
                                ))
                                .await;
                        }
                        Err(e) => {
                            ctx.dashboard
                                .set_roblox_status("异常", StatusTone::Error)
                                .await;
                            ctx.dashboard
                                .error(format!("自动通过好友申请失败 ({requester_id}): {e}"))
                                .await;
                        }
                    }
                    ctx.dashboard
                        .set_roblox_status("已连接", StatusTone::Ok)
                        .await;
                }
            }
            Err(e) => {
                ctx.dashboard
                    .set_roblox_status("异常", StatusTone::Error)
                    .await;
                ctx.dashboard
                    .error(format!("轮询 Roblox 待处理好友申请异常: {e}"))
                    .await;
            }
        }
        tokio::time::sleep(Duration::from_secs(ctx.cfg.poll_interval_secs.max(5))).await;
    }
}
