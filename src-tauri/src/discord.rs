//! Local Discord Rich Presence. Only HANDSHAKE, SET_ACTIVITY and PONG are sent.
use serde_json::{json,Value};
use std::fs::File;
use std::io::{self,Read,Write};
use std::time::{Duration,Instant};

const ROBLOX_ICON: &str = "https://cdn.foundation.roblox.com/current/roblox-tilt/apple-touch-icon.png";

// Discord limits text fields to 128. Respect the byte limit even for CJK and emoji.
fn field(text: &str) -> &str {
    let mut end = text.len().min(128);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

// Links use the current sub-place and instance, not the experience's root map.
pub(super) fn join_url(place: &str, job: &str) -> String {
    format!("https://www.roblox.com/games/start?placeId={place}&gameInstanceId={job}")
}

pub(super) fn activity(
    title: &str,
    creator: Option<&str>,
    icon: Option<&str>,
    started: i64,
    join: Option<&str>,
) -> Value {
    let title = field(title);
    let details = if title.chars().count() == 1 { format!("「{title}」") } else { title.to_owned() };
    // Override the registered application name on the card; show the experience
    // (Details) rather than the generic platform name in the compact member list.
    let mut value = json!({
        "type": 0, "name": "Roblox", "status_display_type": 2,
        "details": details, "timestamps": {"start": started}, "instance": false,
        "assets": {"large_image": icon.unwrap_or(ROBLOX_ICON), "large_text": details},
    });
    if icon.is_some() {
        value["assets"]["small_image"] = json!(ROBLOX_ICON);
        value["assets"]["small_text"] = json!("Roblox");
    }
    if let Some(creator) = creator {
        value["state"] = json!(field(&format!("by {creator}")));
    }
    if let Some(url) = join {
        value["buttons"] = json!([{"label":"加入服务器", "url":url}]);
    }
    value
}

#[derive(Default)]
pub(super) struct Presence {
    connection:Option<Connection>,
    retry:Option<(String,Instant)>,
    warned:bool,
}

impl Presence {
    pub fn join_status(&self) -> &'static str {
        match &self.connection {
            None => "offline",
            Some(conn) if conn.rejected => "rejected",
            Some(conn) if conn.acknowledged => "accepted",
            Some(_) => "pending",
        }
    }

    pub fn clear(&mut self) {
        if let Some(mut conn)=self.connection.take(){
            if conn.ready {let _=conn.send(Value::Null);}
        }
        self.warned=false;
        self.retry=None;
    }

    pub fn update(&mut self,id:&str,activity:Value)->Result<(),&'static str>{
        if self.connection.as_ref().is_some_and(|c|c.id!=id){self.clear();}
        if let Some((failed_id, deadline)) = &self.retry {
            if failed_id == id && Instant::now() < *deadline { return Ok(()); }
            if failed_id != id { self.warned = false; }
            self.retry = None;
        }
        let result=(||{
            if self.connection.is_none(){self.connection=Some(Connection::open(id)?);}
            let conn=self.connection.as_mut().unwrap();
            conn.poll()?;
            if conn.ready && conn.sent!=activity {conn.send(activity)?;}
            if conn.ready && !conn.acknowledged && !conn.rejected && conn.sent_at.elapsed() > Duration::from_secs(12) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if conn.ready {self.warned=false;}
            Ok::<_,io::Error>(())
        })();
        if result.is_err(){
            self.connection=None;
            self.retry=Some((id.to_owned(),Instant::now()+Duration::from_secs(30)));
            if !self.warned {
                self.warned=true;
                return Err("Discord 状态未连接。请检查桌面客户端及 Application ID，稍后将自动重试。");
            }
        }
        Ok(())
    }
}

struct Connection {
    pipe:File,
    id:String,
    opened:Instant,
    ready:bool,
    input:Vec<u8>,
    sent:Value,
    sent_at: Instant,
    acknowledged: bool,
    rejected: bool,
    nonce:u64,
}

impl Connection {
    fn open(id:&str)->io::Result<Self>{
        let pipe=(0..10).find_map(|n|File::options().read(true).write(true)
            .open(format!(r"\\?\pipe\discord-ipc-{n}")).ok()).ok_or(io::ErrorKind::NotConnected)?;
        Self::handshake(pipe, id)
    }

    fn handshake(pipe: File, id: &str) -> io::Result<Self> {
        let mut conn=Self{pipe,id:id.into(),opened:Instant::now(),ready:false,input:Vec::new(),sent:Value::Null,nonce:0,
            sent_at: Instant::now(), acknowledged:false, rejected:false};
        conn.frame(0,&serde_json::to_vec(&json!({"v":1,"client_id":id}))?)?;
        Ok(conn)
    }

    fn frame(&mut self,op:u32,data:&[u8])->io::Result<()>{
        let mut frame=Vec::with_capacity(8+data.len());
        frame.extend(op.to_le_bytes());
        frame.extend((data.len() as u32).to_le_bytes());
        frame.extend(data);
        self.pipe.write_all(&frame)
    }

    fn send(&mut self,activity:Value)->io::Result<()>{
        self.nonce+=1;
        let msg=json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":activity},"nonce":self.nonce.to_string()});
        self.frame(1,&serde_json::to_vec(&msg)?)?;
        self.sent=activity;
        self.sent_at=Instant::now();
        self.acknowledged=false;
        self.rejected=false;
        Ok(())
    }

    #[cfg(windows)]
    fn available(&self)->io::Result<u32>{
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Pipes::PeekNamedPipe;
        let mut n=0;
        // Check availability without blocking the log reader on an idle IPC pipe.
        let ok=unsafe{PeekNamedPipe(self.pipe.as_raw_handle(),std::ptr::null_mut(),0,std::ptr::null_mut(),&mut n,std::ptr::null_mut())};
        if ok==0 {return Err(io::Error::last_os_error());}
        Ok(n)
    }

    #[cfg(not(windows))]
    fn available(&self)->io::Result<u32>{Err(io::ErrorKind::Unsupported.into())}

    fn poll(&mut self)->io::Result<()>{
        let n=self.available()?;
        if n>0 {
            let mut bytes=vec![0;n.min(65536) as usize];
            let count=self.pipe.read(&mut bytes)?;
            self.input.extend_from_slice(&bytes[..count]);
        }
        while self.input.len()>=8 {
            let op=u32::from_le_bytes(self.input[..4].try_into().unwrap());
            let len=u32::from_le_bytes(self.input[4..8].try_into().unwrap()) as usize;
            if len>65536 {return Err(io::ErrorKind::InvalidData.into());}
            if self.input.len()<8+len {break;}
            let payload=self.input[8..8+len].to_vec();
            self.input.drain(..8+len);
            match op {
                1=>{
                    let reply: Value = serde_json::from_slice(&payload)?;
                    // A successful pipe write is not a Discord acknowledgment. A stale
                    // reply after a teleport or toggle must not confirm the new link.
                    let current = reply["nonce"].as_str().and_then(|n| n.parse::<u64>().ok()) == Some(self.nonce);
                    match reply["evt"].as_str() {
                        Some("READY") => self.ready = true,
                        Some("ERROR") if !self.ready => return Err(io::ErrorKind::InvalidData.into()),
                        Some("ERROR") if current => return Err(io::ErrorKind::InvalidData.into()),
                        None if current && reply["cmd"] == "SET_ACTIVITY" => {
                            self.acknowledged = true;
                            self.rejected = self.sent.get("buttons").is_some()
                                && reply["data"]["buttons"].as_array().is_some_and(Vec::is_empty);
                        }
                        _ => {}
                    }
                },
                3=>self.frame(4,&payload)?,
                4=>{},
                _=>return Err(io::ErrorKind::ConnectionAborted.into()),
            }
        }
        if !self.ready && self.opened.elapsed()>Duration::from_secs(8){return Err(io::ErrorKind::TimedOut.into());}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_ids_must_fit_the_discord_integer_range() {
        assert!(crate::valid_discord_id("18446744073709551615"));
        for id in ["18446744073709551616", "0000000000000001", "123456", "+1234567890123456"] {
            assert!(!crate::valid_discord_id(id));
        }
    }

    #[test]
    fn displays_game_and_creator_without_exposing_server() {
        let icon = "https://tr.rbxcdn.com/game.png";
        let card = activity("KILLSTREAK", Some("Legionary Studio"), Some(icon), 123, None);
        assert_eq!(card["name"], "Roblox");
        assert_eq!(card["details"], "KILLSTREAK");
        assert_eq!(card["state"], "by Legionary Studio");
        assert_eq!(card["timestamps"]["start"], 123);
        assert_eq!(card["assets"]["large_image"], icon);
        assert_eq!(card["assets"]["small_image"], ROBLOX_ICON);
        assert!(card.get("buttons").is_none());
        let fallback = activity("Roblox 体验", None, None, 123, None);
        assert_eq!(fallback["assets"]["large_image"], ROBLOX_ICON);
        assert!(fallback.get("state").is_none());
    }

    #[test]
    fn valid_text_and_optional_join_link() {
        let text = "游戏🌐".repeat(40);
        let job = "00000000-1111-2222-3333-444444444444";
        let card = activity(&text, Some(&text), None, 1, Some(&join_url("345", job)));
        for field in ["details", "state"] {
            assert!(card[field].as_str().unwrap().len() <= 128);
        }
        assert_eq!(
            card["buttons"][0]["url"],
            format!("https://www.roblox.com/games/start?placeId=345&gameInstanceId={job}")
        );
        assert_eq!(activity("A", None, None, 1, None)["details"], "「A」");
    }

    #[cfg(windows)]
    #[test]
    fn local_ipc_updates_artwork_deduplicates_and_clears() {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            Storage::FileSystem::PIPE_ACCESS_DUPLEX,
            System::Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS},
        };
        // Private test pipe, not the user's Discord client. The peer sends READY
        // and checks the actual bytes from the production handshake/update/clear.
        let name = format!(r"\\.\pipe\vstarstrap-test-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                8192,
                8192,
                0,
                std::ptr::null(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        let mut server = unsafe { File::from_raw_handle(handle) };
        let pipe = File::options().read(true).write(true).open(name).unwrap();
        let id = "1234567890123456";
        let connection = Connection::handshake(pipe, id).unwrap();
        let mut presence = Presence { connection: Some(connection), ..Default::default() };
        let ready = br#"{"evt":"READY"}"#;
        server.write_all(&1u32.to_le_bytes()).unwrap();
        server.write_all(&(ready.len() as u32).to_le_bytes()).unwrap();
        server.write_all(ready).unwrap();
        let initial = activity("Roblox 体验", None, None, 123, None);
        let link = join_url("105401128498345", "00000000-1111-2222-3333-444444444444");
        let loaded = activity("KILLSTREAK", Some("Legionary Studio"), Some("https://tr.rbxcdn.com/cover"), 123, Some(&link));
        presence.update(id, initial.clone()).unwrap();
        presence.update(id, loaded.clone()).unwrap();
        assert_eq!(presence.join_status(), "pending");
        for (nonce, status) in [(1, "pending"), (2, "accepted")] {
            let response = serde_json::to_vec(&json!({
                "cmd":"SET_ACTIVITY", "nonce":nonce.to_string(), "evt":null,
                "data":{"buttons":["加入服务器"]}
            })).unwrap();
            server.write_all(&1u32.to_le_bytes()).unwrap();
            server.write_all(&(response.len() as u32).to_le_bytes()).unwrap();
            server.write_all(&response).unwrap();
            presence.update(id, loaded.clone()).unwrap();
            assert_eq!(presence.join_status(), status);
        }
        assert_eq!(loaded["buttons"][0]["url"], link);
        presence.update(id, initial.clone()).unwrap();
        presence.clear();
        let mut frame = |op: u32| {
            let mut buf = [0; 4];
            server.read_exact(&mut buf).unwrap();
            assert_eq!(u32::from_le_bytes(buf), op);
            server.read_exact(&mut buf).unwrap();
            let mut body = vec![0; u32::from_le_bytes(buf) as usize];
            server.read_exact(&mut body).unwrap();
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        assert_eq!(frame(0), json!({"v": 1, "client_id": id}));
        for (i, expected) in [initial.clone(), loaded, initial, Value::Null].into_iter().enumerate() {
            let message = frame(1);
            assert_eq!(message["cmd"], "SET_ACTIVITY");
            assert_eq!(message["nonce"], (i + 1).to_string());
            assert_eq!(message["args"]["activity"], expected);
        }
    }
}
