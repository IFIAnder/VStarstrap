use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    thread,
    time::Instant,
};

fn asset(bytes: &[u8]) -> InstallerAsset {
    let name = "VStarStrap_0.2.0-alpha_x64-setup.exe";
    InstallerAsset {
        url: format!("{ASSET_BASE}/v0.2.0-alpha/{name}"),
        name: name.into(),
        size: bytes.len() as u64,
        sha256: Sha256::digest(bytes).into(),
    }
}

#[test]
fn proxy_only_wraps_an_official_public_installer() {
    let mut a = asset(b"MZ");
    let direct = a.url.clone();
    let proxy = format!("https://gh-proxy.org/{direct}");
    assert_eq!(routes(&a, true).unwrap(), [proxy.clone(), direct.clone()]);
    assert_eq!(routes(&a, false).unwrap(), [direct.clone(), proxy.clone()]);
    assert!(!super::super::is_allowed_github_url(&proxy));
    for url in [
        proxy,
        format!("{direct}?query=1"),
        direct.replace("github.com/", "github.com.evil.example/"),
        direct.replace("v0.2.0-alpha/", "../"),
        direct.replace(&a.name, "SHA256SUMS.txt"),
        super::super::RELEASES_API_URL.into(),
    ] {
        a.url = url;
        assert!(routes(&a, true).is_err());
    }
}

// One bounded loopback fixture per route. Only tests can supply HTTP URLs.
fn server(
    count: usize,
    reply: impl Fn(usize, &str, &mut TcpStream) + Send + 'static,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let task = thread::spawn(move || {
        let start = Instant::now();
        for i in 0..count {
            let mut conn = loop {
                if let Ok((conn, _)) = listener.accept() {
                    break conn;
                }
                assert!(start.elapsed() < Duration::from_secs(12), "missing request");
                thread::sleep(Duration::from_millis(2));
            };
            conn.set_nonblocking(false).unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let headers = BufReader::new(&conn)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .to_ascii_lowercase();
            assert!(!headers.contains("authorization:") && !headers.contains("cookie:"));
            reply(i, &headers, &mut conn);
        }
    });
    (url, task)
}

fn full(conn: &mut TcpStream, data: &[u8]) {
    write!(
        conn,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        data.len()
    )
    .unwrap();
    let _ = conn.write_all(data);
}

fn local() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(github_redirects())
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap()
}

#[tokio::test]
async fn corrupt_or_non_executable_source_falls_back_and_never_replaces_cache() {
    for bad in [b"MZbad!", b"<html>"] {
        let dir = tempfile::tempdir().unwrap();
        let (proxy, a) = server(1, move |_, _, c| full(c, bad));
        let (direct, b) = server(1, |_, _, c| full(c, b"MZgood"));
        let tmp = run(
            &local(),
            &[proxy, direct],
            &asset(b"MZgood"),
            dir.path(),
            &mut |_| Ok(()),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(tmp.path()).unwrap(), b"MZgood");
        drop(tmp);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        a.join().unwrap();
        b.join().unwrap();
    }
}

#[tokio::test]
async fn bad_range_and_bad_fallback_cannot_produce_an_installer() {
    let (proxy, a) = server(1, |_, _, c| {
        write!(c,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-6/7\r\nContent-Length: 6\r\n\r\nMZgood").unwrap();
    });
    let (direct, b) = server(1, |_, _, c| full(c, b"MZbad!"));
    let dir = tempfile::tempdir().unwrap();
    let error = run(
        &local(),
        &[proxy, direct],
        &asset(b"MZgood"),
        dir.path(),
        &mut |_| Ok(()),
    )
    .await
    .unwrap_err();
    assert!(error.contains("分段位置") && error.contains("SHA-256"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    a.join().unwrap();
    b.join().unwrap();
}

#[tokio::test]
async fn race_waits_for_bytes_not_headers_and_cancel_stops_a_stalled_request() {
    let (slow, a) = server(2, |_, _, c| {
        let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n");
        thread::sleep(Duration::from_millis(350));
    });
    let (fast, b) = server(1, |_, _, c| full(c, b"MZgood"));
    let urls = [slow, fast];
    let (winner, prefix) = choose(&local(), &urls, 6, Duration::from_millis(15)).await;
    assert_eq!(winner, 1);
    assert_eq!(prefix.unwrap().prefix, b"MZgood");
    let dir = tempfile::tempdir().unwrap();
    let error = run(&local(), &urls, &asset(b"MZgood"), dir.path(), &mut |_| {
        Err("取消".into())
    })
    .await
    .unwrap_err();
    assert_eq!(error, "取消");
    a.join().unwrap();
    b.join().unwrap();
}

#[tokio::test]
async fn four_ranges_resume_only_missing_bytes_and_verify_the_whole_file() {
    let size = 8 * 1024 * 1024 + 7;
    let mut bytes: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
    bytes[..2].copy_from_slice(b"MZ");
    let asset = asset(&bytes);
    let (url, task) = server(5, move |_, headers, c| {
        let value = headers
            .lines()
            .find_map(|s| s.strip_prefix("range: bytes="))
            .unwrap();
        let (a, b) = value.split_once('-').unwrap();
        let (start, end) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap() + 1);
        write!(c,"HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Range: bytes {start}-{b}/{size}\r\nContent-Length: {}\r\n\r\n",end-start).unwrap();
        let actual_end = if start == size / 4 {
            start + 12000
        } else {
            end
        };
        c.write_all(&bytes[start..actual_end]).unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let progress = Cell::new(0);
    let tmp = transfer(
        &local(),
        &[url, "unused".into()],
        &asset,
        dir.path(),
        &progress,
        HEAD_START,
    )
    .await
    .unwrap();
    assert_eq!(progress.get(), asset.size);
    assert_eq!(tmp.as_file().metadata().unwrap().len(), asset.size);
    task.join().unwrap();
}
