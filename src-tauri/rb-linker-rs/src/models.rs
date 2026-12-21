use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::{watch, RwLock};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BiliCredential {
    #[serde(rename = "SESSDATA")]
    pub sessdata: String,
    pub bili_jct: String,
    #[serde(default)]
    pub buvid3: String,
    #[serde(default)]
    pub buvid4: String,
    #[serde(rename = "DedeUserID", default)]
    pub dedeuserid: String,
}

impl BiliCredential {
    pub fn is_valid(&self) -> bool {
        !self.sessdata.trim().is_empty() && !self.bili_jct.trim().is_empty()
    }

    pub fn cookie_header(&self) -> String {
        let mut parts = Vec::with_capacity(6);
        if !self.sessdata.is_empty() {
            parts.push(format!("SESSDATA={}", self.sessdata));
        }
        if !self.bili_jct.is_empty() {
            parts.push(format!("bili_jct={}", self.bili_jct));
        }
        if !self.buvid3.is_empty() {
            parts.push(format!("buvid3={}", self.buvid3));
        }
        if !self.buvid4.is_empty() {
            parts.push(format!("buvid4={}", self.buvid4));
        }
        if !self.dedeuserid.is_empty() {
            parts.push(format!("DedeUserID={}", self.dedeuserid));
        }
        parts.join("; ")
    }

    pub fn uid(&self) -> u64 {
        self.dedeuserid.trim().parse().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RobloxUserProfile {
    pub user_id: u64,
    pub username: String,
    pub display_name: Option<String>,
}

/// 进程内事件通知，供 Tauri / VStarstrap 订阅并驱动自定义灵动岛或 UI
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LinkerEvent {
    FriendRequestSent {
        roblox_id: u64,
        roblox_username: String,
        bili_uid: Option<u64>,
        bili_username: String,
        created_at: String,
    },
    FriendRequestExists {
        roblox_id: u64,
        roblox_username: String,
        bili_uid: Option<u64>,
        bili_username: String,
        created_at: String,
    },
    FriendRequestFailed {
        roblox_input: String,
        roblox_id: Option<u64>,
        roblox_username: Option<String>,
        bili_uid: Option<u64>,
        bili_username: String,
        reason: String,
        created_at: String,
    },
    FriendRequestReceived {
        roblox_id: u64,
        roblox_username: String,
        created_at: String,
    },
    FriendRequestAccepted {
        roblox_id: u64,
        roblox_username: String,
        created_at: String,
    },
    /// A live-room chat message, forwarded to the on-screen danmaku overlay.
    Danmaku {
        uid: u64,
        username: String,
        text: String,
    },
}

#[derive(Debug, Clone)]
pub struct FriendRequestItem {
    pub requester_name: String,
    pub requester_uid: Option<u64>,
    pub roblox_input: String,
    pub normalized_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Info,
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Info,
    Warn,
    Error,
    Danmaku,
    Command,
    CommandMuted,
    Gift,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: String,
    pub kind: LogKind,
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct DashboardSnapshot {
    pub login_verified: bool,
    pub bilibili_status: (String, StatusTone),
    pub roblox_status: (String, StatusTone),
    pub sent_count: u64,
    pub accepted_count: u64,
    pub queue_size: usize,
    pub cooldown_count: usize,
    pub logs: VecDeque<LogEntry>,
    pub max_logs: usize,
}

#[derive(Clone)]
pub struct SharedDashboard {
    inner: Arc<RwLock<DashboardSnapshot>>,
    qr: watch::Sender<Option<String>>,
    changes: watch::Sender<()>,
}

impl SharedDashboard {
    pub fn new(max_logs: usize) -> Self {
        Self {
            qr: watch::channel(None).0,
            changes: watch::channel(()).0,
            inner: Arc::new(RwLock::new(DashboardSnapshot {
                login_verified: false,
                bilibili_status: ("等待连接".into(), StatusTone::Warn),
                roblox_status: ("等待连接".into(), StatusTone::Warn),
                sent_count: 0,
                accepted_count: 0,
                queue_size: 0,
                cooldown_count: 0,
                logs: VecDeque::with_capacity(max_logs),
                max_logs: max_logs.max(20),
            })),
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    pub fn set_qr(&self, image: Option<String>) {
        self.qr.send_replace(image);
        self.changes.send_replace(());
    }

    pub fn qr(&self) -> Option<String> {
        self.qr.borrow().clone()
    }

    // Never send dashboard logs (which may contain HTTP diagnostics), QR
    // material, or credential cache locations to a Tauri event listener.
    pub async fn status(&self) -> serde_json::Value {
        let s = self.inner.read().await;
        serde_json::json!({
            "biliVerified": s.login_verified, "biliError": s.bilibili_status.1 == StatusTone::Error,
            "bilibili": s.bilibili_status.0, "roblox": s.roblox_status.0,
            "sent": s.sent_count, "accepted": s.accepted_count, "queued": s.queue_size,
            "hasQr": self.qr.borrow().is_some()
        })
    }

    pub async fn push_log(&self, kind: LogKind, label: impl Into<String>, text: impl Into<String>) {
        let mut guard = self.inner.write().await;
        if guard.logs.len() >= guard.max_logs {
            guard.logs.pop_front();
        }
        guard.logs.push_back(LogEntry {
            timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
            kind,
            label: label.into(),
            text: text.into(),
        });
    }

    pub async fn info(&self, msg: impl Into<String>) {
        self.push_log(LogKind::Info, "INFO", msg).await;
    }

    pub async fn warn(&self, msg: impl Into<String>) {
        self.push_log(LogKind::Warn, "WARN", msg).await;
    }

    pub async fn error(&self, msg: impl Into<String>) {
        self.push_log(LogKind::Error, "ERROR", msg).await;
    }

    pub(crate) async fn login_verified(&self) {
        let mut state = self.inner.write().await;
        state.login_verified = true;
        state.bilibili_status = ("正在准备直播间".into(), StatusTone::Info);
        self.changes.send_replace(());
    }

    pub async fn set_bili_status(&self, text: impl Into<String>, tone: StatusTone) {
        self.inner.write().await.bilibili_status = (text.into(), tone);
        self.changes.send_replace(());
    }

    pub async fn set_roblox_status(&self, text: impl Into<String>, tone: StatusTone) {
        self.inner.write().await.roblox_status = (text.into(), tone);
        self.changes.send_replace(());
    }

    pub async fn inc_sent(&self) {
        self.inner.write().await.sent_count += 1;
        self.changes.send_replace(());
    }

    pub async fn inc_accepted(&self) {
        self.inner.write().await.accepted_count += 1;
        self.changes.send_replace(());
    }

    pub async fn set_queue_size(&self, size: usize) {
        self.inner.write().await.queue_size = size;
        self.changes.send_replace(());
    }

    pub async fn set_cooldown_count(&self, count: usize) {
        self.inner.write().await.cooldown_count = count;
    }
}
